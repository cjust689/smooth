//! Coding agents on this computer: T3 Code's local database and standalone CLI sessions. Nothing is written there.
//! An add-on beside `agents`, which feeds the pill.
use crate::agents::root;
use crate::sqlite::Db;
use crate::util::{now, process_path, text};
use crate::wins::Win;
use smooth_core::sessions::{self, Agent, AntigravityRow, Row, Source, PANEL_RECENT};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;

fn database(root: &Path) -> PathBuf {
    root.join(r"userdata\statev2.sqlite")
}

/// Only what has moved in the last days, and of a conversation nothing but its title and provider.
const THREADS: &CStr = c"
SELECT t.thread_id, t.title,
  (SELECT p.title FROM projection_projects p WHERE p.project_id = t.project_id),
  CASE json_extract(t.payload_json, '$.lineage.relationshipToParent')
    WHEN 'subagent' THEN json_extract(t.payload_json, '$.lineage.parentThreadId') END,
  r.run_id, r.status,
  EXISTS (SELECT 1 FROM orchestration_v2_projection_runs q WHERE q.thread_id = t.thread_id AND q.status = 'queued'),
  (SELECT q.kind FROM orchestration_v2_projection_runtime_requests q
    WHERE q.thread_id = t.thread_id AND q.status = 'pending' ORDER BY q.created_at DESC LIMIT 1),
  (SELECT q.payload_json FROM orchestration_v2_projection_runtime_requests q
    WHERE q.thread_id = t.thread_id AND q.status = 'pending' ORDER BY q.created_at DESC LIMIT 1),
  (SELECT SUBSTR(json_extract(m.payload_json, '$.text'), 1, 280) FROM orchestration_v2_projection_messages m
    WHERE m.thread_id = t.thread_id AND m.role = 'assistant'
      AND LENGTH(TRIM(COALESCE(json_extract(m.payload_json, '$.text'), ''))) > 0
    ORDER BY m.created_at DESC LIMIT 1),
  (SELECT json_extract(p.payload_json, '$.pendingBackgroundTasks') FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id),
  COALESCE(r.provider, t.default_provider),
  t.updated_at,
  (SELECT COALESCE(
      json_extract(p.payload_json, '$.nativeThreadRef.nativeId'),
      json_extract(p.payload_json, '$.resumeCursor.sessionId'),
      json_extract(p.payload_json, '$.resumeCursor.threadId'),
      p.provider_session_id
    ) FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id),
  CASE WHEN json_extract(t.payload_json, '$.lastVisitedAt') IS NULL THEN ''
    ELSE MAX(json_extract(t.payload_json, '$.lastVisitedAt'), COALESCE(json_extract(t.payload_json, '$.settledAt'), '')) >= COALESCE(r.completed_at, '')
      OR COALESCE(json_extract(t.payload_json, '$.snoozedUntil'), '') > strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
FROM orchestration_v2_projection_threads t
LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = (
  SELECT l.run_id FROM orchestration_v2_projection_runs l
  WHERE l.thread_id = t.thread_id AND l.status <> 'queued'
    AND NOT (l.status = 'cancelled' AND json_extract(l.payload_json, '$.startedAt') IS NULL) ORDER BY l.ordinal DESC LIMIT 1)
WHERE t.updated_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ?1 || ' days')
  AND t.archived_at IS NULL AND t.deleted_at IS NULL";

/// Map T3 Code custom provider `instanceId`s to their driver slug, from its cached provider files.
fn provider_drivers(root: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(entries) = std::fs::read_dir(root.join("caches")) else { return map };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        if let Some((id, driver)) = sessions::provider_driver(&text) {
            map.insert(id, driver);
        }
    }
    map
}

