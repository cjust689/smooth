//! Coding agents on this computer: T3 Code's local database and standalone CLI sessions. Nothing is written there.
use crate::sqlite::Db;
use crate::util::{now, process_path, text};
use crate::wins::Win;
use smooth_core::agents::{self, Agent, Row, PANEL_RECENT};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;

/// The folder of T3 Code.
pub fn root() -> Option<PathBuf> {
    std::env::var_os("T3CODE_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".t3")))
}
fn database(root: &Path) -> PathBuf {
    root.join(r"userdata\statev2.sqlite")
}

/// Changes whenever something was written, and costs next to nothing to ask for. `None` when T3 Code has
/// not been used on this computer.
pub fn stamp(root: &Path) -> Option<(u64, SystemTime)> {
    let db = database(root);
    // New entries go to a second file first, which is not there while the program is closed. The time
    // in the folder lags behind, only an open file tells the real one.
    let m = File::open(db.with_extension("sqlite-wal")).or_else(|_| File::open(&db)).ok()?.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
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
  (SELECT json_extract(p.payload_json, '$.pendingBackgroundTasks') FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id),
  COALESCE(r.provider, t.default_provider),
  t.updated_at,
  (SELECT COALESCE(
      json_extract(p.payload_json, '$.resumeCursor.sessionId'),
      json_extract(p.payload_json, '$.resumeCursor.threadId'),
      p.provider_session_id
    ) FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id)
FROM orchestration_v2_projection_threads t
LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = (
  SELECT l.run_id FROM orchestration_v2_projection_runs l
  WHERE l.thread_id = t.thread_id AND l.status <> 'queued' ORDER BY l.ordinal DESC LIMIT 1)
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
        if let Some((id, driver)) = agents::provider_driver(&text) {
            map.insert(id, driver);
        }
    }
    map
}

/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<Vec<Row>> {
    let drivers = provider_drivers(root);
    let rows = Db::open(&database(root))?.rows(THREADS, 2)?;
    let row = |v: Vec<String>| {
        let [id, title, project, parent, run, status, queued, request, background, provider, updated, session_id] = <[String; 12]>::try_from(v).ok()?;
        let provider = drivers.get(&provider).cloned().unwrap_or(provider);
        Some(Row { id, title, project, parent, run, status, queued: queued == "1", request, background, provider, updated_at: agents::parse_timestamp(&updated), session_id })
    };
    rows.into_iter().map(row).collect()
}

/// The address that shows a thread in T3 Code.
pub fn link(root: &Path, thread: &str) -> Option<String> {
    let env = std::fs::read_to_string(root.join(r"userdata\environment-id")).ok()?;
    let e = smooth_core::search::encode;
    Some(format!("t3code://threads/{}/{}", e(env.trim()), e(thread)))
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
    codex: u32,
    gemini: u32,
    copilot: u32,
}

/// Find non-T3-Code standalone agent process IDs so active sessions know their process is alive and clickable.
fn live_standalone_pids() -> LivePids {
    let procs = processes();
    let parents: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.parent)).collect();
    let mut t3_roots: HashSet<u32> = HashSet::new();
    for p in &procs {
        if p.name.starts_with("t3 code") || p.name == "t3.exe" || p.name == "t3-resource-monitor.exe" {
            t3_roots.insert(p.pid);
        }
    }
    let is_t3_descendant = |pid: u32| -> bool {
        let mut cur = pid;
        for _ in 0..24 {
            if t3_roots.contains(&cur) {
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
    for p in &procs {
        if is_t3_descendant(p.pid) {
            continue;
        }
        match p.name.as_str() {
            "claude.exe" if live.claude == 0 => {
                // Skip Claude Desktop Electron helper processes; prefer the CLI binary.
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains("anthropicclaude") && !path.contains(r"\.t3\") {
                    live.claude = p.pid;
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
            "copilot.exe" if live.copilot == 0 => {
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains(r"\.t3\") {
                    live.copilot = p.pid;
                }
            }
            "gemini.exe" if live.gemini == 0 => {
                let path = process_path(p.pid).unwrap_or_default().to_ascii_lowercase();
                if !path.contains(r"\.t3\") {
                    live.gemini = p.pid;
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
fn read_head_and_tail(path: &Path, head_bytes: usize, tail_bytes: usize) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    if len <= head_bytes + tail_bytes {
        let mut buf = Vec::with_capacity(len);
        f.read_to_end(&mut buf).ok()?;
        return Some(String::from_utf8_lossy(&buf).into_owned());
    }
    let mut head = vec![0u8; head_bytes];
    f.read_exact(&mut head).ok()?;
    f.seek(SeekFrom::Start((len - tail_bytes) as u64)).ok()?;
    let mut tail = Vec::with_capacity(tail_bytes);
    f.read_to_end(&mut tail).ok()?;
    let mut out = String::from_utf8_lossy(&head).into_owned();
    out.push('\n');
    // Skip any partial first line of the tail slice.
    let tail_str = String::from_utf8_lossy(&tail);
    let rest = tail_str.split_once('\n').map_or(tail_str.as_ref(), |(_, r)| r);
    out.push_str(rest);
    Some(out)
}

fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(home_dir()?.join(".codex")))
}

fn claude_home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(home_dir()?.join(".claude")))
}

/// Scan recent standalone sessions across Claude Code, Codex, Copilot CLI and Gemini CLI.
pub fn read_standalone(skip_sessions: &HashSet<String>) -> Vec<Agent> {
    let ts = now();
    let cutoff = ts - PANEL_RECENT;
    let pids = live_standalone_pids();
    let mut out = Vec::new();
    out.extend(scan_claude(cutoff, ts, pids.claude, skip_sessions));
    out.extend(scan_codex(cutoff, ts, pids.codex, skip_sessions));
    out.extend(scan_copilot(cutoff, ts, pids.copilot, skip_sessions));
    out.extend(scan_gemini(cutoff, ts, pids.gemini, skip_sessions));
    out
}

fn scan_claude(cutoff: i64, ts: i64, pid: u32, skip: &HashSet<String>) -> Vec<Agent> {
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
            agents::claude_session(&text, &fallback_id, "", m, ts, pid)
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
            let a = agents::codex_session(&text, &fallback_id, m, ts, pid)?;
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
            agents::copilot_session(&text, &yaml, &fallback_id, m, ts, pid)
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
            agents::gemini_session(&text, &fallback_id, "", m, ts, pid)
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
            agents::agents(rows)
        }
        None => vec![],
    };
    let standalone = if include_standalone { read_standalone(&t3_sessions) } else { vec![] };
    if t3_rows.is_none() && standalone.is_empty() {
        return None;
    }
    Some(agents::merge(t3_agents, standalone, &t3_sessions))
}
