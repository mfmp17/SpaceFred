# Security And Privacy

## Accessibility Scope

Spaceman needs macOS Accessibility permission to enumerate eligible application windows, read their
role, state, title, `AXDocument` URL/path, position, and size, determine focus, and focus, move,
or resize them. It also reads
the on-screen Core Graphics window list, display topology, keyboard input source, pointer position,
and mouse-button state needed for tiling and gestures. Two listen-only event taps watch three- and
four-finger trackpad swipes and Option key presses. The key tap reads only the virtual key code and
modifier flags of presses with Option held, never characters, to notice a Spaceman shortcut macOS
did not deliver, and the moment Option goes down, to say so when Secure Input keeps a shortcut
from running; other presses are ignored and nothing is stored. To name the app holding Secure
Input, Spaceman reads `IsSecureEventInputEnabled()` and the process ID macOS lists for this
session's console user in the IORegistry, then that process's executable path; it never enables
Secure Input itself. The setup tour's Try it step uses
the same kind of tap, only while that step is on screen, to hear the four shortcuts it teaches.
While the setup window has the keyboard on that step, Spaceman's global hotkeys are held off, so
those shortcuts move the step's miniature desktop and no real window.

With `[labs] command_tab = true` the Option key tap also notes Command coming up, to end a `⌘Tab`
switcher session. The switcher adds one active tap at `kCGHIDEventTap`, created off and turned on
only while the switcher is on screen, never while you type: it reads virtual key codes and the
Shift flag, never characters, and swallows only the switcher's own keys (`Tab`, `Esc`, backtick,
arrows, `H`/`J`/`K`/`L`, `1`-`9`, `M`, `Q`). `Q` and `Shift+H` ask the selected window's
app to quit or hide through `NSRunningApplication`, as `⌘Q` and `⌘H` in it would.

The permission is broad because macOS grants Accessibility at application scope. Spaceman limits its
own writes to eligible standard, non-minimized, non-fullscreen windows whose position is settable.
Resizable windows may be moved and resized; movable non-resizable windows may be parked off-screen
and restored without changing their size. The one action Spaceman performs inside another app is
`move-tab`: when you run it, Spaceman reads the focused app's trailing menu-bar menus (item
identifiers, titles, and enabled state, never stored) to find its own `Move Tab to New Window`
command and presses it. It does not require disabling System Integrity Protection.

## Data Handling

Spaceman has no telemetry or analytics. Release builds check Anomaly's release service for updates:
10 seconds after launch, then hourly (every 15 minutes on the dev channel) and on
`Check for Updates...`, they request `https://anoma.ly/release/spaceman/desktop/<channel>.json` over
HTTPS with the system's TLS and trusted roots and no redirects. The only thing a request says about
the install is `User-Agent: spaceman/<channel>/<version>` (the channel and version the build was
released as), plus `If-None-Match` with the manifest's last ETag and `Range` to resume an
interrupted download. A newer release's zip is downloaded only
from `https://anoma.ly/release/spaceman/files/`, and is used only once its size and SHA-256 match the
manifest and the `Spaceman.app` inside it is `anomaly.spaceman`, passes
`codesign --verify --deep --strict` against Anomaly's notarized Developer ID requirement
(`app/update-requirement.txt`), and carries team `5NZ4Q7NXJ4`. Automatic installation is off: the
update waits for `Install & restart` or a quit, either of which restores every parked window before
the bundle is swapped (`renamex_np`); only `Install & restart` relaunches. Downloads, the install's
rollout bucket (a random 0–99 that never leaves the Mac) and `installed.json` (which release the
updater last installed) live in `~/Library/Application Support/Spaceman/updates/`. Builds from
source never check. An install in a location the user can't write to checks, but only offers the
zip, which `Download` opens in the browser. `SPACEMAN_DISABLE_UPDATES=1` turns checks off for a
launch.
Other runtime data stays on the Mac unless the user shares CLI output or files.

The optional `Launch at Login` menu action registers or unregisters the signed main app through
macOS Service Management. Registration is stored and enforced by macOS; Spaceman does not install a
separate helper, daemon, or launch-agent plist.

The setup tour suggests an arrangement from the windows open at that moment. The suggestion is
computed on the Mac from each app's bundle ID, its `Info.plist` `LSApplicationCategoryType`, window
sizes and resizability, and each display's width; window titles are never part of it, and nothing is
sent anywhere. The tour's permission step reads two switches in the `com.apple.WindowManager`
preferences (`GloballyEnabled` for Stage Manager, `EnableTilingByEdgeDrag` for macOS edge tiling)
and writes one only when you press its `Turn off`, which System Settings › Desktop & Dock undoes.