/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<Vec<Row>> {
    known(Db::open(&database(root))?.rows(THREADS, 2)?, &provider_drivers(root))
}
fn known(rows: Vec<Vec<String>>, drivers: &HashMap<String, String>) -> Option<Vec<Row>> {
    let row = |v: Vec<String>| {
        let [id, title, project, parent, run, status, queued, request, request_payload, preview, background, provider, updated, session_id, seen] = <[String; 15]>::try_from(v).ok()?;
        let provider = drivers.get(&provider).cloned().unwrap_or(provider);
        Some(Row {
            id,
            title,
            project,
            parent,
            run,
            status,
            queued: queued == "1",
            request,
            request_payload,
            preview,
            background,
            provider,
            updated_at: sessions::parse_timestamp(&updated),
            session_id,
            seen: (!seen.is_empty()).then(|| seen == "1"),
        })
    };
    rows.into_iter().map(row).collect()
}

struct Proc {
    pid: u32,
    parent: u32,
    name: String,
}

fn processes() -> Vec<Proc> {
    let mut out = Vec::with_capacity(256);
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            out.push(Proc { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name: text(&e.szExeFile).to_ascii_lowercase() });
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}

/// Walk the process tree upward to find the top-level window hosting a CLI process (e.g. Windows Terminal or VS Code).
pub fn window_for_pid(pid: u32, wins: &[Win]) -> Option<isize> {
    if pid == 0 {
        return None;
    }
    let procs = processes();
    let parents: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.parent)).collect();
    let mut cur = pid;
    for _ in 0..16 {
        if let Some(w) = wins.iter().find(|w| w.pid == cur) {
            return Some(w.hwnd);
        }
        let Some(&next) = parents.get(&cur) else { break };
        if next == 0 || next == cur {
            break;
        }
        cur = next;
    }
    None
}

#[derive(Default)]
struct LivePids {
    claude: u32,
    claude_vscode: bool,
    codex: u32,
    gemini: u32,
    copilot: u32,
    code: u32,
    antigravity_app: u32,
    antigravity_vscode: u32,
}

