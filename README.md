# SpaceFred 🪐

SpaceFred is Fred's fork of [Spaceman](https://github.com/anomalyco/spaceman), the experimental macOS tiling window manager from [Anomaly](https://anoma.ly/spaceman). Same logical windows, same soft spot for ones that refuse to sit still, and a name that does not pretend to be the official app. A native window, including a selected Ghostty native tab, can change its physical Accessibility identity without creating a new tile. SpaceFred keeps the logical slot and replaces its physical binding when the evidence is unambiguous. Same seat. New body. No drama. ✨

The bundle is `SpaceFred.app` (`one.frederico.spacefred`), so it can sit next to official Spaceman without sharing its updates. A source build never installs Anomaly's releases. Settings still live in `~/Library/Application Support/Spaceman`, so a config you already had comes along.

> [!WARNING]
> Disable AeroSpace, yabai, Amethyst, and every other window manager before first opening SpaceFred
> or installing it from source. Two managers can repeatedly move the same windows. Keep the parked
> window state until SpaceFred has successfully paused or quit and restored every window.

## What it does 🪟

SpaceFred currently:

- starts automatic tiling when Accessibility permission and its global hotkeys are available;
- provides ten default numbered workspaces plus opt-in named workspaces A-Z, with 1-5 on the main
  display and 6-10 on the secondary display by default;
- assigns workspaces to `main`, `secondary`, a display UUID, or an exact display name, falling back
  to the main display when a preferred display disconnects;
- persists active workspaces, nested split layouts, tile order and weights, and parked-window recovery
  metadata across restarts, and remembers each application's window placements by bundle
  identifier so reboots and startup recovery return windows to their workspaces;
- journals window arrangements and model/screen disagreements locally, summarized by
  `spaceman doctor` and, with the `[labs] activity` switch on, in Settings (`Activity`);
- shows a non-activating Workspace HUD capsule on each display on workspace switches,
  cross-workspace moves, and layout toggles (`[settings] hud = true`): a row of that display's
  workspaces, drawn as numbers and app icons by default or (`hud_style = "layouts"`) as their layouts with app
  icons, with a marker that travels to the one you are on. It sits above the bottom edge by default
  or below the top one (`hud_position = "top"`), follows quick switches without restarting, and
  honors Reduce Motion. `workspace_order` sets the order the HUD, menu bar menu, and three-finger
  swipes list workspaces in, such as the keyboard row `Q W E R T Y`;
- can register its signed app bundle with macOS to launch automatically at login;
- supports directional focus and movement across displays, drag-to-reorder/nest, mouse and keyboard
  resizing, balancing, and a workspace-wide Fullscreen Layout;
- sends a browser, Finder, or terminal tab to another workspace as its own window
  (`spaceman ctl move-tab 2`) through the app's own `Move Tab to New Window`;
- keeps movable non-resizable and rule-floated windows with their logical workspace without tiling
  or resizing them, floats small utilities such as Stickies and Calculator by default, and can pin
  a floating window on every workspace of its display (`action = "pin"` or `spaceman ctl pin`);
- exposes a local CLI over a user-only Unix socket.

SpaceFred uses Accessibility APIs to observe, focus, move, and resize eligible windows. It requires no
SIP change. Read [Security and privacy](docs/security-and-privacy.md),
[Compatibility](docs/compatibility.md), and [Limitations](docs/limitations.md) before trying it.

## Upstream Spaceman preview 📦

This is Anomaly's official app, not SpaceFred. It is a Developer ID-signed, notarized arm64 build for
Apple silicon Macs. It remains experimental; read [Known limitations](docs/limitations.md) before
installing it. It updates itself from Anomaly and uses bundle ID `anomaly.spaceman`.

