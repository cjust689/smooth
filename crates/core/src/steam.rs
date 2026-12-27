//! Steam friends, open chats, and presence parsed without Windows or network calls.
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Offset between Steam AccountID3 (32-bit) and SteamID64 (64-bit individual account).
pub const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;

pub fn account_to_steam64(account_id: u32) -> u64 {
    STEAM_ID_BASE + account_id as u64
}

pub fn steam64_to_account(steam_id: u64) -> Option<u32> {
    let diff = steam_id.checked_sub(STEAM_ID_BASE)?;
    u32::try_from(diff).ok()
}

/// Online presence of a Steam user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Persona {
    InGame,
    Online,
    LookingToPlay,
    LookingToTrade,
    Busy,
    Away,
    Snooze,
    Invisible,
    Offline,
    #[default]
    Unknown,
}

impl Persona {
    /// Convert Steam Web API `personastate` (0..=6) plus whether `gameextrainfo`/`gameid` is set.
    pub fn from_api(state: u32, in_game: bool) -> Self {
        if in_game {
            return Self::InGame;
        }
        match state {
            0 => Self::Offline,
            1 => Self::Online,
            2 => Self::Busy,
            3 => Self::Away,
            4 => Self::Snooze,
            5 => Self::LookingToTrade,
            6 => Self::LookingToPlay,
            _ => Self::Unknown,
        }
    }

    /// Convert Steam's `FriendStoreLocalPrefs.ePersonaState` (includes 7 = Invisible).
    pub fn from_local_pref(state: u32) -> Self {
        match state {
            7 => Self::Invisible,
            other => Self::from_api(other, false),
        }
    }

    pub fn is_online(self) -> bool {
        matches!(self, Self::InGame | Self::Online | Self::LookingToPlay | Self::LookingToTrade | Self::Busy | Self::Away | Self::Snooze)
    }

    /// Sort order: in-game and actively online first, offline last.
    pub fn rank(self) -> u8 {
        match self {
            Self::InGame => 0,
            Self::Online => 1,
            Self::LookingToPlay => 2,
            Self::LookingToTrade => 3,
            Self::Busy => 4,
            Self::Away => 5,
            Self::Snooze => 6,
            Self::Invisible => 7,
            Self::Unknown => 8,
            Self::Offline => 9,
        }
    }
}

/// Status values supported by Steam's official `steam://friends/status/*` protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MyStatus {
    Online,
    Away,
    Invisible,
}

impl MyStatus {
    pub fn uri(self) -> &'static str {
        match self {
            Self::Online => "steam://friends/status/online",
            Self::Away => "steam://friends/status/away",
            Self::Invisible => "steam://friends/status/invisible",
        }
    }

    pub fn persona(self) -> Persona {
        match self {
            Self::Online => Persona::Online,
            Self::Away => Persona::Away,
            Self::Invisible => Persona::Invisible,
        }
    }
}

/// Official `steam://` deep link to open a direct 1-on-1 chat with a friend.
pub fn chat_uri(steam_id: u64) -> String {
    format!("steam://friends/message/{steam_id}")
}

/// Official `steam://` deep link to open the Steam Friends & Chat window.
pub fn friends_uri() -> &'static str {
    "steam://open/friends"
}

/// Validate a Steam Web API key before putting it in an HTTPS query string.
pub fn valid_api_key(key: &str) -> bool {
    let k = key.trim();
    (16..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// One Steam friend entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Friend {
    pub steam_id: u64,
    pub account_id: u32,
    pub name: String,
    pub nickname: String,
    pub persona: Persona,
    pub game: String,
    /// Path to a locally cached avatar PNG (`avatarcache/<steamid64>.png`), if present.
    pub avatar_path: String,
    /// Listed in Steam's `ChatStorePopupState.defaultTabs.tabs`.
    pub open_tab: bool,
    /// Currently selected tab in Steam's `ChatStorePopupState.defaultTabs.active_tab`.
    pub active_tab: bool,
    pub last_logoff: i64,
}

impl Friend {
    pub fn display_name(&self) -> &str {
        if !self.nickname.is_empty() {
            &self.nickname
        } else if !self.name.is_empty() {
            &self.name
        } else {
            "Steam"
        }
    }
}

/// Complete Steam state displayed by the island and panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamState {
    pub installed: bool,
    pub user_id: u64,
    pub user_name: String,
    pub my_status: Persona,
    pub friends: Vec<Friend>,
    /// True once live online/in-game presence has been fetched via Steam Web API.
    pub has_api_presence: bool,
    /// Short non-sensitive status note when an API request failed.
    pub api_error: Option<String>,
}

