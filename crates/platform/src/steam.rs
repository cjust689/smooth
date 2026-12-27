//! Local Steam configuration reading and optional official Steam Web API presence.
use crate::util::reg_text;
use crate::wins::Win;
use smooth_core::steam::{
    account_to_steam64, merge, parse_friend_list_json, parse_local_config, parse_login_users, parse_player_summaries_json, valid_api_key, Friend, LocalSnapshot, LocalUser, PlayerSummary, SteamState,
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const MAX_LOGIN_BYTES: usize = 512 * 1024;
const MAX_LOCALCONFIG_BYTES: usize = 16 * 1024 * 1024;
const SUMMARY_BATCH: usize = 100;

/// Locate the local Steam installation directory without spawning any process.
pub fn root() -> Option<PathBuf> {
    if let Some(p) = reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") {
        let dir = PathBuf::from(p.replace('/', "\\"));
        if dir.is_dir() {
            return Some(dir);
        }
    }
    for fallback in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let dir = PathBuf::from(fallback);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

fn read_bounded(path: &Path, limit: usize) -> Option<String> {
    let f = File::open(path).ok()?;
    let mut buf = Vec::new();
    f.take(limit as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn newest_account_dir(steam: &Path) -> Option<u32> {
    let mut best: Option<(SystemTime, u32)> = None;
    for entry in fs::read_dir(steam.join("userdata")).ok()?.flatten() {
        let name = entry.file_name();
        let Some(acc) = name.to_str().and_then(|s| s.parse::<u32>().ok()).filter(|&n| n > 0) else {
            continue;
        };
        let cfg = entry.path().join("config").join("localconfig.vdf");
        let Ok(meta) = fs::metadata(&cfg) else { continue };
        let Ok(mtime) = meta.modified() else { continue };
        if best.is_none_or(|(t, _)| mtime > t) {
            best = Some((mtime, acc));
        }
    }
    best.map(|(_, acc)| acc)
}

fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Cheap modification stamp for Steam's local login and friend config files.
pub fn stamp() -> Option<Vec<(u64, SystemTime)>> {
    let steam = root()?;
    let mut out = Vec::new();
    if let Some(s) = file_stamp(&steam.join("config").join("loginusers.vdf")) {
        out.push(s);
    }
    if let Ok(entries) = fs::read_dir(steam.join("userdata")) {
        let mut cfgs = Vec::new();
        for e in entries.flatten() {
            if e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()).is_some_and(|n| n > 0) {
                let p = e.path().join("config").join("localconfig.vdf");
                if let Some(s) = file_stamp(&p) {
                    cfgs.push((p, s));
                }
            }
        }
        cfgs.sort_by(|a, b| a.0.cmp(&b.0));
        out.extend(cfgs.into_iter().map(|(_, s)| s));
    }
    (!out.is_empty()).then_some(out)
}

fn avatar_path(steam: &Path, steam_id: u64) -> String {
    let cache = steam.join("config").join("avatarcache");
    for ext in ["png", "jpg"] {
        let p = cache.join(format!("{steam_id}.{ext}"));
        if p.is_file() {
            return p.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn fetch_presence(api_key: &str, user_id: u64, local_ids: &[u64]) -> (Vec<u64>, Vec<PlayerSummary>, Option<String>) {
    let key = api_key.trim();
    if key.is_empty() || user_id == 0 {
        return (vec![], vec![], None);
    }
    if !valid_api_key(key) {
        return (vec![], vec![], Some("Invalid API key format".into()));
    }

    let list_url = format!("https://api.steampowered.com/ISteamUser/GetFriendList/v1/?key={key}&steamid={user_id}&relationship=friend");
    let api_friends = crate::web::get(&list_url).map(|t| parse_friend_list_json(&t)).unwrap_or_default();

    let mut seen = HashSet::new();
    let mut all_ids = Vec::new();
    for id in std::iter::once(user_id).chain(api_friends.iter().copied()).chain(local_ids.iter().copied()) {
        if id != 0 && seen.insert(id) {
            all_ids.push(id);
        }
    }
    let mut summaries = Vec::new();
    let mut err: Option<String> = None;
    for chunk in all_ids.chunks(SUMMARY_BATCH) {
        let joined = chunk.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");
        let url = format!("https://api.steampowered.com/ISteamUser/GetPlayerSummaries/v2/?key={key}&steamids={joined}");
        match crate::web::get(&url) {
            Ok(body) => summaries.extend(parse_player_summaries_json(&body)),
            Err(e) => {
                // Never expose the API key in error strings.
                let code = e.code().0 as u32 & 0xFFFF;
                err = Some(if matches!(code, 401 | 403) { "Steam rejected the API key".into() } else { "Could not reach Steam".into() });
                break;
            }
        }
    }
    (api_friends, summaries, err)
}

/// Read local Steam VDF files and optionally enrich with official Steam Web API presence.
pub fn read_all(api_key: &str, fetch_api: bool) -> SteamState {
    let Some(steam) = root() else {
        return SteamState::default();
    };
    let mut user = read_bounded(&steam.join("config").join("loginusers.vdf"), MAX_LOGIN_BYTES).and_then(|t| parse_login_users(&t));
    if user.is_none() {
        if let Some(acc) = newest_account_dir(&steam) {
            user = Some(LocalUser { steam_id: account_to_steam64(acc), account_id: acc, ..Default::default() });
        }
    }
    let local = if let Some(u) = &user {
        let cfg_path = steam.join("userdata").join(u.account_id.to_string()).join("config").join("localconfig.vdf");
        read_bounded(&cfg_path, MAX_LOCALCONFIG_BYTES).map(|t| parse_local_config(&t, u.account_id)).unwrap_or_default()
    } else {
        LocalSnapshot::default()
    };

    let local_ids: Vec<u64> = local.friends.iter().map(|f| f.steam_id).collect();
    let user_id = user.as_ref().map_or(0, |u| u.steam_id);
    let (api_friends, summaries, api_error) = if fetch_api && !api_key.trim().is_empty() { fetch_presence(api_key, user_id, &local_ids) } else { (vec![], vec![], None) };

    let mut state = merge(user, local, &api_friends, &summaries, api_error);
    state.installed = true;
    for f in &mut state.friends {
        if f.avatar_path.is_empty() {
            f.avatar_path = avatar_path(&steam, f.steam_id);
        }
    }
    state
}

fn is_steam_exe(exe: &str) -> bool {
    let stem = Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(stem.as_str(), "steamwebhelper" | "steam")
}

/// Whether `w` looks like a Steam Friends & Chat window rather than the main Steam library client.
pub fn is_chat_window(w: &Win, friends: &[Friend]) -> bool {
    if !is_steam_exe(&w.exe) {
        return false;
    }
    let t = w.title.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("steam") || t.eq_ignore_ascii_case("steamwebhelper") {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if lower == "friends list" || lower == "friends & chat" || lower.contains("friends list") || lower.ends_with(" - chat") || lower == "chat" {
        return true;
    }
    friends.iter().any(|f| {
        let dn = f.display_name();
        (!dn.is_empty() && t.eq_ignore_ascii_case(dn)) || (!f.name.is_empty() && t.eq_ignore_ascii_case(&f.name))
    })
}

/// Find an open Steam Friends & Chat window suitable for snapping as a compact sidecar.
pub fn chat_window(wins: &[Win], friends: &[Friend]) -> Option<isize> {
    wins.iter()
        .find(|w| {
            is_steam_exe(&w.exe) && {
                let lower = w.title.trim().to_ascii_lowercase();
                lower == "friends list" || lower == "friends & chat" || lower.contains("friends list")
            }
        })
        .or_else(|| wins.iter().find(|w| is_chat_window(w, friends)))
        .map(|w| w.hwnd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(hwnd: isize, exe: &str, title: &str) -> Win {
        Win { hwnd, title: title.into(), aumid: String::new(), exe: exe.into(), pid: 1, minimized: false, monitor: 1 }
    }

    #[test]
    fn prefers_friends_and_chat_window_over_main_steam_client() {
        let friends = vec![Friend { steam_id: account_to_steam64(42), account_id: 42, name: "Alex".into(), ..Default::default() }];
        let wins = vec![
            win(1, r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe", "Steam"),
            win(2, r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe", "Alex"),
            win(3, r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe", "Friends List"),
        ];
        assert!(!is_chat_window(&wins[0], &friends));
        assert!(is_chat_window(&wins[1], &friends));
        assert!(is_chat_window(&wins[2], &friends));
        assert_eq!(chat_window(&wins, &friends), Some(3));
        assert_eq!(chat_window(&wins[..2], &friends), Some(2));
    }
}