Download the notarized Apple silicon build from [anoma.ly/spaceman](https://anoma.ly/spaceman), or
install it from Terminal:

```sh
curl -fL https://anoma.ly/spaceman/download/macos-arm64 -o /tmp/Spaceman.zip \
  && ditto -x -k /tmp/Spaceman.zip /Applications && open /Applications/Spaceman.app
```

Optionally verify `/tmp/Spaceman.zip` against its
[SHA-256 checksum](https://anoma.ly/spaceman/download/macos-arm64.sha256) first, and link the
bundled CLI into `PATH`:

```sh
mkdir -p "$HOME/.local/bin"
ln -sf "/Applications/Spaceman.app/Contents/MacOS/spaceman" "$HOME/.local/bin/spaceman"
```

Release builds update themselves from Anomaly's release service when you choose `Install & restart`
or quit, restoring every parked window before swapping the app bundle.

## Install from source 🛠️

Source builds are distinct from the notarized preview artifact. Sign a local build with your
`Developer ID Application` identity, or with `Apple Development` if that is what the keychain has.
Public releases stay on Developer ID.

Requirements: macOS, Xcode command-line tools, Rust 1.100.0, and one of those signing identities.

From an existing repository checkout, first disable every other window manager, then run:

```sh
./scripts/install-app.sh
```

Set `SPACEMAN_CODESIGN_IDENTITY` if auto-detection does not choose the desired identity. The script
builds and signs `target/SpaceFred.app`, installs it at `/Applications/SpaceFred.app`, links the CLI to
`~/.local/bin/spaceman`, and opens the app.

## Quickstart

On a fresh install without Accessibility access, SpaceFred opens its setup tour so you can grant
Accessibility permission in System Settings › Privacy & Security, preview or adjust a title-free
workspace layout for your open windows, and start tiling with `Arrange & start` (choosing `Skip`
starts tiling right away without moving your open windows across workspaces; closing the tour
window early keeps SpaceFred paused across launches until you resume). Once
Accessibility permission and global shortcuts are available, automatic tiling starts at launch.

| Shortcut | Action |
| --- | --- |
| `⌃1` … `⌃9`, `⌃0` | Switch to workspace 1 … 10 (repeat on the focused workspace to cycle tiles) |
| `⌥⇧1` … `⌥⇧9`, `⌥⇧0` | Move the focused window to workspace 1 … 10 |
| `⌥A` … `⌥Z` / `⌥⇧A` … `⌥⇧Z` | Switch or move the focused window to an enabled named workspace |
| `⌥Tab` / `⌥⇧Tab` | Focus the previous workspace / move the focused workspace to the next display |
| `⌥H` `⌥J` `⌥K` `⌥L` | Focus left, down, up, or right (including across displays) |
| `⌥⇧H` `⌥⇧J` `⌥⇧K` `⌥⇧L` | Move or nest the focused tile in that direction |
| `` ⌥` `` / `` ⌥⇧` `` | Focus the next or previous window on the workspace (tiles, then floats) |
| `⌥/` · `⌥-` `⌥=` | Flip the root split axis · shrink or grow the focused tile by 50 pt |
| `⌥⇧F` · `⌥⇧Space` | Toggle workspace Fullscreen Layout · float or retile the focused window |
| 3-finger swipe left/right | Step to the next or previous occupied workspace on the display under the pointer |

Every shortcut can be rebound in Settings › Shortcuts (`⌘,`) or `[shortcuts]` in `config.toml`, and
`Base modifier` moves all built-in shortcuts at once (`⌥`, `⌃⌥`, or `⌃⌥⌘`). While that base is
Option, Switch to space stays on Control. Trackpad swipes support
3 or 4 fingers (`Workspace swipe` in Settings › Shortcuts) and follow macOS Natural scrolling; set
macOS's "Swipe between full-screen applications" to the other finger count or off so both do not
fire together.

By default, workspaces `1`–`5` live on the main display and `6`–`10` on the secondary display (or
set `per_display_workspaces = true` for independent `1`–`10` per display). New windows split in
Dwindle or Columns order, small utilities such as Calculator and Stickies float automatically, and
a non-activating Workspace HUD capsule shows workspace switches on each display (`Icons` or
`Layouts`, bottom or top edge).

Spaceman reloads `~/Library/Application Support/Spaceman/config.toml` live when edited in Settings,
an editor, or the CLI (full annotated template in [config.example.toml](config.example.toml)):

```toml
version = 1

[[workspaces]]
workspace = 2
launch = "com.tinyspeck.slackmacgap"

[[rules]]
bundle_id = "com.apple.Safari"
title_contains = "Work"
action = "route"
workspace = 3
```

Artifact users do not need a Developer ID identity. See [Releasing](docs/releasing.md) for the
maintainer workflow.

## First open 👋

1. Disable every other window manager. For AeroSpace: `aerospace enable off`.
2. Open SpaceFred: `open "/Applications/SpaceFred.app"`.
3. On a fresh install, SpaceFred opens its four-step setup tour when Accessibility access is missing.
   Choose `Allow` and grant SpaceFred access in **System Settings > Privacy & Security** (the
   Accessibility list, named System & App Protection Override on macOS 27.3 and later). If Stage
   Manager or macOS edge tiling is on, or another window manager is running, that step lists it
   with `Turn off` or `Quit`.
4. `Your workspaces` shows where the windows open now would go: browsers on workspace 1, editors
   and terminals on 2, chat and mail on 3, documents on 4, media on 5, at most two tiles a workspace
   on a laptop display, with small utilities left floating. Click or drag an app's icon to move it,
   then press `Arrange & start`, or `Skip` to leave every window where it is.
5. `Try it` is a miniature desktop that teaches four shortcuts, one prompt at a time: `⌃2` and
   `⌃1` switch workspaces, `⌥⇧Space` floats a window and tiles it again, `⌥⇧F` turns
   Fullscreen Layout on and off, and `⌃1` again brings the window behind forward. Only the
   keyboard moves it, and while the setup window has the keyboard those presses move the miniature
   and none of your windows. `Modifier` under the prompt changes the base modifier; while that
   base is Option, Switch to space stays on Control. `Launch at login` is here too, and
   `Undo & restore` pauses tiling and puts every window back where it was.
6. Confirm operation with `spaceman ctl status`.

Automatic tiling starts with `Arrange & start`. A fresh install holds it until then, so granting
Accessibility never rearranges your windows behind the setup window; `Skip`, or closing the tour
once Accessibility is granted, leaves SpaceFred paused until you choose `Resume Tiling` or it next
launches. The arrangement moves the windows that are open and writes no `route` rule. Small
utilities such as Calculator and Stickies float by default with no rule; it saves a `float` rule
only for another app you float on the board, and a `tile` rule for a utility you tile. Without
Accessibility permission, the menu reports the permission error and tiling remains paused. While
tiling, the menu lists each display's workspaces (the visible one checked, plus any holding windows,
with their apps' icons); choosing one switches to it. The menu actions are `Setup Tour…` (while
Accessibility is missing), `Pause Tiling` (or `Resume Tiling` while paused), `Workspace HUD`,
`Launch at Login`, `Settings...` (`⌘,`), `Check for Updates...`, and `Quit SpaceFred` (`⌘Q`). Settings
includes `General`, `Layout` (Dwindle or Columns new-window tiling, window gaps, screen-edge padding,
and a single-window width for wide displays, over a live preview), `Rules`, `Workspaces`,
`Shortcuts` (a Switching section records each space's shortcut), with `[labs] activity = true`,
`Activity` (title-free arrangement diagnostics and process vitals), and `Labs` (a switch for each
experimental feature, all off by default). If macOS requires approval, the login item action opens
**System Settings > General > Login Items & Extensions**.

## Everyday use ⌨️

Core controls:

| Keys | Action |
| --- | --- |
| `Control+1` ... `Control+9`, `Control+0` | Switch to workspace 1 ... 10 |
| `Option+Shift+1` ... `Option+Shift+0` | Move the focused window to workspace 1 ... 10 |
| `Option+A` ... `Option+Z` | Switch to a configured named workspace |
| `Option+Shift+A` ... `Option+Shift+Z` | Move the focused window to a configured named workspace |
| `Option+Tab` | Focus the workspace focused before this one, on any display |
| `Option+Shift+Tab` | Move the focused workspace to the next display |
| Option-backtick | Focus the next window in the workspace, tiled or floating |
| Option-Shift-backtick | Focus the previous window in the workspace |
| `Option+H/J/K/L` | Focus left/down/up/right |
| `Option+Shift+H/J/K/L` | Move the focused tile left/down/up/right |
| `Option+/` | Toggle the active layout's root split axis |
| `Option+-`, `Option+=` | Shrink/grow the focused tile by 50 pixels |
| `Option+Shift+F` | Toggle Fullscreen Layout without native fullscreen |
| `Option+Shift+Space` | Float the focused window above the tiles, or tile it again |
| Three-finger swipe left/right | Next/previous occupied workspace on the display under the pointer |

### Can't type @? We got you. 🌍

On a Portuguese macOS layout, `@` is Option+2. Spaceman used to grab Option+number for workspace
switching, which meant the `@` key never got a word in. Switch to space now defaults to
**Control+number**, never Option+number, so the character keys stay yours.

Those ten shortcuts are editable in **Settings › Shortcuts › Switching**. Click a row, press any
chord (or ⌫ for none). Esc cancels. Each choice is saved in `config.toml` and registered live.
**Reset to Defaults** puts them back on Control+number. If a chord types a character on the active
keyboard layout, the row says so. Spaceman never changes macOS Mission Control shortcuts. It only
looks at which of those are enabled, and when one already uses a chord, Spaceman leaves that key
alone and the row tells you.

The swipe shares three fingers with macOS's "Swipe between full-screen applications"; set that to
four fingers or off in Trackpad settings so only one of them moves, or keep it: turn on **Swipe switch** in
Settings › Labs, then turn off **Swipe to switch workspace** in Settings › Shortcuts. If you use
Accessibility's three-finger drag, macOS moves its own swipes to four fingers; turn on **Four-finger
swipe** in Settings › Labs to move SpaceFred's swipe to four fingers too. Like macOS Spaces, the swipe follows
Natural scrolling: with it off, swiping right goes to the next workspace.

Every shortcut can be rebound in `config.toml`'s `[shortcuts]` table, for example to match a Linux
tiling setup; see [Configuration › Shortcuts](docs/configuration.md#shortcuts). While the base
modifier is Option (the default), Switch to space stays on Control. Choosing another base modifier
moves those shortcuts with the rest of the built-ins.

Character shortcuts follow the active macOS keyboard layout. Workspace digits remain the physical
ANSI number row, and Tab remains physical Tab. See [Controls](docs/controls.md) for drag, resize,
balance, CLI, and socket behavior.

By default (`settings.layout = "dwindle"`), each new window splits the focused (or most recently
added) tile along its longer side—side by side then alternating vertically on landscape displays,
and top-to-bottom first on portrait monitors. Set `settings.layout = "columns"` (or pick
`Columns` in **Settings › Layout**) to add new windows as equal siblings instead. When an app closes its last window,
neighboring tiles can expand as soon as the app confirms the close. When apps refuse to fit side by side,
SpaceFred can temporarily stack adjacent tiles and restore the requested split when space allows.

Commands and completed gestures wait in arrival order when the worker is busy; repeated resize or
focus commands are not collapsed into one. Workspace switches keep the outgoing windows visible if
incoming parked windows cannot finish restoring. Parking targets are checked against every attached
display, including middle displays in three-display arrangements.

```sh
spaceman ctl status
spaceman ctl switch 2
spaceman ctl move-tab 2
spaceman doctor 24
spaceman config-check "$HOME/Library/Application Support/Spaceman/config.toml"
```

## Configure 🧩

SpaceFred reads `~/Library/Application Support/Spaceman/config.toml` at startup (the same folder official Spaceman uses, so existing settings carry over) and reloads rule,
display, and HUD (on/off, style, and screen edge) edits automatically when the file changes. See the exact current schema and
[config.example.toml](config.example.toml) in [Configuration](docs/configuration.md).

```sh
spaceman ctl pause
spaceman ctl status   # wait for "mode":"paused" and "busy":false
spaceman ctl quit
```


## Privacy & Safety

- Uses standard macOS Accessibility APIs to observe, focus, move, and resize eligible normal-level windows
  (plus rescuing off-screen modal dialogs on layers 0, 3, and 8 when their workspace restores or receives
  focus, and pressing the focused app's `Move Tab to New Window` menu item on `move-tab`), plus narrow private
  window-ID and SkyLight focus/hotkey symbols that work with System Integrity Protection enabled.
  Mac App Store distribution is not supported, and Screen Recording permission is never requested.
- Keeps window titles and `AXDocument` paths out of logs, `spaceman doctor`, `spaceman ctl debug`,
  snapshots, the Workspace HUD, Window Overlay, and the `⌘Tab` switcher. Multi-window apps store
  them only in local mode-`0600` `window-memory.json` to match windows across restarts.
- Sends no telemetry or analytics. Source builds make no network requests, and release builds
  connect only to `https://anoma.ly/release/spaceman` for SHA-256 and Developer ID-verified updates.
- Records each inactive-workspace window's original frame in `parked-windows.json` before parking it
  off-screen, and removes that entry only after restoration is confirmed.

See [Security and privacy](docs/security-and-privacy.md) and [SECURITY.md](SECURITY.md) for the
full data model and vulnerability reporting.

## Recover or remove 🛟

Never delete `parked-windows.json` first when troubleshooting: it records where off-screen windows
belong. If SpaceFred crashed or exited after its 15-second quit timeout with windows still parked,
reopen `/Applications/SpaceFred.app` so startup recovery restores them; see
[Recovery and uninstall](docs/recovery.md).

## Documentation 📚

- [Configuration](docs/configuration.md): `config.toml` schema, window rules, workspace launch/display settings, gaps, shortcuts, and Labs
- [Controls](docs/controls.md): keyboard shortcuts, pointer drag/resize, trackpad swipes, Labs UI, menu bar, CLI, and `spaceman://` deep links
- [Recovery and uninstall](docs/recovery.md): pause, quit, crash recovery, `spaceman doctor`, and safe removal
- [Security and privacy](docs/security-and-privacy.md): Accessibility scope, local state files, updater verification, and private APIs
- [Compatibility](docs/compatibility.md): macOS requirements, window eligibility, native tabs, and multi-display behavior
- [Known limitations](docs/limitations.md): current preview status, macOS Spaces interactions, and configuration scope
- [Development](docs/development.md): dev loop, `scripts/check`, dry-run probes, and isolated live harnesses
- [Releasing](docs/releasing.md): CI release workflow, signing and notarization, and legacy Sparkle feed
- [Design system](docs/design-system.md): Rune Settings tokens, layout rails, and headless scene verification

## Contributing

SpaceFred is a personal fork. Upstream Spaceman does not take pull requests; ideas for the
official app go to [an issue there](https://github.com/anomalyco/spaceman/issues).

## License

MIT