/// Logged-in Steam account discovered from `config/loginusers.vdf`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalUser {
    pub steam_id: u64,
    pub account_id: u32,
    pub persona_name: String,
    pub most_recent: bool,
    pub timestamp: i64,
}

/// Data extracted from `userdata/<account_id>/config/localconfig.vdf`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalSnapshot {
    pub persona_name: String,
    pub my_status: Persona,
    pub friends: Vec<Friend>,
    pub open_tabs: Vec<u32>,
    pub active_tab: Option<u32>,
}

/// One player record from `ISteamUser/GetPlayerSummaries/v2`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerSummary {
    pub steam_id: u64,
    pub name: String,
    pub persona: Persona,
    pub game: String,
    pub last_logoff: i64,
}

/// Counts shown on the Steam bar island.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarSummary {
    pub in_game: usize,
    pub online: usize,
    pub pinned_online: usize,
    pub open_tabs: usize,
    pub pinned_total: usize,
}

pub fn bar_summary(st: &SteamState, pinned: &[u64]) -> BarSummary {
    let pin_set: HashSet<u64> = pinned.iter().copied().collect();
    let mut out = BarSummary { pinned_total: pinned.len(), ..Default::default() };
    for f in &st.friends {
        if f.open_tab {
            out.open_tabs += 1;
        }
        if f.persona == Persona::InGame {
            out.in_game += 1;
            out.online += 1;
            if pin_set.contains(&f.steam_id) {
                out.pinned_online += 1;
            }
        } else if f.persona.is_online() {
            out.online += 1;
            if pin_set.contains(&f.steam_id) {
                out.pinned_online += 1;
            }
        }
    }
    out
}

/// Grouped and filtered friends for the Steam panel.
#[derive(Clone, Debug, Default)]
pub struct ChatGroups<'a> {
    pub pinned: Vec<&'a Friend>,
    pub open: Vec<&'a Friend>,
    pub rest: Vec<&'a Friend>,
}

pub fn sorted_chats<'a>(st: &'a SteamState, pinned: &[u64], filter: &str, compact: bool) -> ChatGroups<'a> {
    let q = filter.trim().to_lowercase();
    let matches = |f: &Friend| -> bool {
        if q.is_empty() {
            return true;
        }
        f.name.to_lowercase().contains(&q) || f.nickname.to_lowercase().contains(&q) || f.game.to_lowercase().contains(&q)
    };
    let by_id: HashMap<u64, &Friend> = st.friends.iter().map(|f| (f.steam_id, f)).collect();
    let mut pin_set = HashSet::new();
    let mut out = ChatGroups::default();
    for &id in pinned {
        if pin_set.insert(id) {
            if let Some(&f) = by_id.get(&id) {
                if matches(f) {
                    out.pinned.push(f);
                }
            }
        }
    }
    for f in &st.friends {
        if pin_set.contains(&f.steam_id) || !matches(f) {
            continue;
        }
        if f.open_tab {
            out.open.push(f);
        } else if !compact || !q.is_empty() || !st.has_api_presence || f.persona.is_online() {
            out.rest.push(f);
        }
    }
    out.open.sort_by(|a, b| {
        (!a.active_tab).cmp(&(!b.active_tab)).then_with(|| a.persona.rank().cmp(&b.persona.rank())).then_with(|| a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase()))
    });
    out.rest.sort_by(|a, b| a.persona.rank().cmp(&b.persona.rank()).then_with(|| a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase())));
    out
}

