---
name: spaceman-setup
description: Install, configure, verify, troubleshoot, or uninstall the Spaceman tiling window manager on macOS. Use when a user asks to set up Spaceman, configure window rules or workspaces, transition from another window manager, recover off-screen windows, or remove Spaceman.
---

# Spaceman Setup

Spaceman is an experimental native macOS tiling window manager for Apple silicon. Version 0.3.11 is
signed by Anomaly (`anomaly.spaceman`), notarized, and distributed outside the Mac App Store. The
preview declares macOS 14.0 as its minimum; compatibility is not yet broadly qualified.

## Install

Disable any other window manager first — two managers fight over the same windows:

```sh
aerospace enable off   # AeroSpace
yabai --stop-service   # yabai
```

Install via Homebrew with `brew install --cask anomalyco/tap/spaceman` (or `brew install --cask
anomaly-spaceman`), or download the notarized zip below. Never run bare `brew install spaceman`:
that installs a different app, Jaysce's Spaceman (`dev.jaysce.Spaceman`, a Spaces menu bar
indicator), to the same `/Applications/Spaceman.app`. If `/Applications/Spaceman.app` exists,
check `defaults read /Applications/Spaceman.app/Contents/Info CFBundleIdentifier` is
`anomaly.spaceman`.

Download, verify, and open:

```sh
cd "$(mktemp -d)"
if [[ -e "/Applications/Spaceman.app" ]]; then
  echo "Spaceman is already installed; upgrade through Spaceman Settings." >&2
  exit 1
fi
curl -fL "https://anoma.ly/spaceman/download/macos-arm64" -o Spaceman.zip
curl -fL "https://anoma.ly/spaceman/download/macos-arm64.sha256" -o Spaceman.zip.sha256
shasum -a 256 -c Spaceman.zip.sha256
ditto -x -k Spaceman.zip .
mv Spaceman.app "/Applications/"
open "/Applications/Spaceman.app"
```

Spaceman opens a four-step setup tour: `Welcome`, `Give Spaceman window access`,
`Your workspaces`, then `Try it`. Choose `Get started` and grant Accessibility access in
**System Settings > Privacy & Security**. `Your workspaces` shows the windows open now as miniature
workspaces and suggests where each app would tile; click or drag an icon to move it, or `Skip`.
Tiling stays paused while the tour is open, so granting permission never rearranges windows behind
it; pressing `Arrange & start` moves them, `Skip` starts tiling without moving windows across workspaces, and `Undo & restore` on `Try it` puts them back.
`Try it` teaches the shortcuts on a miniature desktop - `Option+2` and `Option+1` to switch
workspaces, `Option+Shift+Space` to float, `Option+Shift+F` to fill the screen - and
`Launch at login` lives there. None of your real windows move while it has the keyboard.

The permission list is named **Accessibility** through macOS 26, **Device Control and Data Access**
on macOS 27.0 through 27.2, and **System & App Protection Override** on macOS 27.3 and later. On 27.3
and later System Settings refuses dragged app tiles: click the Privacy & Security notification, or
use the list's `+` button to add Spaceman. Never tell someone to drag Spaceman into that list, and
never float a drag guide over System Settings there.

Source, issues and releases: <https://github.com/anomalyco/spaceman>.

## Verify

The CLI ships inside the bundle:

```sh
mkdir -p "$HOME/.local/bin"
ln -sf "/Applications/Spaceman.app/Contents/MacOS/spaceman" "$HOME/.local/bin/spaceman"
"$HOME/.local/bin/spaceman" ctl status   # healthy: "mode":"automatic" and "busy":false
```

## Controls

