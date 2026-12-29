# Personal Smooth + T3 Code Setup

This branch is Smooth with add-ons of its own, and tracks personal tooling that does not belong in an upstream pull request to `fursonek/smooth`:

- [`t3-theme/smooth-compact.json`](t3-theme/smooth-compact.json): Smooth-matched dark/light compact theme for T3 Code (`canvas: #14110f`, `accent: #e86c1f`, compact cards/messages/composer).
- [`sync-smooth.ps1`](sync-smooth.ps1): one-command helper to sync the T3 Code theme, rebuild Smooth (`fast` or `release`), and restart Smooth cleanly.

## Branch layout

| Branch | Purpose |
| --- | --- |
| `main` | Clean mirror of `upstream/main` (`fursonek/smooth`). |
| `personal-0.7.1` | Smooth 0.7.1 with everything below. |
| `personal` | The same on Smooth 0.6.0, kept as it was before the update. |
| `feat/agents-island` | Pull request 1174: only the list of agents behind the pill. |

## What this build adds to Smooth 0.7.1

| Add-on | Where it lives |
| --- | --- |
| `Agents` island and panel: Claude, Codex, Gemini, Copilot, VS Code and Antigravity, also outside T3 Code | `sessions.rs` in `core` and `platform`, `agents_panel` in `views/widgets.rs` |
| The agents as a pill of their own (`bar.agents = "pill"`, or `names` / `dots`): the one that matters most, orange when it waits, never covered by music. A result stays until T3 Code notes that it was looked at (`lastVisitedAt`), and the panel is sorted by need. The pill in the middle then leaves them out | `lead`, `by_need` and `Agent::news` in `core/sessions.rs`, `agents_apart` in `state.rs`, `agents` in `views/bar.rs` |
| `Steam` island and panel | `steam.rs` in `core` and `platform`, `steam_panel` in `views/widgets.rs` |
| `Life Status` island, pinnable panel, gentle pill reminders, and `smooth-life` CLI (`life.json` live-reloaded for T3 & agents) | `life.rs` in `core`, `life_panel` in `views/widgets.rs`, `crates/life-cli` |
| Panels pinned on top of other windows | `Slot::Pinned` in `overlay.rs`, `pin_widget` and its neighbours in `app.rs` |
| `Compact T3` and `Compact Chat`, windows beside the others | `sidecar` in `app.rs` |
| The list of agents behind the pill | `Menu::Agents`, the same as in pull request 1174 |

`agents.rs` is Smooth's own and feeds the pill (T3 Code, GitHub Copilot, OpenCode). Nothing there depends on `sessions.rs`.

The texts of these add-ons are listed in `ADDONS` in `core/src/i18n.rs`. Languages that do not have them show the English ones. A new text goes into that list, or into every language file.

## Rebuilding and restarting Smooth

```powershell
# Fast rebuild + sync T3 theme + restart Smooth-Dev (replaces taskbar)
.\personal\sync-smooth.ps1

# Fast rebuild in side-by-side trial mode (--try, keeps Windows taskbar)
.\personal\sync-smooth.ps1 -Trial

# Full tests + optimized release build + restart
.\personal\sync-smooth.ps1 -Release -Test

# Build release and install permanently (Start menu + Programs)
.\personal\sync-smooth.ps1 -Install
```

## Syncing future upstream Smooth updates

Merge a release into a branch of its own, so the build in use stays as it is until the new one works:

```powershell
git fetch upstream --tags
git worktree add -b personal-X.Y.Z ..\smooth-personal-XYZ personal-0.7.1
cd ..\smooth-personal-XYZ
git merge upstream/main
.\personal\sync-smooth.ps1 -Trial -Test
```

## T3 Code Smooth Compact theme

`sync-smooth.ps1` copies `t3-theme/smooth-compact.json` into `%USERPROFILE%\.t3\userdata\themes\smooth-compact.json`.

- In T3 Code **Settings -> Appearance**, select **Smooth Compact** (or switch back to **T3 Code** anytime).
- Recommended compact 2-line sidebar row layout:
  - Top: `agents`, `title (truncate)`, `spacer`, `time`
  - Middle: `projectName`, `spacer`, `terminals`, `subagents`, `pullRequest`, `issues`
  - Hidden: `projectIcon`, `environment`, `branch`