/// Merge local Steam VDF snapshot with optional live Steam Web API summaries.
pub fn merge(user: Option<LocalUser>, local: LocalSnapshot, api_friends: &[u64], summaries: &[PlayerSummary], api_error: Option<String>) -> SteamState {
    let user_id = user.as_ref().map_or(0, |u| u.steam_id);
    let mut user_name = user.as_ref().map(|u| u.persona_name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| local.persona_name.clone());
    let mut my_status = local.my_status;
    let has_api_presence = !summaries.is_empty();

    let mut by_id: HashMap<u64, Friend> = HashMap::new();
    for f in local.friends {
        by_id.insert(f.steam_id, f);
    }
    for &id in api_friends {
        if id == user_id {
            continue;
        }
        if let Some(acc) = steam64_to_account(id) {
            by_id.entry(id).or_insert_with(|| Friend { steam_id: id, account_id: acc, ..Default::default() });
        }
    }
    for s in summaries {
        if s.steam_id == user_id {
            if !s.name.is_empty() {
                user_name = s.name.clone();
            }
            // Steam Web API reports Offline (0) while Invisible; keep the local Invisible state when set.
            if !(s.persona == Persona::Offline && my_status == Persona::Invisible) {
                my_status = s.persona;
            }
            continue;
        }
        let Some(acc) = steam64_to_account(s.steam_id) else { continue };
        let entry = by_id.entry(s.steam_id).or_insert_with(|| Friend { steam_id: s.steam_id, account_id: acc, ..Default::default() });
        if !s.name.is_empty() {
            entry.name = s.name.clone();
        }
        entry.persona = s.persona;
        entry.game = s.game.clone();
        entry.last_logoff = s.last_logoff;
    }

    let open_set: HashSet<u32> = local.open_tabs.iter().copied().collect();
    for f in by_id.values_mut() {
        if open_set.contains(&f.account_id) {
            f.open_tab = true;
        }
        if local.active_tab == Some(f.account_id) {
            f.open_tab = true;
            f.active_tab = true;
        }
    }

    let mut friends: Vec<Friend> = by_id.into_values().filter(|f| f.steam_id != user_id && (!f.name.is_empty() || !f.nickname.is_empty() || f.open_tab)).collect();
    friends.sort_by(|a, b| (!a.open_tab).cmp(&(!b.open_tab)).then_with(|| a.persona.rank().cmp(&b.persona.rank())).then_with(|| a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase())));

    SteamState { installed: user.is_some() || !friends.is_empty() || !user_name.is_empty(), user_id, user_name, my_status, friends, has_api_presence, api_error }
}

/// Parse `ISteamUser/GetFriendList/v1` JSON response into friend SteamID64s.
pub fn parse_friend_list_json(text: &str) -> Vec<u64> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return vec![] };
    let Some(list) = v.get("friendslist").and_then(|f| f.get("friends")).and_then(Value::as_array) else { return vec![] };
    list.iter().filter_map(|item| item.get("steamid")?.as_str()?.parse::<u64>().ok()).collect()
}