| Keys | Action |
| --- | --- |
| `Control+1` … `Control+0` | Switch to workspace 1 … 10 (editable in Settings › Shortcuts › Switching; not Option+number, so Option+2 can still type @) |
| `Option+Shift+1` … `Option+Shift+0` | Move focused window to workspace 1 … 10 |
| `Option+A` … `Option+Z` | Switch to a configured named workspace |
| `Option+Shift+A` … `Option+Shift+Z` | Move focused window to a configured named workspace |
| `Option+Tab` | Focus the workspace focused before this one, on any display |
| `Option+backtick` | Focus the next window in the workspace (tiles in stable order, then floating windows) |
| `Option+Shift+backtick` | Focus the previous window in that same order |
| `Option+H/J/K/L` | Focus left/down/up/right |
| `Option+Shift+H/J/K/L` | Move the focused tile |
| `Option+/` | Toggle the root split axis |
| `Option+-`, `Option+=` | Shrink/grow the focused tile |
| `Option+Shift+F` | Toggle workspace-wide Fullscreen Layout |

CLI: `spaceman ctl switch 2`, `spaceman ctl move 7`, `spaceman ctl back-and-forth`,
`spaceman ctl focus recent` (toggle the last two windows on the current workspace),
`spaceman ctl layout`, `spaceman ctl balance`, `spaceman ctl pause`, `spaceman ctl resume`.

## Configure

Config lives at `~/Library/Application Support/Spaceman/config.toml`, loaded at startup and
reloaded automatically when the file changes (`SPACEMAN_CONFIG` overrides the path; newly enabled
named-workspace letters `A`–`Z` register their built-in shortcuts on the next app start).
Workspaces 1–5 prefer the main display, 6–10 the secondary; `[[workspaces]]` entries set `monitor`
(`main`, `secondary`, a display UUID, or a display name) and/or `launch` (a single bundle ID string
or an ordered array of bundle IDs, such as `launch = ["com.mitchellh.ghostty", "com.apple.Notes"]`,
which launches closed apps on switch, reserves in-memory Ghost Slots so arriving windows land in
their final frames without reflow churn, and expires unanswered slots after 15 s; CLI: `spaceman
workspaces launch <ws> <bundle-id>...` or `--clear`). Schema version is `1`; rules are ordered and first-match. A rule
accepts ASCII case-insensitive `bundle_id`, exact `title`, and/or case-insensitive `title_contains`
matching, with an `action` of `float`, `pin`, `tile`, `route`, or `ignore`; `route` also requires
`workspace` and accepts `windows = "first"` (default) or `"all"`. To inspect or change `[settings]` keys (including TOML-only options such as `float_new_windows = true`, which opens unrecognized new windows floating while preserving explicit rules and saved placements), use `spaceman config show|get|set|reset`.

```sh
spaceman config-check "$HOME/Library/Application Support/Spaceman/config.toml"
spaceman displays
```

## Troubleshoot

- **Tiling never starts**: the setup tour is still open and waiting for `Arrange & start` or `Skip`, or
  Accessibility permission is missing. Open Settings, run the tour again, and check the menu bar item.
- **Hotkeys do nothing**: another app owns the `Option` shortcuts, or Accessibility permission is
  missing — the menu bar item reports which.
- **Windows off-screen after a crash**: reopen the same app, relaunch Spaceman, and let it restore.
  Keep `parked-windows.json` — it records where those windows return. Do not remove recovery state
  until pause or quit has restored every window.
- **Windows keep moving on their own**: another window manager is running; quit it, then
  `spaceman ctl resume`.
- **Updates**: Spaceman checks Anomaly's release service and offers `Install & restart` in Settings
  and the menu; it restores every window first.

## Uninstall

Turn off `Launch at login` in Spaceman Settings first, then restore and quit:

```sh
spaceman ctl pause   # wait for "mode":"paused" and "busy":false
spaceman ctl quit    # wait for spaceman-agent to exit
```

Confirm windows returned, then remove the app and CLI (this preserves your configuration and workspace state for a later reinstall):

```sh
rm -rf "/Applications/Spaceman.app"
rm -f "$HOME/.local/bin/spaceman"
```

(If installed via Homebrew, run `brew uninstall --cask anomalyco/tap/spaceman` instead.)

Only if you also want to erase saved configuration, workspace state, and recovery files after confirming every window has returned:

```sh
rm -rf "$HOME/Library/Application Support/Spaceman"
```