/// Find non-T3-Code standalone and IDE agent process IDs so active sessions know their host is alive and clickable.
fn live_standalone_pids() -> LivePids {
    let procs = processes();
    let parents: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.parent)).collect();
    let mut t3_roots: HashSet<u32> = HashSet::new();
    let mut code_pids: HashSet<u32> = HashSet::new();
    for p in &procs {
        if p.name.starts_with("t3 code") || p.name == "t3.exe" || p.name == "t3-resource-monitor.exe" {
            t3_roots.insert(p.pid);
        } else if p.name == "code.exe" || p.name == "code - insiders.exe" {
            code_pids.insert(p.pid);
        }
    }
    let has_ancestor = |pid: u32, set: &HashSet<u32>| -> bool {
        let mut cur = pid;
        for _ in 0..24 {
            if set.contains(&cur) {
                return true;
            }
            let Some(&next) = parents.get(&cur) else { break };
            if next == 0 || next == cur {
                break;
            }
            cur = next;
        }
        false
    };
    let mut live = LivePids::default();
    // Pick the top-level VS Code browser process (one whose parent is not Code.exe) so window_for_pid hits directly.
    for p in &procs {
        if code_pids.contains(&p.pid) && !code_pids.contains(&p.parent) {
            live.code = p.pid;
            break;
        }
    }
    if live.code == 0 {
        if let Some(&pid) = code_pids.iter().next() {
            live.code = pid;
        }
    }
    for p in &procs {
        if has_ancestor(p.pid, &t3_roots) {
            continue;
        }
        match p.name.as_str() {
            "claude.exe" => {
                // Skip Claude Desktop Electron helper processes; prefer the CLI or VS Code extension binary.
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains("anthropicclaude") && !path.contains(r"\.t3\") {
                    let in_vscode = path.contains(r"\.vscode\");
                    if live.claude == 0 || !in_vscode {
                        live.claude = p.pid;
                        live.claude_vscode = in_vscode;
                    }
                }
            }
            "codex.exe" => {
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains(r"\.t3\") {
                    // Prefer a terminal Codex CLI process over an idle VS Code helper daemon.
                    let ide_daemon = path.contains(r"\.vscode\") || path.contains(r"\sdk-cache\");
                    if live.codex == 0 || !ide_daemon {
                        live.codex = p.pid;
                    }
                }
            }
            "copilot.exe" | "copilot-runtime.exe" => {
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains(r"\.t3\") && (live.copilot == 0 || p.name == "copilot.exe") {
                    live.copilot = p.pid;
                }
            }
            "gemini.exe" if live.gemini == 0 => {
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains(r"\.t3\") {
                    live.gemini = p.pid;
                }
            }
            "antigravity.exe" if live.antigravity_app == 0 => {
                live.antigravity_app = p.pid;
            }
            "agy.exe" => {
                if has_ancestor(p.pid, &code_pids) {
                    if live.antigravity_vscode == 0 {
                        live.antigravity_vscode = p.pid;
                    }
                } else if live.antigravity_app == 0 {
                    live.antigravity_app = p.pid;
                }
            }
            _ => {}
        }
    }
    live
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn mtime_secs(p: &Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// Read the beginning and tail of a log file so large transcripts stay cheap to inspect.
/// Always keeps complete initial lines (up to 256 KiB) so large `session_meta` headers parse intact.
fn read_head_and_tail(path: &Path, head_bytes: usize, tail_bytes: usize) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    let max_head = head_bytes.max(256 << 10);
    if len <= head_bytes + tail_bytes {
        let mut buf = Vec::with_capacity(len);
        f.read_to_end(&mut buf).ok()?;
        return Some(String::from_utf8_lossy(&buf).into_owned());
    }
    let read_len = len.min(max_head);
    let mut head = vec![0u8; read_len];
    f.read_exact(&mut head).ok()?;
    // Keep at least the full first line (plus any additional complete lines up to `head_bytes`).
    let cut = match head.iter().position(|&b| b == b'\n') {
        Some(first_nl) if first_nl >= head_bytes => first_nl + 1,
        Some(_) => head[..head_bytes].iter().rposition(|&b| b == b'\n').map_or(head_bytes, |p| p + 1),
        None => head.len(),
    };
    head.truncate(cut);
    let mut out = String::from_utf8_lossy(&head).into_owned();
    let tail_start = len.saturating_sub(tail_bytes).max(cut);
    if tail_start < len {
        f.seek(SeekFrom::Start(tail_start as u64)).ok()?;
        let mut tail = Vec::with_capacity(len - tail_start);
        f.read_to_end(&mut tail).ok()?;
        if !out.ends_with('\n') {
            out.push('\n');
        }
        let tail_str = String::from_utf8_lossy(&tail);
        // Skip any partial first line when seeking into the middle of the file.
        let rest = if tail_start > cut { tail_str.split_once('\n').map_or(tail_str.as_ref(), |(_, r)| r) } else { tail_str.as_ref() };
        out.push_str(rest);
    }
    Some(out)
}

fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(home_dir()?.join(".codex")))
}

fn claude_home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(home_dir()?.join(".claude")))
}

/// Scan recent standalone and IDE sessions across Claude Code, Codex, Copilot, Gemini, VS Code, and Antigravity.
pub fn read_standalone(skip_sessions: &HashSet<String>) -> Vec<Agent> {
    let ts = now();
    let cutoff = ts - PANEL_RECENT;
    let pids = live_standalone_pids();
    let mut out = Vec::new();
    out.extend(scan_claude(cutoff, ts, &pids, skip_sessions));
    out.extend(scan_codex(cutoff, ts, pids.codex, skip_sessions));
    out.extend(scan_copilot(cutoff, ts, pids.copilot, skip_sessions));
    out.extend(scan_gemini(cutoff, ts, pids.gemini, skip_sessions));
    out.extend(scan_vscode(cutoff, ts, pids.code, skip_sessions));
    out.extend(scan_antigravity(cutoff, ts, &pids, skip_sessions));
    out
}

