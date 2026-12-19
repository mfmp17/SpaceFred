# Development

Read [AGENTS.md](../AGENTS.md) before changing implementation; it defines Spaceman's architecture
and safety invariants.

## Dev Loop

```sh
scripts/dev          # build and install now, then again on every save
scripts/dev --once   # build and install once
```

Each install restores every window, swaps `/Applications/SpaceFred.app`, and resumes tiling, so
workspaces and layouts come back. `scripts/install-app.sh --bundle PATH --wait-idle SECS` installs a
built bundle once the keyboard and mouse have been idle; the updater
(`scripts/spaceman-updater`, set up with `scripts/install-updater`) uses it to keep the installed
app on `dev`.

Installation waits up to 60 seconds for restoration. If it times out, the update aborts and keeps
the installed bundle. A background recovery watcher waits up to 5 minutes for the old process to
exit and reopens that bundle if it does, resuming tiling if it was automatic before the restart.

## Verify

```sh
scripts/check            # fmt, file-size, folder-shape, metadata, installer, clippy, tests, audit, CA roots, replay, config, website
scripts/check --no-web   # same checks without website/
```

Pull requests run `.github/workflows/pr-tests.yml`. The Linux job covers the portable host suite
(`cargo test --locked -p spaceman`), formatting, file-size, folder-shape, `cargo audit`, fixture
replay and the example config. The macOS job runs the full package tests and clippy. That macOS job
uses `macos-15-intel` so a scarce `macos-latest` (`macos-26-arm64`) runner cannot cancel the only
PR test signal. `scripts/check` remains the local gate before merge.

Focused non-window unit suites and read-only / dry-run probes:

```sh
cargo test --locked --lib app::tests::reliability
cargo test --locked --lib app::input::tests
cargo test --locked --lib layout_tree::tests
cargo test --locked --lib geometry::tests

cargo run --locked -- config-check config.example.toml
cargo run --locked -- displays
cargo run --locked -- snapshot
cargo run --locked -- retile
cargo run --locked -- watch 20
```

Render headless Settings scenes before and after UI changes
([Design system › Verification](design-system.md#verification)):

```sh
cargo run --locked -p spaceman-agent -- --list-scenes
OUT=captures/after SIZES="860x580 920x660" THEMES="dark light" scripts/snap-set.sh general hud-customize
```

Commands passed `--apply` and `Spaceman.app` move real windows: disable other window managers and
use disposable windows first (the `live-*.sh` scripts below instead require AeroSpace initially so
they can capture and restore its baseline).

## Live Acceptance

```sh
./scripts/build-app.sh
./scripts/live-ghostty-tabs.sh
./scripts/live-workspaces.sh
```

`live-workspaces.sh` requires a current signed bundle at `target/SpaceFred.app`; build it with
`./scripts/build-app.sh` first. It isolates control and recovery files with
`SPACEMAN_APPLICATION_SUPPORT`. `live-ghostty-tabs.sh` instead uses `cargo run` to start a scoped,
non-persistent `watch-window` process. Both restore their baseline but still exercise live
Accessibility writes. Start them with AeroSpace enabled, read each script, preserve unrelated
windows, and confirm its expected display and Ghostty assumptions. Never run a destructive live test
on a user's normal workspace merely because unit tests pass.

## Live Gauntlet

```sh
./scripts/build-app.sh
./scripts/gauntlet.sh                                 # local disposable Mac/VM
./scripts/gauntlet.sh --host user@test-mac            # remote Mac over SSH (GAUNTLET_SSH overrides ssh)
./scripts/gauntlet.sh --only switch,reflow --reflow-budget-ms 300
```

The gauntlet runs a real `Spaceman.app` against three disposable windows and checks every step
twice: against the window server (`CGWindowListCopyWindowInfo` bounds, on-screen state, front
window, frontmost app) and against Spaceman's own `ctl debug`, `ctl status`,
`parked-windows.json`, `agent.log` and `spaceman doctor`. It covers boot and tiling, workspace
switches and parking, focus (directional, repeat switch, `focus next`), minimize and hide reflow
against a time budget, float, the Scratchpad, a hard kill and relaunch, and a clean quit that must
put every parked window back. Nothing is judged by eye.

Each run writes `receipt.json` (every step with its timing, expected and measured frames),
`snapshots/` (title-free `ctl debug` and window-server state after each step), `doctor.txt`, and
the run's `state/` (`agent.log`, `journal.jsonl`, `parked-windows.json`,
`workspace-state.json`) to `--out` (default `/tmp/spaceman-gauntlet-<timestamp>`). It exits 1 if any
step fails.

Isolation: Spaceman starts through LaunchServices with `SPACEMAN_APPLICATION_SUPPORT` and
`SPACEMAN_CONFIG` pointing into the receipt directory and `SPACEMAN_DISABLE_UPDATES=1`. Its config
ignores every app already running, so it only ever tiles, parks or focuses the gauntlet's own
windows, and each window is a separate process the gauntlet closes at the end. It refuses to start
while another Spaceman, AeroSpace, yabai or Amethyst runs. Interrupting it quits Spaceman (which
restores parked windows) and closes the test windows.

The target Mac needs a logged-in desktop and Accessibility granted to the Spaceman.app under test.
The grant follows the signing identity. A Developer ID grant covers later Developer ID builds;
an Apple Development build needs its own grant and does not carry over. Windows appear on that
Mac's main display. A disposable macOS VM is the best place to run it; `--host` copies both apps there over ssh and
copies the receipt back, and `GAUNTLET_SSH` replaces the ssh command (a key, a jump host).
The harness itself is `scripts/gauntlet/*.swift`, compiled by `gauntlet.sh` into
`target/gauntlet/SpacemanGauntlet.app` with `swiftc`; the target Mac needs no developer tools.

## Documentation Checks

Update `README.md` and `docs/` in the same change whenever controls, menu labels, config keys, CLI
commands, paths, privacy output, or recovery semantics change:

```sh
rg -n '\[[^]]+\]\([^)]+' --glob '*.md'
rg -n 'Pause Tiling|Resume Tiling|Settings\.\.\.|Quit SpaceFred' --glob '*.md'
rg -n 'Automatic Tiling|Retile Now|starts paused|paused startup' --glob '*.md' --glob '!docs/development.md'
git diff --check
```