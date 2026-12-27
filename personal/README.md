# Personal Smooth + T3 Code Setup

This branch (`personal`) sits on top of `agents-island` and tracks personal tooling that does not belong in an upstream pull request to `fursonek/smooth`:

- [`t3-theme/smooth-compact.json`](t3-theme/smooth-compact.json) — Smooth-matched dark/light compact theme for T3 Code (`canvas: #14110f`, `accent: #e86c1f`, compact cards/messages/composer).
- [`sync-smooth.ps1`](sync-smooth.ps1) — One-command helper to sync the T3 Code theme, rebuild Smooth (`fast` or `release`), and restart Smooth cleanly.

## Branch layout

| Branch | Purpose |
| --- | --- |
| `main` | Clean mirror of `upstream/main` (`fursonek/smooth`). |
| `agents-island` | Clean, PR-ready Smooth features: `Agents` bar island + panel, VS Code & Antigravity detection, independent draggable pinned widgets, live T3 Code previews, compact Agents view, and `Compact T3` always-on-top sidecar. |
| `personal` | `agents-island` + this `personal/` folder (T3 theme & build helper). |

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

```powershell
git fetch upstream
git checkout main
git merge --ff-only upstream/main
git push origin main

git checkout agents-island
git rebase main
git push --force-with-lease origin agents-island

git checkout personal
git rebase agents-island
git push --force-with-lease origin personal
```

## T3 Code Smooth Compact theme

`sync-smooth.ps1` copies `t3-theme/smooth-compact.json` into `%USERPROFILE%\.t3\userdata\themes\smooth-compact.json`.

- In T3 Code **Settings -> Appearance**, select **Smooth Compact** (or switch back to **T3 Code** anytime).
- Recommended compact 2-line sidebar row layout:
  - Top: `agents`, `title (truncate)`, `spacer`, `time`
  - Middle: `projectName`, `spacer`, `terminals`, `subagents`, `pullRequest`, `issues`
  - Hidden: `projectIcon`, `environment`, `branch`