fn scan_claude(cutoff: i64, ts: i64, pids: &LivePids, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(root) = claude_home().map(|d| d.join("projects")) else { return vec![] };
    let Ok(projects) = std::fs::read_dir(root) else { return vec![] };
    let mut files: Vec<(i64, PathBuf)> = Vec::new();
    for dir in projects.flatten() {
        let p = dir.path();
        if !p.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&p) else { continue };
        for e in entries.flatten() {
            let f = e.path();
            if f.extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }
            if let Some(m) = mtime_secs(&f) {
                if m >= cutoff {
                    files.push((m, f));
                }
            }
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(6);
    files
        .into_iter()
        .filter_map(|(m, f)| {
            let fallback_id = f.file_stem()?.to_string_lossy().into_owned();
            if skip.contains(&fallback_id) {
                return None;
            }
            let text = read_head_and_tail(&f, 8 << 10, 64 << 10)?;
            let mut a = sessions::claude_session(&text, &fallback_id, "", m, ts, pids.claude)?;
            if pids.claude_vscode {
                a.source = Source::Standalone { tool: "VS Code".into(), pid: if pids.code != 0 { pids.code } else { pids.claude } };
            }
            Some(a)
        })
        .collect()
}

fn scan_codex(cutoff: i64, ts: i64, pid: u32, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(root) = codex_home().map(|d| d.join("sessions")) else { return vec![] };
    let newest = |p: &Path| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    let days = newest(&root).into_iter().take(2).flat_map(|y| newest(&y).into_iter().take(2)).flat_map(|m| newest(&m).into_iter().take(3));
    let mut files: Vec<(i64, PathBuf)> =
        days.take(4).flat_map(|d| newest(&d)).filter(|f| f.extension().is_some_and(|e| e == "jsonl")).filter_map(|f| Some((mtime_secs(&f)?, f))).filter(|(m, _)| *m >= cutoff).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(6);
    files
        .into_iter()
        .filter_map(|(m, f)| {
            let fallback_id = f.file_stem()?.to_string_lossy().into_owned();
            if skip.contains(&fallback_id) {
                return None;
            }
            let text = read_head_and_tail(&f, 12 << 10, 64 << 10)?;
            let a = sessions::codex_session(&text, &fallback_id, m, ts, pid)?;
            (!skip.contains(&a.id)).then_some(a)
        })
        .collect()
}