/// Parse `ISteamUser/GetPlayerSummaries/v2` JSON response.
pub fn parse_player_summaries_json(text: &str) -> Vec<PlayerSummary> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return vec![] };
    let Some(players) = v.get("response").and_then(|r| r.get("players")).and_then(Value::as_array) else { return vec![] };
    players
        .iter()
        .filter_map(|p| {
            let steam_id = p.get("steamid")?.as_str()?.parse::<u64>().ok()?;
            let name = p.get("personaname").and_then(Value::as_str).unwrap_or_default().to_owned();
            let raw_state = p.get("personastate").and_then(Value::as_u64).unwrap_or(0) as u32;
            let game = p.get("gameextrainfo").and_then(Value::as_str).unwrap_or_default().to_owned();
            let in_game = !game.is_empty() || p.get("gameid").and_then(Value::as_str).is_some_and(|g| !g.is_empty());
            let last_logoff = p.get("lastlogoff").and_then(Value::as_i64).unwrap_or(0);
            Some(PlayerSummary { steam_id, name, persona: Persona::from_api(raw_state, in_game), game, last_logoff })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Valve KeyValues (VDF) iterative parser — bounded, allocation-safe, never panics.
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Tok {
    Open,
    Close,
    Str(String),
}

struct Lexer<'a> {
    bytes: &'a [u8],
    i: usize,
}

impl<'a> Lexer<'a> {
    fn new(s: &'a str) -> Self {
        Self { bytes: s.as_bytes(), i: 0 }
    }

    fn skip_ws_and_comments(&mut self) {
        while self.i < self.bytes.len() {
            let b = self.bytes[self.i];
            if b.is_ascii_whitespace() {
                self.i += 1;
            } else if b == b'/' && self.bytes.get(self.i + 1) == Some(&b'/') {
                self.i += 2;
                while self.i < self.bytes.len() && self.bytes[self.i] != b'\n' {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    fn next(&mut self) -> Option<Tok> {
        self.skip_ws_and_comments();
        let &b = self.bytes.get(self.i)?;
        match b {
            b'{' => {
                self.i += 1;
                Some(Tok::Open)
            }
            b'}' => {
                self.i += 1;
                Some(Tok::Close)
            }
            b'"' => {
                self.i += 1;
                let mut out = Vec::new();
                while self.i < self.bytes.len() {
                    let c = self.bytes[self.i];
                    self.i += 1;
                    if c == b'"' {
                        break;
                    }
                    if c == b'\\' && self.i < self.bytes.len() {
                        let esc = self.bytes[self.i];
                        self.i += 1;
                        match esc {
                            b'n' => out.push(b'\n'),
                            b'r' => out.push(b'\r'),
                            b't' => out.push(b'\t'),
                            b'"' => out.push(b'"'),
                            b'\\' => out.push(b'\\'),
                            other => {
                                out.push(b'\\');
                                out.push(other);
                            }
                        }
                    } else {
                        out.push(c);
                    }
                }
                Some(Tok::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            _ => {
                let start = self.i;
                while self.i < self.bytes.len() && !self.bytes[self.i].is_ascii_whitespace() && !matches!(self.bytes[self.i], b'{' | b'}' | b'"') {
                    self.i += 1;
                }
                Some(Tok::Str(String::from_utf8_lossy(&self.bytes[start..self.i]).into_owned()))
            }
        }
    }

    fn skip_block(&mut self) {
        let mut depth: usize = 1;
        while depth > 0 {
            match self.next() {
                Some(Tok::Open) => depth = depth.saturating_add(1),
                Some(Tok::Close) => depth -= 1,
                Some(Tok::Str(_)) => {}
                None => break,
            }
        }
    }
}

/// Parse Steam's `config/loginusers.vdf` and pick the most recently signed-in account.
pub fn parse_login_users(vdf: &str) -> Option<LocalUser> {
    let mut lex = Lexer::new(vdf);
    let mut users = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut pending_key: Option<String> = None;
    let mut current: Option<LocalUser> = None;

    while let Some(tok) = lex.next() {
        match tok {
            Tok::Open => {
                let key = pending_key.take().unwrap_or_default();
                if stack.len() >= 16 {
                    lex.skip_block();
                    continue;
                }
                if stack.len() == 1 && stack[0].eq_ignore_ascii_case("users") {
                    if let Ok(id) = key.parse::<u64>() {
                        if let Some(acc) = steam64_to_account(id) {
                            current = Some(LocalUser { steam_id: id, account_id: acc, ..Default::default() });
                        }
                    }
                }
                stack.push(key);
            }
            Tok::Close => {
                if stack.len() == 2 {
                    if let Some(u) = current.take() {
                        users.push(u);
                    }
                }
                stack.pop();
                pending_key = None;
            }
            Tok::Str(s) => match pending_key.take() {
                None => pending_key = Some(s),
                Some(k) => {
                    if let Some(u) = &mut current {
                        if stack.len() == 2 {
                            if k.eq_ignore_ascii_case("PersonaName") {
                                u.persona_name = s;
                            } else if k.eq_ignore_ascii_case("MostRecent") {
                                u.most_recent = s == "1";
                            } else if k.eq_ignore_ascii_case("Timestamp") {
                                u.timestamp = s.parse().unwrap_or(0);
                            }
                        }
                    }
                }
            },
        }
    }
    if let Some(u) = current {
        users.push(u);
    }
    users.into_iter().max_by_key(|u| (u.most_recent, u.timestamp))
}

fn parse_tab_account_id(s: &str) -> Option<u32> {
    s.strip_prefix('f')?.parse::<u32>().ok()
}

fn parse_chat_popup_state(raw_json: &str, open_tabs: &mut Vec<u32>, active_tab: &mut Option<u32>) {
    let Ok(v) = serde_json::from_str::<Value>(raw_json) else { return };
    if let Some(dt) = v.get("defaultTabs") {
        if let Some(tabs) = dt.get("tabs").and_then(Value::as_array) {
            for t in tabs {
                if let Some(id) = t.as_str().and_then(parse_tab_account_id) {
                    if !open_tabs.contains(&id) {
                        open_tabs.push(id);
                    }
                }
            }
        }
        if let Some(act) = dt.get("active_tab").and_then(Value::as_str).and_then(parse_tab_account_id) {
            *active_tab = Some(act);
            if !open_tabs.contains(&act) {
                open_tabs.push(act);
            }
        }
    }
    if let Some(popups) = v.get("popups").and_then(Value::as_array) {
        for p in popups {
            if let Some(tabs) = p.get("tabs").and_then(Value::as_array) {
                for t in tabs {
                    if let Some(id) = t.as_str().and_then(parse_tab_account_id) {
                        if !open_tabs.contains(&id) {
                            open_tabs.push(id);
                        }
                    }
                }
            }
        }
    }
}

/// Parse Steam's `userdata/<account_id>/config/localconfig.vdf` for friends, open chat tabs, and self status.
pub fn parse_local_config(vdf: &str, self_account: u32) -> LocalSnapshot {
    let mut lex = Lexer::new(vdf);
    let mut snap = LocalSnapshot::default();
    let mut stack: Vec<String> = Vec::new();
    let mut pending_key: Option<String> = None;
    let mut cur_friend: Option<Friend> = None;

    let prefs_key = format!("FriendStoreLocalPrefs_{self_account}");
    let chat_key = format!("ChatStorePopupState_{self_account}");

    while let Some(tok) = lex.next() {
        match tok {
            Tok::Open => {
                let key = pending_key.take().unwrap_or_default();
                if stack.len() >= 16 {
                    lex.skip_block();
                    continue;
                }
                // Inside UserLocalConfigStore -> friends -> <account_id>
                if stack.len() == 2 && stack[1].eq_ignore_ascii_case("friends") {
                    if let Ok(acc) = key.parse::<u32>() {
                        if acc != self_account {
                            cur_friend = Some(Friend { steam_id: account_to_steam64(acc), account_id: acc, ..Default::default() });
                        }
                    }
                }
                stack.push(key);
            }
            Tok::Close => {
                if stack.len() == 3 {
                    if let Some(f) = cur_friend.take() {
                        if !f.name.is_empty() || !f.nickname.is_empty() {
                            snap.friends.push(f);
                        }
                    }
                }
                stack.pop();
                pending_key = None;
            }
            Tok::Str(s) => match pending_key.take() {
                None => pending_key = Some(s),
                Some(k) => {
                    if stack.len() == 2 && stack[1].eq_ignore_ascii_case("friends") && k.eq_ignore_ascii_case("PersonaName") && snap.persona_name.is_empty() {
                        snap.persona_name = s;
                    } else if stack.len() == 3 {
                        if let Some(f) = &mut cur_friend {
                            if k.eq_ignore_ascii_case("name") {
                                f.name = s;
                            } else if k.eq_ignore_ascii_case("nickname") {
                                f.nickname = s;
                            }
                        }
                    } else if stack.len() == 2 && stack[1].eq_ignore_ascii_case("WebStorage") {
                        if k == prefs_key {
                            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                                if let Some(st) = v.get("ePersonaState").and_then(Value::as_u64) {
                                    snap.my_status = Persona::from_local_pref(st as u32);
                                }
                            }
                        } else if k == chat_key {
                            parse_chat_popup_state(&s, &mut snap.open_tabs, &mut snap.active_tab);
                        }
                    }
                }
            },
        }
    }
    if let Some(f) = cur_friend {
        if !f.name.is_empty() || !f.nickname.is_empty() {
            snap.friends.push(f);
        }
    }
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_id_conversions_round_trip() {
        let id64 = account_to_steam64(123_456);
        assert_eq!(id64, 76_561_197_960_389_184);
        assert_eq!(steam64_to_account(id64), Some(123_456));
        assert_eq!(steam64_to_account(42), None);
    }

    #[test]
    fn parses_login_users_and_picks_most_recent() {
        let vdf = r#"
"users"
{
	"76561197960265730"
	{
		"AccountName"		"old"
		"PersonaName"		"OldAcct"
		"MostRecent"		"0"
		"Timestamp"		"1700000000"
	}
	"76561197960389184"
	{
		"AccountName"		"main"
		"PersonaName"		"PlayerOne"
		"MostRecent"		"1"
		"Timestamp"		"1750000000"
	}
}
"#;
        let u = parse_login_users(vdf).unwrap();
        assert_eq!(u.steam_id, 76_561_197_960_389_184);
        assert_eq!(u.account_id, 123_456);
        assert_eq!(u.persona_name, "PlayerOne");
        assert!(u.most_recent);
    }

    #[test]
    fn parses_local_config_friends_escaped_names_and_open_tabs() {
        let vdf = r#"
"UserLocalConfigStore"
{
	"friends"
	{
		"PersonaName"		"Me"
		"123456"
		{
			"name"		"Me"
		}
		"200001"
		{
			"name"		"Sam \"Ace\" Lin"
			"nickname"		"Sam"
			"NameHistory"
			{
				"0"		"OldName"
			}
		}
		"200002"
		{
			"name"		"Alex"
		}
	}
	"WebStorage"
	{
		"FriendStoreLocalPrefs_123456"		"{\"ePersonaState\":3}"
		"ChatStorePopupState_123456"		"{\"defaultTabs\":{\"tabs\":[\"f200002\",\"g999\"],\"active_tab\":\"f200002\"}}"
	}
}
"#;
        let snap = parse_local_config(vdf, 123_456);
        assert_eq!(snap.persona_name, "Me");
        assert_eq!(snap.my_status, Persona::Away);
        assert_eq!(snap.friends.len(), 2);
        assert_eq!(snap.friends[0].name, "Sam \"Ace\" Lin");
        assert_eq!(snap.friends[0].nickname, "Sam");
        assert_eq!(snap.friends[0].display_name(), "Sam");
        assert_eq!(snap.open_tabs, vec![200_002]);
        assert_eq!(snap.active_tab, Some(200_002));
    }

    #[test]
    fn merges_local_and_api_presence_and_sorts_pinned_chats() {
        let user = LocalUser { steam_id: account_to_steam64(100), account_id: 100, persona_name: "Me".into(), most_recent: true, timestamp: 1 };
        let local = LocalSnapshot {
            persona_name: "Me".into(),
            my_status: Persona::Invisible,
            friends: vec![
                Friend { steam_id: account_to_steam64(1), account_id: 1, name: "OfflinePal".into(), ..Default::default() },
                Friend { steam_id: account_to_steam64(2), account_id: 2, name: "Gamer".into(), ..Default::default() },
                Friend { steam_id: account_to_steam64(3), account_id: 3, name: "OpenTabFriend".into(), ..Default::default() },
            ],
            open_tabs: vec![3],
            active_tab: Some(3),
        };
        let summaries = parse_player_summaries_json(
            r#"{"response":{"players":[
                {"steamid":"76561197960265828","personaname":"Me","personastate":0},
                {"steamid":"76561197960265729","personaname":"OfflinePal","personastate":0},
                {"steamid":"76561197960265730","personaname":"Gamer","personastate":1,"gameextrainfo":"Helldivers 2"},
                {"steamid":"76561197960265731","personaname":"OpenTabFriend","personastate":1}
            ]}}"#,
        );
        let st = merge(Some(user), local, &[], &summaries, None);
        assert_eq!(st.my_status, Persona::Invisible);
        assert!(st.has_api_presence);
        let pinned = vec![account_to_steam64(1)];
        let groups = sorted_chats(&st, &pinned, "", true);
        assert_eq!(groups.pinned.len(), 1);
        assert_eq!(groups.pinned[0].name, "OfflinePal");
        assert_eq!(groups.open.len(), 1);
        assert_eq!(groups.open[0].name, "OpenTabFriend");
        assert_eq!(groups.rest.len(), 1);
        assert_eq!(groups.rest[0].name, "Gamer");
        assert_eq!(groups.rest[0].persona, Persona::InGame);
        assert_eq!(groups.rest[0].game, "Helldivers 2");

        let bar = bar_summary(&st, &pinned);
        assert_eq!(bar.in_game, 1);
        assert_eq!(bar.online, 2);
        assert_eq!(bar.open_tabs, 1);
    }

    #[test]
    fn validates_api_keys_and_builds_protocol_uris() {
        assert!(valid_api_key("0123456789ABCDEF0123456789ABCDEF"));
        assert!(!valid_api_key("short"));
        assert!(!valid_api_key("abc&steamids=1234567890123456"));
        assert_eq!(chat_uri(76_561_197_960_389_184), "steam://friends/message/76561197960389184");
        assert_eq!(MyStatus::Invisible.uri(), "steam://friends/status/invisible");
    }
}
