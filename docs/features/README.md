# Feature Map 🗺️

What a SpaceFred user can do. SpaceFred is Fred's fork of Anomaly's Spaceman: same map, different
bundle, and it does not install Anomaly's releases. Behavior is described from the user's point of
view, and
[Controls](../controls.md) and [Configuration](../configuration.md) remain the reference for exact
keys and schema. If a shortcut and this page ever disagree, trust those two and then fix this page. 🔧

```ts
docs/features/
├── README.md               // this index: availability, prerequisites, evidence rules
├── workspaces.md           // switch, move, hide/reveal, where new windows go
├── tiling.md               // split layouts: focus, reorder, drag, resize, balance, axis
├── fullscreen-layout.md    // workspace-wide stacked "every window fills the display" mode
├── scratchpad.md           // Lab: windows hidden off-screen until summoned
├── setup-tour.md           // first run: permission, the suggested arrangement, Try it
└── restarts-and-recovery.md // what survives restarts/relaunches/reboots, restoration, doctor
```

## Availability 📦

Baseline: `dev` at 0.3.5 (`0d1b39f`). Everything below except named workspaces and
secondary-display workspaces ships in the notarized preview at
<https://anoma.ly/spaceman/download/macos-arm64> and in source builds.

| Surface | Status |
| --- | --- |
| Workspaces, tiling, Fullscreen Layout, parking/restoration | Preview artifact and source builds |
| Parking exemption, remembered placements (`window-memory.json`), arrangement journal, `spaceman doctor` | Preview artifact and source builds |
| Settings › Labs | One off-by-default switch per `[labs]` feature, written to `config.toml`; `spaceman://labs/<slug>` highlights a row. Covered by `agent/src/panes/labs.rs` and `agent/src/panes/tests.rs` |
| Single-process Rune Settings, four-step [setup tour](setup-tour.md), non-activating Workspace HUD (`[settings] hud`), dimmed paused menu bar glyph & `[settings] pause_on_builtin_display` auto-pause/resume with transient HUD toast | Preview artifact and source builds |
| Named workspaces A-Z | Opt-in: enabled by a `route` rule or `[[workspaces]]` entry |
| Custom shortcuts (`[shortcuts]`) | Preview artifact and source builds; rebind, unbind, or replace the built-in keys in `config.toml` or by recording a chord in Settings › Shortcuts, with a base `modifier` for the built-ins, applied live without a restart. Switch to space 1–10 defaults to Control+number (not Option+number) while the base is Option, and each one is its own recorder under Settings › Shortcuts › Switching, including clear and Reset to Defaults. An enabled Mission Control shortcut on the same chord is left for macOS. Covered by unit tests in `src/shortcuts.rs`, `src/hotkeys.rs`, `src/config.rs`, `src/input_supervisor/` (live re-registration, recording holds, rollback), `src/app/app_loop/live_shortcuts.rs`, `agent/src/rules/shortcuts/tests.rs`, and `agent/src/panes/shortcuts/`; no live harness exercises a rebound chord or live re-registration yet |
| Scratchpad (`[labs] scratchpad`) | Opt-in Lab in source builds; off by default, shortcuts register only when on |
| Empty workspace focus (`[labs] empty_workspace_focus`, Settings › Labs › Workspaces › `Focus empty workspaces on other displays`) | Opt-in Lab in source builds; off by default, an empty workspace chosen on another display is the focused one for commands until another window takes focus ([Workspaces](workspaces.md)) |
| Dragged floats join their display's workspace (`[labs] float_follows_display`) | Opt-in Lab in source builds; off by default, switched in Settings › Labs › Windows. Covered by `src/app/tests/three_display.rs` |
| Settings › Activity (`[labs] activity`) | Opt-in Lab in source builds; off by default, the pane stays out of the sidebar while `spaceman doctor` and the journal keep recording |
| Portrait edge rows (`[labs] portrait_edge_rows`) | Opt-in Lab in source builds; off by default, top/bottom display edge drop bands on portrait displays only when on |
| Physical display order and shape (`[labs] physical_displays`) | Opt-in Lab in source builds; off by default, switched in Settings › Labs › Menu bar & HUD. Menu-bar glyphs and menu sections left to right, portrait glyphs and HUD Layouts previews tall, same-named displays labelled by position. Covered by `src/app/tests/physical_displays.rs`, `src/macos/displays.rs` and `src/status_item.rs` unit tests; no live harness checks the drawn glyphs |
| Recent focus (`[labs] recent_focus`) | Opt-in Lab, switched in Settings › Labs or `config.toml`; off by default, `Option+H/J/K/L` picks the most recently focused of several bordering tiles |
| Swipe switch (`[labs] swipe_switch`) | Opt-in Lab; off by default, switched in Settings › Labs › Workspaces. With it on, `[settings] trackpad_swipe = false` (or Settings › Shortcuts › Swipe to switch workspace) stops the three-finger swipe; with it off the setting is ignored |
| Single-window height (`[labs] single_window_height`) | Opt-in Lab; off by default, switched in Settings › Labs › Windows. With it on, `[settings] single_window_max_height` (or Settings › Layout › Wide displays › Single-window height) centers a lone tile, and Fullscreen Layout, at that height on a taller display; with it off the key is ignored. Covered by `src/spacing/tests.rs`, `src/config.rs` and `src/cli/tests.rs`; no live harness |
| Menu bar icon style (`[labs] menu_bar_icon_style`) | Opt-in Lab; off by default, switched in Settings › Labs › Menu bar & HUD. With it on, `[settings] menu_bar_icon` (or Settings › General › Menu bar icon) picks `full`, `compact` (one glyph, the focused workspace's) or `off` (no status item; relaunching Spaceman opens Settings); with it off the key is ignored and the icon is shown in full. Covered by `src/app/tests/physical_displays.rs`, `src/config.rs`, `src/cli/tests/labs.rs` and `agent/src/panes/general.rs`; no live harness checks the hidden status item |
| Route every window (`[labs] route_all_windows`) | Opt-in Lab; off by default, switched in Settings › Labs › Windows. With it on, a `route` rule with `windows = "all"` routes every new window of its app, not only the first; with it off the key is ignored. `spaceman rules add --workspace <ws> --windows all` writes it. Covered by `src/app/tests/rules.rs`, `src/app/tests/reported/route_after_manual_float.rs` (issue 551), `src/app/tests/reported/route_after_rule_float.rs` (issue 664), `src/config.rs`, `src/cli/tests/labs.rs` and `agent/src/rules/filters_tests.rs`; no live harness |
| Focus follows mouse (`[labs] focus_follows_mouse`) | Opt-in Lab; off by default, switched in Settings › Labs › Windows. With it on, the visible tile the pointer moves to and rests on for about 150 ms takes focus, without moving the pointer; floats, the Scratchpad, menus, the menu bar, the Dock, the HUD and Settings never do, and nothing changes while a button is held. Covered by `src/app/tests/focus_follows_mouse.rs`, `src/app/app_loop/hover.rs` and `src/macos/tests.rs`; no live harness |
| Window overlay (`[labs] window_overlay`) | Opt-in Lab; off by default, switched in Settings › Labs › Windows. With it on and tiling on, holding the base modifier and Shift (`Option+Shift`) alone for 150 ms (320 ms just after a shortcut) dims the window under the pointer (else the focused one) and shows a card on it, and on no other window: chips for the occupied workspaces, a `+` for the next empty one and a labelled group per other display, and Float, Pin, Fullscreen Layout and swap buttons that act on that window without focusing it; a hint says what the hovered control would do; any key or hotkey hides it until the keys are let go. Covered by `src/window/overlay.rs`, `src/app/tests/window_overlay.rs` and the tests in `agent/src/window_overlay.rs` and `agent/src/window_overlay/` (`place.rs`, `card.rs`, `chips.rs`, `dim.rs`); looked at through the `overlay*` Playground scenes; no live harness ([Workspaces](workspaces.md)) |
| Four-finger swipe (`[labs] four_finger_swipe`) | Opt-in Lab; off by default, switched in Settings › Labs › Workspaces. With it on, the workspace swipe takes four fingers and three-finger swipes are left to macOS (for Accessibility "Three Finger Drag"). Covered by `src/swipe.rs` and `src/app/tests/workspace_order.rs`; no live harness |
| Workspace steps (`[labs] workspace_steps`) | Opt-in Lab in source builds; off by default. `switch next\|prev` and `move next\|prev [--follow]` in `spaceman ctl` and `[shortcuts.bindings]` (no built-in chord), listed in Settings › Shortcuts while on; bindings are skipped while off. Covered by `src/app/tests/workspace_steps.rs`, `src/workspace/tests.rs`, `src/hotkeys.rs`, `src/shortcuts.rs`, `src/control.rs`; no live harness yet |
| ⌘Tab switcher (`[labs] command_tab`) | Opt-in Lab; off by default, switched in Settings › Labs › Workspaces. With it on and tiling on (no Settings recording or tour practice), Spaceman turns the Dock's `⌘Tab`/`⌘⇧Tab` off under a `pipe()`-EOF watchdog and registers its own through Carbon (they fire during Secure Input); a quick tap goes to the previous window on any workspace with nothing shown, a hold past 120 ms or a second `Tab` opens a session whose keys a scoped HID tap swallows only while open. The Desk Switcher overlay draws miniature desk cards with no window titles (`agent/src/switcher/`). Covered by `src/switcher/tests.rs`, `src/input_supervisor/symbolic_guard.rs`, `src/macos/switcher_tap.rs`, `src/app/app_loop/command_tab.rs`, `agent/src/switcher/` and `agent/tests/symbolic_hotkey_watchdog.rs` (the real watchdog against `kill -9`); no live harness ([Workspaces](workspaces.md)) |
| Secondary-display workspaces 6-10 | Require a second display; with one display they fall back to `main` |
| Three or more displays | Assign workspaces in Settings › Workspaces (each display past `secondary` by UUID) or with `[[workspaces]] monitor = "<uuid>"` |

## Common Prerequisites 🎫

- macOS with Accessibility permission granted to `SpaceFred.app`. Without it, or without global
  hotkey registration, Spaceman starts paused and only restores parked windows.
- No other window manager running (AeroSpace, yabai, Amethyst): two managers fight over frames.
- Only standard, movable, on-screen, non-native-fullscreen `AXWindow`s are managed. Panels,
  dialogs, and other subroles are invisible to Spaceman and stay global (see
  [Compatibility](../compatibility.md)).
- CLI paths assume `~/.local/bin/spaceman` is on `PATH`; layout-changing `ctl` commands require
  automatic tiling to be enabled.

## Evidence Conventions 🧪

Each feature file labels evidence as one of:

- **Unit (FakeBackend)**: a test in `src/app/tests/` driving `WorkspaceRuntime` through the fake
  backend. Proves runtime decisions and the native calls requested, not real application behavior,
  z-order, timing, or what is painted on screen. CI runs the whole suite for every release.
- **Live harness**: `scripts/live-workspaces.sh` and `scripts/live-ghostty-tabs.sh` drive real
  hotkeys against disposable Ghostty windows. They require AeroSpace enabled initially and two
  displays.
- **Live gauntlet**: `scripts/gauntlet.sh` (see [Development](../development.md#live-gauntlet)) runs a
  real SpaceFred.app against disposable windows on one display and asserts each step against both
  the window server and Spaceman's state files, with a JSON receipt. Proves real frames, parking,
  focus, timing and restoration; it does not drive hotkeys or a second display.
- **Observed**: behavior seen in `agent.log` or `journal.jsonl` on the maintainer's machine, with the
  date. A log line proves what Spaceman requested, not what the user saw.
- **User report**: what the user saw, unverified by tooling.

Absence of a check is a **gap**, not a defect; a defect is a reproduced or reported wrong outcome.

## Keeping This Map Current 🧭

Update the affected feature file when a change alters a shortcut, CLI command, menu item, rule
semantics, what survives a restart, or which tests cover a flow. Add a new file only for a distinct
user goal, not for a new module.