fn scan_copilot(cutoff: i64, ts: i64, pid: u32, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(root) = home_dir().map(|d| d.join(r".copilot\session-state")) else { return vec![] };
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut dirs: Vec<(i64, PathBuf, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let events = dir.join("events.jsonl");
        if let Some(m) = mtime_secs(&events) {
            if m >= cutoff {
                dirs.push((m, dir, events));
            }
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
    dirs.truncate(6);
    dirs.into_iter()
        .filter_map(|(m, dir, events)| {
            let fallback_id = dir.file_name()?.to_string_lossy().into_owned();
            if skip.contains(&fallback_id) {
                return None;
            }
            let yaml = std::fs::read_to_string(dir.join("workspace.yaml")).unwrap_or_default();
            let text = read_head_and_tail(&events, 8 << 10, 64 << 10)?;
            sessions::copilot_session(&text, &yaml, &fallback_id, m, ts, pid)
        })
        .collect()
}

fn scan_gemini(cutoff: i64, ts: i64, pid: u32, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(root) = home_dir().map(|d| d.join(r".gemini\tmp")) else { return vec![] };
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut files: Vec<(i64, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let chats = e.path().join("chats");
        let Ok(list) = std::fs::read_dir(chats) else { continue };
        for c in list.flatten() {
            let f = c.path();
            if !f.extension().is_some_and(|ext| ext == "jsonl" || ext == "json") {
                continue;
            }
            if let Some(m) = mtime_secs(&f) {
                if m >= cutoff {
                    files.push((m, f));
                }
            }
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(6);
    files
        .into_iter()
        .filter_map(|(m, f)| {
            let fallback_id = f.file_stem()?.to_string_lossy().into_owned();
            if skip.contains(&fallback_id) {
                return None;
            }
            let text = read_head_and_tail(&f, 8 << 10, 96 << 10)?;
            sessions::gemini_session(&text, &fallback_id, "", m, ts, pid)
        })
        .collect()
}

const VSCODE_CHAT_INDEX: &CStr = c"SELECT value FROM ItemTable WHERE key = 'chat.ChatSessionStore.index' LIMIT 1";
const VSCODE_AGENT_HOST_CHATS: &CStr = c"SELECT owner_session_uri, provider_data FROM chats_v2 WHERE provider_data IS NOT NULL AND tombstoned = 0 ORDER BY rowid DESC LIMIT ?1";
const VSCODE_CODEX_THREAD_ID: &CStr = c"SELECT value FROM session_metadata WHERE key = 'codex.threadId' LIMIT 1";
const ANTIGRAVITY_SUMMARIES: &CStr = c"
SELECT conversation_id, title, workspace_uris, status, last_modified_time, not_fully_idle, has_waiting_steps
FROM conversation_summaries
WHERE non_top_level = 0 AND parent_conversation_id = '' AND killed = 0
ORDER BY last_modified_time DESC LIMIT ?1";

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

fn uri_uuid(uri: &str) -> &str {
    match uri.split_once(":/") {
        Some((_, rest)) => rest.trim_start_matches('/'),
        None => uri,
    }
}

/// Scan VS Code's Copilot Chat & Agent Host (Codex, Claude, Copilot CLI) sessions across Stable and Insiders.
fn scan_vscode(cutoff: i64, ts: i64, code_pid: u32, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(appdata) = appdata_dir() else { return vec![] };
    let mut out = Vec::new();
    for dir_name in ["Code", "Code - Insiders"] {
        let base = appdata.join(dir_name);
        if !base.is_dir() {
            continue;
        }
        // 1. Record main `session.db` mtime BEFORE opening any DB (opening WAL DBs can touch `-wal`).
        let mut live_mtimes: HashMap<String, i64> = HashMap::new();
        let mut recent_session_dbs: Vec<(i64, String, PathBuf)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(base.join("agentSessionData")) {
            for e in entries.flatten() {
                let d = e.path();
                let db = d.join("session.db");
                let Some(m) = mtime_secs(&db) else { continue };
                if m < cutoff {
                    continue;
                }
                let Some(uuid) = d.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                live_mtimes.insert(uuid.clone(), m);
                recent_session_dbs.push((m, uuid, db));
            }
        }
        recent_session_dbs.sort_by_key(|x| std::cmp::Reverse(x.0));
        recent_session_dbs.truncate(16);

        // 2. Build VS Code session UUID -> underlying SDK/Codex session UUID map for deduplication.
        let mut id_aliases: HashMap<String, String> = HashMap::new();
        let agent_host = base.join(r"User\globalStorage\agent-host.db");
        if let Some(db) = Db::open(&agent_host) {
            if let Some(rows) = db.rows(VSCODE_AGENT_HOST_CHATS, 200) {
                for row in rows {
                    if let [uri, pd] = row.as_slice() {
                        let uuid = uri_uuid(uri);
                        if let Some(sdk_id) = sessions::vscode_provider_session_id(pd) {
                            if !uuid.is_empty() && sdk_id != uuid {
                                id_aliases.entry(uuid.to_string()).or_insert(sdk_id);
                            }
                        }
                    }
                }
            }
        }
        for (_, uuid, db_path) in recent_session_dbs {
            if id_aliases.contains_key(&uuid) {
                continue;
            }
            if let Some(db) = Db::open(&db_path) {
                if let Some(rows) = db.rows(VSCODE_CODEX_THREAD_ID, 0) {
                    if let Some(val) = rows.first().and_then(|r| r.first()) {
                        let clean = val.trim().trim_matches('"');
                        if !clean.is_empty() && clean != uuid {
                            id_aliases.insert(uuid, clean.to_string());
                        }
                    }
                }
            }
        }

        // 3. Scan the most recently active workspace `state.vscdb` files (+ globalStorage for empty-window chats).
        let mut vscdbs: Vec<(i64, PathBuf, PathBuf)> = Vec::new();
        if let Ok(workspaces) = std::fs::read_dir(base.join(r"User\workspaceStorage")) {
            for e in workspaces.flatten() {
                let wdir = e.path();
                let db = wdir.join("state.vscdb");
                let Some(m) = mtime_secs(&db) else { continue };
                if m >= cutoff {
                    vscdbs.push((m, wdir, db));
                }
            }
        }
        vscdbs.sort_by_key(|x| std::cmp::Reverse(x.0));
        vscdbs.truncate(8);
        let global_db = base.join(r"User\globalStorage\state.vscdb");
        if let Some(m) = mtime_secs(&global_db) {
            if m >= cutoff {
                vscdbs.push((m, base.join(r"User\globalStorage"), global_db));
            }
        }
        for (_, wdir, db_path) in vscdbs {
            let Some(db) = Db::open(&db_path) else { continue };
            let Some(rows) = db.rows(VSCODE_CHAT_INDEX, 0) else { continue };
            let Some(json) = rows.first().and_then(|r| r.first()) else { continue };
            let project = std::fs::read_to_string(wdir.join("workspace.json")).map(|s| sessions::vscode_workspace_project(&s)).unwrap_or_default();
            for a in sessions::vscode_chat_index(json, &project, ts, code_pid, &id_aliases, &live_mtimes) {
                if !skip.contains(&a.id) {
                    out.push(a);
                }
            }
        }
    }
    out
}

/// Scan standalone / VS Code Antigravity conversations (`~/.gemini/antigravity/conversation_summaries.db`).
fn scan_antigravity(cutoff: i64, ts: i64, pids: &LivePids, skip: &HashSet<String>) -> Vec<Agent> {
    let Some(db_path) = home_dir().map(|d| d.join(r".gemini\antigravity\conversation_summaries.db")) else { return vec![] };
    let db_mtime = mtime_secs(&db_path).max(mtime_secs(&db_path.with_extension("db-wal")));
    if db_mtime.is_none_or(|m| m < cutoff) {
        return vec![];
    }
    let Some(db) = Db::open(&db_path) else { return vec![] };
    let Some(rows) = db.rows(ANTIGRAVITY_SUMMARIES, 8) else { return vec![] };
    let (pid, tool) = if pids.antigravity_vscode != 0 { (if pids.code != 0 { pids.code } else { pids.antigravity_vscode }, "VS Code") } else { (pids.antigravity_app, "Antigravity") };
    rows.into_iter()
        .filter_map(|v| {
            let [id, title, workspace_uris, status, modified, not_idle, waiting] = <[String; 7]>::try_from(v).ok()?;
            if skip.contains(&id) {
                return None;
            }
            let r = AntigravityRow {
                id,
                title,
                workspace_uris,
                status,
                updated_at: sessions::parse_timestamp(&modified),
                not_fully_idle: not_idle == "1" || not_idle.eq_ignore_ascii_case("true"),
                has_waiting_steps: waiting == "1" || waiting.eq_ignore_ascii_case("true"),
            };
            sessions::antigravity_agent(&r, ts, pid, tool)
        })
        .collect()
}

/// Read T3 Code threads and (optionally) standalone CLI sessions, merged and deduplicated.
pub fn read_all(include_standalone: bool) -> Option<Vec<Agent>> {
    let t3_rows = root().and_then(|r| read(&r));
    let mut t3_sessions: HashSet<String> = HashSet::new();
    let t3_agents = match &t3_rows {
        Some(rows) => {
            for r in rows {
                if !r.session_id.is_empty() {
                    t3_sessions.insert(r.session_id.clone());
                }
            }
            sessions::agents(rows)
        }
        None => vec![],
    };
    let standalone = if include_standalone { read_standalone(&t3_sessions) } else { vec![] };
    if t3_rows.is_none() && standalone.is_empty() {
        return None;
    }
    Some(sessions::merge(t3_agents, standalone, &t3_sessions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::sessions::Phase;

    #[test]
    fn a_thread_is_known_by_its_last_run_that_began_and_by_when_it_was_opened() {
        // Its runs in their order, and when it was opened, settled and put off. All of it ends or ended at five o'clock.
        // "stopped" was called off as well, but after it had begun: T3 Code was closed meanwhile.
        type Thread = (&'static str, &'static [&'static str], &'static str, Phase, Option<bool>);
        let threads: [Thread; 9] = [
            ("called off", &["completed", "running", "cancelled", "cancelled"], r#"{"lastVisitedAt":"T4"}"#, Phase::Working, None),
            ("cut short", &["completed", "stopped"], r#"{"lastVisitedAt":"T4"}"#, Phase::Idle, Some(false)),
            ("next one", &["running", "queued"], r#"{"lastVisitedAt":"T4"}"#, Phase::Working, None),
            ("unread", &["completed", "cancelled"], r#"{"lastVisitedAt":"T4"}"#, Phase::Done, Some(false)),
            ("read", &["completed"], r#"{"lastVisitedAt":"T5"}"#, Phase::Done, Some(true)),
            ("settled", &["completed"], r#"{"lastVisitedAt":"T4","settledAt":"T6"}"#, Phase::Done, Some(true)),
            ("goes on", &["completed"], r#"{"lastVisitedAt":"T3","settledAt":"T4"}"#, Phase::Done, Some(false)),
            ("later", &["completed"], r#"{"lastVisitedAt":"T4","snoozedUntil":"9999-01-01T00:00:00.000Z"}"#, Phase::Done, Some(true)),
            ("not noted", &["completed"], "{}", Phase::Done, None),
        ];
        let (mut all, mut runs) = (vec![], vec![]);
        for (id, of, notes, ..) in &threads {
            all.push(format!("('{id}', '{id}', 'p', '{notes}', '', 'codex', '9999', NULL, NULL)"));
            runs.extend(of.iter().enumerate().map(|(n, s)| {
                let ended = if matches!(*s, "completed" | "stopped") { "'T5'" } else { "NULL" };
                let began = if matches!(*s, "queued" | "cancelled") { "null" } else { r#""T2""# };
                let status = if *s == "stopped" { "cancelled" } else { s };
                format!("('{id} {n}', '{id}', {n}, '{status}', 'codex', {ended}, '{{\"startedAt\":{began}}}')")
            }));
        }
        let sql = format!(
            "WITH orchestration_v2_projection_threads(thread_id, title, project_id, payload_json, active_provider_thread_id, default_provider, updated_at, archived_at, deleted_at) AS (VALUES {}),
             orchestration_v2_projection_runs(run_id, thread_id, ordinal, status, provider, completed_at, payload_json) AS (VALUES {}),
             projection_projects(project_id, title) AS (VALUES ('p', 'smooth')),
             orchestration_v2_projection_runtime_requests(thread_id, kind, payload_json, status, created_at) AS (VALUES ('', '', '', '', '')),
             orchestration_v2_projection_messages(thread_id, role, payload_json, created_at) AS (VALUES ('', '', '{{}}', '')),
             orchestration_v2_projection_provider_threads(provider_thread_id, payload_json, provider_session_id) AS (VALUES ('-', '{{}}', '')) {}",
            all.join(","),
            runs.join(","),
            THREADS.to_str().unwrap()
        );
        let db = Db::open(Path::new(":memory:")).unwrap();
        let rows = known(db.rows(&std::ffi::CString::new(sql).unwrap(), 2).unwrap(), &HashMap::new()).unwrap();
        let found = sessions::agents(&rows);
        assert_eq!(found.len(), threads.len());
        for (id, _, _, phase, seen) in threads {
            let a = found.iter().find(|a| a.id == id).unwrap();
            assert_eq!(a.phase, phase, "{id}");
            // Of one that is still at work nobody asks.
            assert!(phase == Phase::Working || a.seen == seen, "{id}: {:?}", a.seen);
        }
    }
}