Spaceman reads window titles and `AXDocument` paths for config-rule matching (including
`title_contains`) and for matching multi-window applications across restarts. They may be stored
locally in mode-`0600` `window-memory.json` solely for placement recall, and are explicitly
excluded from serialized observations, `workspace-state.json`, `parked-windows.json`, the
arrangement journal, `agent.log`, `spaceman ctl debug`, `spaceman doctor`, fixtures, and
`spaceman hud` output.

The Workspace HUD shows each workspace's app icons. The runtime sends the agent each window's bundle
identifier and its layout rectangle, never a title, and the agent reads the icons from the installed
apps on the Mac. Nothing about the HUD is written to disk or logged.

Local files live under `~/Library/Application Support/Spaceman/`:

- `config.toml`: user-authored configuration;
- `workspace-state.json`: active workspace selectors, previous-workspace history, the display
  selector each connected display (by its display UUID) showed last, logical slots,
  last-focused tile intent, Fullscreen Layout state, floating-window ownership, hand-pinned floating
  windows, and layout trees;
- `parked-windows.json`: physical process/window identifiers and original frames needed for recovery;
- `window-memory.json`: mode `0600`; per-application bundle identifiers with each remembered
  window's workspace, floating state, last frame, and optional local `AXDocument` path and window
  title, used solely to match and restore multi-window placements after relaunches and reboots;
- `agent.log`: timestamped diagnostic events (switches, parking, restoration, ownership changes) with
  process/window identifiers and frames, never window titles. Focus-follow switches also record
  how long ago a key, click, or modifier change happened and whether Command was held, never which
  keys were pressed; mode `0600`, moved to `agent.log.prev`
  (replacing any previous generation) past 5 MB at the next launch. Terminal launches keep
  diagnostics on stderr instead;
- `journal.jsonl` and `journal.jsonl.1`: the arrangement journal summarized by `spaceman doctor`.
  It records process IDs, window-server IDs, bundle identifiers, frames, workspace ownership, parked
  state, debounced model/screen disagreements, and Secure Input holds of 1.5 seconds or longer or
  that swallowed an Option press (the process ID and app name macOS reports holding it, and how
  long), never window titles or keys typed; mode `0600`, rotated past
  4 MiB with one previous generation kept. App-bundle and terminal launches both write it;
- `command-tab.json`: mode `0600`, present only while the `⌘Tab` switcher Lab has the Dock's
  `⌘Tab` turned off: the agent's and its watchdog's process IDs, nothing else;
- `control.sock`: local Unix control socket, mode `0600`;
- `control.lock`: single-agent lock, mode `0600`.

`workspace-state.json` and `parked-windows.json` contain application process/window identity,
bundle identifiers, and geometry, never window titles or `AXDocument` paths. `window-memory.json`
is written atomically at mode `0600` and may store local window titles and `AXDocument` paths for
recall. The code uses atomic replacement for the JSON state files and restricts the Application
Support directory to mode `0700`; do not sync or publish recovery state without reviewing it.

## Native Interfaces

Most integration uses macOS Accessibility, AppKit, Carbon hotkeys, Core Foundation, and Core Graphics.
Spaceman dynamically resolves the private `_AXUIElementGetWindow` function to associate an
Accessibility element with a Core Graphics window ID. If that symbol disappears or changes, window
discovery can fail. This private API prevents Mac App Store distribution and is a compatibility and
review risk for any public release.

With `[labs] command_tab = true`, Spaceman also dynamically resolves SkyLight's private
`CGSSetSymbolicHotKeyEnabled` and `CGSIsSymbolicHotKeyEnabled` (from the loaded CoreGraphics
image, else `/System/Library/PrivateFrameworks/SkyLight.framework`) to turn the Dock's `⌘Tab` and
`⌘⇧Tab` (symbolic hotkeys `1` and `2`) off while its own switcher has them, and on again. If the
symbols are missing the Lab stays inert. That switch is session-wide and survives the process that
flips it, so Spaceman never turns it off without a watchdog: a second `spaceman-agent` process,
started with `--symbolic-hotkey-watchdog`, that holds the read end of an anonymous pipe whose only
write end is the agent's. It loads SkyLight, says it is ready, and blocks in `read`; only then does
the agent turn `⌘Tab` off. However the agent ends (quit, crash, `kill -9`) the kernel closes its end
of the pipe and the watchdog turns `⌘Tab` back on within a few milliseconds, then exits. The
agent also turns it back on itself when tiling pauses, Settings records a shortcut, the setup tour
practices, it quits, or it panics on the main thread, and at launch whenever `command-tab.json`
says an earlier agent left it off. `spaceman ctl restore-command-tab` turns it on whatever turned it
off, with or without a running agent. The watchdog reads nothing and writes nothing but that one
record.

See [SECURITY.md](../SECURITY.md) for vulnerability reporting.
