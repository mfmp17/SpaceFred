//! Setup tour orchestration and live polling.

mod arrange;
mod conflicts;
mod demo;
mod flow;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(test)]
mod motion_tests;
mod prompt;
mod sound;
mod stage;
#[cfg(test)]
mod tests;
mod try_it;
mod view;

use std::time::{Duration, Instant};

pub use arrange::Board;
pub use conflicts::Conflict;
pub use demo::Move;
pub use flow::{Effect, Flow, Input, SetupState, Step, launch_step};
pub use view::overlay;

use rune::Tx;
use spaceman::{app::UiLaunchAtLogin, onboarding_plan::Inventory, shortcuts::Modifiers};

use crate::{
    Pane, Ui, apps,
    playground::{Scene, reset_fixture},
    rules::Place,
};

const ADVANCE_BEAT: Duration = Duration::from_millis(700);
/// Wait briefly after Quit / Turn off before re-reading conflicts, so an app that quits
/// asynchronously disappears once it actually exits rather than optimistically.
const CONFLICT_RECHECK_BEAT: Duration = Duration::from_millis(450);

pub struct Tour {
    pub flow: Flow,
    /// What is on and would fight Spaceman, read on Setup and Arrange.
    pub conflicts: Vec<Conflict>,
    /// The Arrange step's plan.
    pub board: Board,
    /// The Try it step's miniature desktop, and what is pressed on it.
    pub play: try_it::Play,
    /// Concise notice shown on Arrange when Undo couldn't resize some windows back.
    pub undo_notice: Option<String>,
    advance_at: Option<Instant>,
    recheck_conflicts_at: Option<Instant>,
    /// Arrange & start was pressed, so tiling runs with the plan applied.
    started: bool,
    /// Expected `UiAgentSnapshot::undo_ack` sequence from the latest live `Undo & restore`.
    /// Snapshots strictly older than this clamp `automatic = false`; any snapshot at or newer
    /// clears it (surviving both deduplication and `false -> true` coalescing in `UiBridge`).
    pending_undo_ack: Option<u64>,
    /// The step the tour's side effects (reading conflicts, asking for the plan, listening
    /// for shortcuts) were last brought in line with.
    synced: Option<Step>,
    /// Hears the Try it step's shortcuts while it shows in a live window.
    #[cfg(target_os = "macos")]
    keys: Option<keys::Listener>,
    /// Test-only override for onboarding persistence files, avoiding global app-support state.
    #[cfg(test)]
    state_dir: Option<std::path::PathBuf>,
}

impl Tour {
    fn new(flow: Flow) -> Self {
        Self {
            flow,
            conflicts: Vec::new(),
            board: Board::default(),
            play: try_it::Play::default(),
            undo_notice: None,
            advance_at: None,
            recheck_conflicts_at: None,
            started: false,
            pending_undo_ack: None,
            synced: None,
            #[cfg(target_os = "macos")]
            keys: None,
            #[cfg(test)]
            state_dir: None,
        }
    }

    pub fn from_launch(step: Step, accessibility: bool, ui: &mut Ui) -> Self {
        look_up_demo_apps(ui);
        let status = SetupState {
            accessibility,
            ..ui_setup_state(ui)
        };
        Self::new(Flow::new(step, status, false))
    }

    pub fn manual(ui: &mut Ui) -> Self {
        look_up_demo_apps(ui);
        Self::new(Flow::new(Step::Welcome, ui_setup_state(ui), true))
    }

    /// Opens the Arrange preview when resuming from a post-skip pause.
    pub fn resume_arrange(ui: &mut Ui) -> Self {
        look_up_demo_apps(ui);
        let mut status = ui_setup_state(ui);
        if !ui.fixture {
            status.accessibility = spaceman::macos::accessibility_trusted();
        }
        Self::new(Flow::resumed_arrange(status))
    }

    /// Whether the key tap hears `mv`'s chord, so the window's own key events leave it alone.
    pub fn tap_hears(&self, mv: Move) -> bool {
        #[cfg(target_os = "macos")]
        return self.keys.as_ref().is_some_and(|keys| keys.hears(mv));
        #[cfg(not(target_os = "macos"))]
        {
            let _ = mv;
            false
        }
    }

    fn fixture(step: Step, accessibility: bool, asked: bool, ui: &mut Ui) -> Self {
        if let Some(agent) = &mut ui.agent {
            agent.accessibility = accessibility;
            // A first-run tour holds tiling until Arrange & start.
            agent.automatic = step == Step::TryIt;
            agent.launch_at_login = if step == Step::TryIt {
                UiLaunchAtLogin::On
            } else {
                UiLaunchAtLogin::Off
            };
        }
        let mut flow = Flow::new(Step::Welcome, ui_setup_state(ui), false);
        while flow.step() != step {
            if flow.step() == Step::Setup && !accessibility {
                // Force fixture into later step only when accessibility is true.
                break;
            }
            flow.on(Input::Continue);
        }
        if step == Step::Setup && asked && !accessibility {
            flow.on(Input::GrantAccessibility);
        }
        let mut tour = Self::new(flow);
        tour.board = Board::fixture_laptop();
        tour.started = step == Step::TryIt;
        if step == Step::TryIt {
            tour.play.sync_chords(&demo::chords(ui));
        }
        // A scene shows the data it was given, not this Mac's.
        tour.synced = Some(step);
        for bundle_id in tour.board.bundle_ids() {
            ui.apps.get(&bundle_id);
        }
        look_up_demo_apps(ui);
        tour
    }
}

/// The miniature desktop's windows wear their apps' icons, looked up before the view runs.
fn look_up_demo_apps(ui: &mut Ui) {
    for bundle_id in demo::APPS.iter().flatten() {
        ui.apps.get(bundle_id);
    }
}

/// Clamps strictly pre-Undo `automatic: true` snapshots from `UiBridge` until a snapshot with
/// `undo_ack >= expected` arrives (surviving both dedup and `false -> true` coalescing).
pub fn filter_agent_snapshot(ui: &mut Ui, snapshot: &mut spaceman::app::UiAgentSnapshot) {
    let Some(tour) = &mut ui.tour else {
        return;
    };
    if let Some(expected) = tour.pending_undo_ack {
        if snapshot.undo_ack.wrapping_sub(expected) < (u64::MAX / 2) {
            tour.pending_undo_ack = None;
            tour.flow.clear_awaiting_pause();
        } else {
            snapshot.automatic = false;
        }
    }
}

pub fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    let status = ui_setup_state(ui);
    let live = !ui.fixture;
    let chords = demo::chords(ui);
    let Some(tour) = &mut ui.tour else {
        return false;
    };
    let before = tour.flow.view();
    let step_before = before.step;
    let mut effect = tour.flow.on(Input::Status(status));
    if tour
        .advance_at
        .is_some_and(|at| at.elapsed() >= ADVANCE_BEAT)
    {
        tour.advance_at = None;
        if tour.flow.step() == Step::Setup {
            effect = tour.flow.on(Input::Continue);
        }
    }
    let mut conflicts_changed = false;
    if tour
        .recheck_conflicts_at
        .is_some_and(|at| at.elapsed() >= CONFLICT_RECHECK_BEAT)
    {
        tour.recheck_conflicts_at = None;
        if live {
            let refreshed = conflicts::current();
            conflicts_changed = refreshed != tour.conflicts;
            tour.conflicts = refreshed;
        }
    }
    apply(ui, effect);
    remember_step(ui, step_before);
    sync(ui);
    let chords_synced = ui
        .tour
        .as_mut()
        .is_some_and(|tour| tour.flow.step() == Step::TryIt && tour.play.sync_chords(&chords));
    let settled = settle_play(ui, tx);
    if let Some(at) = ui.tour.as_ref().and_then(|tour| tour.advance_at) {
        tx.wake_after(
            ADVANCE_BEAT
                .saturating_sub(at.elapsed())
                .max(Duration::from_millis(1)),
        );
    }
    if let Some(at) = ui.tour.as_ref().and_then(|tour| tour.recheck_conflicts_at) {
        tx.wake_after(
            CONFLICT_RECHECK_BEAT
                .saturating_sub(at.elapsed())
                .max(Duration::from_millis(1)),
        );
    }
    let after = ui.tour.as_ref().map(|tour| tour.flow.view());
    after.as_ref() != Some(&before) || settled || conflicts_changed || chords_synced
}

/// Lets a pressed key back up, a learned lesson's tick go and the Workspace HUD leave once
/// their beats have passed, and asks to be woken for whichever is due next.
fn settle_play(ui: &mut Ui, tx: &mut Tx) -> bool {
    let Some(tour) = &mut ui.tour else {
        return false;
    };
    let settled = tour.play.settle(tx.clock());
    if settled {
        // A beat ending isn't input to this window, so ask for its motion.
        tx.animated();
    }
    if let Some(due) = tour.play.due() {
        tx.wake_at(due);
    }
    settled
}

pub fn input(ui: &mut Ui, input: Input) {
    let Some(tour) = &mut ui.tour else {
        return;
    };
    let step_before = tour.flow.step();
    let effect = tour.flow.on(input);
    apply(ui, effect);
    remember_step(ui, step_before);
    sync(ui);
}

/// The worker's answer to the Arrange step: the open windows, title-free. Each app gets its
/// Launch Services category and its icon here, on the main thread.
pub fn inventory(ui: &mut Ui, mut inventory: Inventory) -> bool {
    if ui.tour.is_none() {
        return false;
    }
    for app in &mut inventory.apps {
        app.category = apps::category(&app.bundle_id);
        ui.apps.get(&app.bundle_id);
    }
    if let Some(tour) = &mut ui.tour {
        tour.board.set_inventory(inventory);
    }
    true
}

/// The worker reported that Undo couldn't resize `kept` windows back to their pre-arrangement
/// frames; surface a concise notice on the Arrange step.
pub fn undo_kept(ui: &mut Ui, kept: usize) -> bool {
    let Some(tour) = &mut ui.tour else {
        return false;
    };
    tour.undo_notice = spaceman::app::undo_partial_restore_message(kept);
    tour.undo_notice.is_some()
}

/// A move's shortcut was pressed on the Try it step at `now` on the window's clock: its keys
/// go down and the miniature desktop makes the move. `None` anywhere else.
pub fn press(ui: &mut Ui, mv: Move, now: f64) -> Option<demo::Pressed> {
    let chords = demo::chords(ui);
    match &mut ui.tour {
        Some(tour) if tour.flow.step() == Step::TryIt => {
            let pressed = tour.play.press(mv, now);
            tour.play.sync_chords(&chords);
            Some(pressed)
        }
        _ => None,
    }
}

/// As [`press`], from the keyboard: the keys and the desktop move on their springs, the
/// window wakes to let the keys back up, and the real setup window plays a learned lesson's
/// sound. Returns whether the view changed.
pub fn pressed(ui: &mut Ui, mv: Move, tx: &mut Tx) -> bool {
    let Some(pressed) = press(ui, mv, tx.clock()) else {
        return false;
    };
    // A press from the key tap isn't input to this window, so ask for its motion.
    tx.animated();
    if let Some(due) = ui.tour.as_ref().and_then(|tour| tour.play.due()) {
        tx.wake_at(due);
    }
    // A scene, a headless render and a test show fixed data and stay silent.
    if pressed.learned && !ui.fixture {
        let complete = ui
            .tour
            .as_ref()
            .is_some_and(|tour| tour.play.demo.complete());
        sound::play(if complete {
            sound::Cue::Chime
        } else {
            sound::Cue::Tick
        });
    }
    true
}

/// The Try it step's Modifier picker: saves the base modifier every built-in shortcut holds,
/// and listens for the new chords at once, so they can be tried on the spot.
pub fn set_modifier(ui: &mut Ui, modifier: Modifiers) {
    crate::panes::shortcuts::set_modifier(ui, modifier);
    let chords = demo::chords(ui);
    if let Some(tour) = &mut ui.tour
        && tour.flow.step() == Step::TryIt
    {
        tour.play.sync_chords(&chords);
        if !ui.fixture {
            listen_on_try_it(ui, Step::TryIt);
        }
    }
}

/// Runs `attempt` on `conflicts[index]` and replaces `conflicts` with `refresh()` instead of
/// optimistically deleting the row. Returns `Some(still_present)` when `index` existed.
fn resolve_with(
    conflicts: &mut Vec<Conflict>,
    index: usize,
    attempt: impl FnOnce(&Conflict) -> bool,
    refresh: impl FnOnce() -> Vec<Conflict>,
) -> Option<bool> {
    let target = conflicts.get(index)?.clone();
    let _ = attempt(&target);
    *conflicts = refresh();
    Some(conflicts.contains(&target))
}

/// The button on a conflict's row: turn the macOS feature off, or quit the other window
/// manager. Live tours re-read `conflicts::current()` rather than removing the row
/// optimistically, and re-check after a short beat if the conflict hasn't cleared yet.
pub fn resolve(ui: &mut Ui, index: usize) {
    let live = !ui.fixture;
    let Some(tour) = &mut ui.tour else {
        return;
    };
    if !live {
        if index < tour.conflicts.len() {
            tour.conflicts.remove(index);
        }
        return;
    }
    if resolve_with(
        &mut tour.conflicts,
        index,
        conflicts::resolve,
        conflicts::current,
    ) == Some(true)
    {
        tour.recheck_conflicts_at = Some(Instant::now());
    }
}

/// Brings the tour's side effects in line with the step on screen: Setup and Arrange read
/// what is in the way, Arrange asks the worker for the open windows, and Try it listens for
/// its shortcuts with the window kept above the tiles and the real hotkeys held off.
pub(crate) fn sync_now(ui: &mut Ui) {
    sync(ui);
}

fn sync(ui: &mut Ui) {
    let live = !ui.fixture;
    let chords = demo::chords(ui);
    let Some(tour) = &mut ui.tour else {
        return;
    };
    let step = tour.flow.step();
    if tour.synced == Some(step) {
        return;
    }
    tour.synced = Some(step);
    tour.board.drag = None;
    if step != Step::Arrange {
        tour.undo_notice = None;
    }
    if step == Step::TryIt {
        tour.play.sync_chords(&chords);
    }
    if !live {
        return;
    }
    if matches!(step, Step::Setup | Step::Arrange) {
        tour.conflicts = conflicts::current();
        tour.recheck_conflicts_at = None;
    }
    listen_on_try_it(ui, step);
    if step == Step::Arrange {
        ui.plan_setup();
    }
}

/// Listens for the step's shortcuts only while a live window shows Try it. There the window
/// also floats above the tiles Arrange & start just placed, and the global hotkeys are held
/// off whenever it has the keyboard, so a shortcut moves the miniature desktop and no real
/// window.
#[cfg(target_os = "macos")]
fn listen_on_try_it(ui: &mut Ui, step: Step) {
    let trying = step == Step::TryIt;
    let presses = trying.then(|| demo::presses(&demo::chords(ui), spaceman::macos::key_press));
    let window = ui.window.clone();
    let Some(tour) = &mut ui.tour else {
        return;
    };
    crate::host::float_setup_window(trying);
    crate::host::set_shortcut_practice(trying);
    tour.keys = match (presses, window) {
        (Some(presses), Some(window)) => keys::listen(window, presses),
        _ => None,
    };
}

#[cfg(not(target_os = "macos"))]
fn listen_on_try_it(_: &mut Ui, _: Step) {}

/// Ends the tour from the window closing or Escape.
pub fn dismiss(ui: &mut Ui) {
    input(ui, Input::Dismiss);
}

fn persist_step(_tour: &Tour, fixture: bool, step: Step) {
    #[cfg(test)]
    if let Some(dir) = &_tour.state_dir {
        drop(flow::record_step_at(dir, step));
        return;
    }
    if !fixture {
        flow::record_step(step);
    }
}

fn persist_completion(_tour: &Tour, fixture: bool) {
    #[cfg(test)]
    if let Some(dir) = &_tour.state_dir {
        drop(flow::record_completion_at(dir));
        return;
    }
    if !fixture {
        flow::record_completion();
    }
}

fn persist_paused_after_skip(_tour: &Tour, fixture: bool) {
    #[cfg(test)]
    if let Some(dir) = &_tour.state_dir {
        drop(spaceman::config::record_paused_after_skip_at(dir));
        return;
    }
    if !fixture {
        spaceman::config::record_paused_after_skip();
    }
}

fn clear_paused_after_skip(_tour: &Tour, fixture: bool) {
    #[cfg(test)]
    if let Some(dir) = &_tour.state_dir {
        spaceman::config::clear_paused_after_skip_at(dir);
        return;
    }
    if !fixture {
        spaceman::config::clear_paused_after_skip();
    }
}

fn remember_step(ui: &Ui, before: Step) {
    if let Some(tour) = &ui.tour
        && !tour.flow.manual()
        && tour.flow.step() != before
    {
        persist_step(tour, ui.fixture, tour.flow.step());
    }
}

fn set_launch_at_login(ui: &mut Ui, enabled: bool) {
    if let Some(agent) = &mut ui.agent {
        agent.launch_at_login = if enabled {
            match agent.launch_at_login {
                UiLaunchAtLogin::NeedsApproval => UiLaunchAtLogin::NeedsApproval,
                _ => UiLaunchAtLogin::On,
            }
        } else {
            UiLaunchAtLogin::Off
        };
    }
    if ui.fixture {
        let status = ui_setup_state(ui);
        if let Some(tour) = &mut ui.tour {
            tour.flow.on(Input::Status(status));
        }
    } else {
        ui.set_launch_at_login(enabled);
    }
}

fn apply(ui: &mut Ui, effect: Effect) {
    match effect {
        Effect::None => {}
        Effect::OpenAccessibility => ui.open_accessibility(),
        Effect::SetLaunchAtLogin(enabled) => set_launch_at_login(ui, enabled),
        Effect::AdvanceSoon => {
            if let Some(tour) = &mut ui.tour {
                tour.advance_at = Some(Instant::now());
            }
        }
        Effect::Arrange { launch_at_login } => arrange_and_start(ui, launch_at_login),
        Effect::Undo {
            revert_launch_at_login,
        } => {
            if revert_launch_at_login {
                set_launch_at_login(ui, false);
            }
            let manual = ui.tour.as_ref().is_none_or(|tour| tour.flow.manual());
            let fixture = ui.fixture;
            let undo_seq = if fixture { 0 } else { ui.undo_arrangement() };
            if let Some(tour) = &mut ui.tour {
                tour.started = false;
                tour.pending_undo_ack = (!fixture).then_some(undo_seq);
                tour.undo_notice = None;
                tour.play = try_it::Play::default();
                if !manual {
                    persist_paused_after_skip(tour, fixture);
                }
            }
            if !manual {
                ui.skip_setup();
            }
            if let Some(agent) = &mut ui.agent {
                agent.automatic = false;
            }
            set_fixture_tiling(ui, false);
        }
        Effect::Finish {
            apply_launch_at_login,
            start_tiling,
        } => finish(ui, apply_launch_at_login, start_tiling),
    }
}

/// Arrange & start: the open windows move to the plan's workspaces and tiling starts. The
/// only things saved are a `float` rule for each app the plan floats that Spaceman would tile,
/// and a `tile` rule for each built-in floating utility the plan tiles; no window is routed by
/// rule, so a browser's or a terminal's next window opens where you are.
fn arrange_and_start(ui: &mut Ui, launch_at_login: bool) {
    set_launch_at_login(ui, launch_at_login);
    let chords = demo::chords(ui);
    let fixture = ui.fixture;
    let Some(tour) = &mut ui.tour else {
        return;
    };
    tour.started = true;
    tour.pending_undo_ack = None;
    tour.undo_notice = None;
    tour.play = try_it::Play::default();
    tour.play.sync_chords(&chords);
    persist_completion(tour, fixture);
    clear_paused_after_skip(tour, fixture);
    let arrangement = tour.board.plan.arrangement();
    let (floats, tiles) = tour
        .board
        .inventory()
        .map(|inventory| {
            let plan = &tour.board.plan;
            (plan.float_rules(inventory), plan.tile_rules(inventory))
        })
        .unwrap_or_default();
    let unsaved: Vec<(String, Place)> = floats
        .into_iter()
        .map(|bundle_id| (bundle_id, Place::Float))
        .chain(tiles.into_iter().map(|bundle_id| (bundle_id, Place::Tile)))
        .filter(|(bundle_id, place)| !placed_by_rule(ui, bundle_id, *place))
        .collect();
    if !unsaved.is_empty() {
        ui.edit(|doc| {
            for (bundle_id, place) in &unsaved {
                doc.set_app_place(bundle_id, Some(*place));
            }
        });
    }
    ui.arrange(arrangement);
    set_fixture_tiling(ui, true);
}

fn placed_by_rule(ui: &Ui, bundle_id: &str, place: Place) -> bool {
    ui.doc.rules().iter().any(|rule| {
        rule.app_wide()
            && rule
                .bundle_id
                .as_deref()
                .is_some_and(|id| spaceman::config::same_bundle_id(id, bundle_id))
            && rule.place == place
    })
}

/// A scene has no agent to answer, so it plays the agent's part.
fn set_fixture_tiling(ui: &mut Ui, tiling: bool) {
    if !ui.fixture {
        return;
    }
    if let Some(agent) = &mut ui.agent {
        agent.automatic = tiling;
    }
    let status = ui_setup_state(ui);
    if let Some(tour) = &mut ui.tour {
        tour.flow.on(Input::Status(status));
    }
}

/// Ends the tour. A first-run tour holds automatic tiling, and how it ends decides what
/// happens to that hold: started with Arrange & start, or ended with Skip on Arrange
/// (`start_tiling = true`, #898), tiling starts (without moving windows across workspaces when
/// skipped) and any `paused-after-skip` marker is cleared; closing the tour window early before
/// choosing writes `paused-after-skip` so Spaceman stays paused until resumed.
fn finish(ui: &mut Ui, apply_launch_at_login: Option<bool>, start_tiling: bool) {
    if let Some(enabled) = apply_launch_at_login {
        set_launch_at_login(ui, enabled);
    }
    let Some(tour) = ui.tour.take() else {
        return;
    };
    #[cfg(target_os = "macos")]
    if !ui.fixture {
        crate::host::float_setup_window(false);
        crate::host::set_shortcut_practice(false);
    }
    persist_completion(&tour, ui.fixture);
    if tour.flow.manual() {
        return;
    }
    let tiling_live = tour.pending_undo_ack.is_none() && ui_setup_state(ui).tiling;
    if start_tiling || tour.started || tour.flow.view().tiling || tiling_live {
        clear_paused_after_skip(&tour, ui.fixture);
        ui.finish_setup();
        if start_tiling {
            set_fixture_tiling(ui, true);
        }
    } else {
        persist_paused_after_skip(&tour, ui.fixture);
        ui.skip_setup();
    }
}

fn ui_setup_state(ui: &Ui) -> SetupState {
    let agent = ui.agent.as_ref();
    SetupState {
        accessibility: agent.is_some_and(|agent| agent.accessibility),
        launch_at_login: agent.is_some_and(|agent| {
            matches!(
                agent.launch_at_login,
                UiLaunchAtLogin::On | UiLaunchAtLogin::NeedsApproval
            )
        }),
        tiling: agent.is_some_and(|agent| agent.automatic),
    }
}

fn tour_scene(ui: &mut Ui, step: Step, accessibility: bool, asked: bool) {
    reset_fixture(ui, Pane::Rules);
    ui.tour = Some(Tour::fixture(step, accessibility, asked, ui));
}

fn board_scene(ui: &mut Ui, board: Board) {
    tour_scene(ui, Step::Arrange, true, false);
    for bundle_id in board.bundle_ids() {
        ui.apps.get(&bundle_id);
    }
    if let Some(tour) = &mut ui.tour {
        tour.board = board;
    }
}

/// Try it after `moves`, at rest: no key down, no tick showing and the HUD away.
fn play_scene(ui: &mut Ui, moves: &[Move]) {
    tour_scene(ui, Step::TryIt, true, false);
    for mv in moves {
        press(ui, *mv, 0.0);
    }
    if let Some(tour) = &mut ui.tour {
        tour.play.rest();
    }
}

/// The presses that learn every lesson, in order.
const ALL_LESSONS: [Move; 7] = [
    Move::There,
    Move::Back,
    Move::Float,
    Move::Float,
    Move::Fullscreen,
    Move::Back,
    Move::Fullscreen,
];

pub(crate) const SCENES: &[Scene] = &[
    ("onboarding-welcome", |ui| {
        tour_scene(ui, Step::Welcome, false, false)
    }),
    ("onboarding-permission", |ui| {
        tour_scene(ui, Step::Setup, false, false)
    }),
    ("onboarding-permission-waiting", |ui| {
        tour_scene(ui, Step::Setup, false, true)
    }),
    ("onboarding-permission-ready", |ui| {
        tour_scene(ui, Step::Setup, true, false)
    }),
    // Stage Manager and macOS edge tiling are on, and another window manager is running.
    ("onboarding-permission-conflict", |ui| {
        tour_scene(ui, Step::Setup, false, false);
        if let Some(tour) = &mut ui.tour {
            tour.conflicts = vec![
                Conflict::StageManager,
                Conflict::EdgeTiling,
                Conflict::WindowManager("AeroSpace".into()),
            ];
        }
    }),
    ("onboarding-arrange", |ui| {
        board_scene(ui, Board::fixture_laptop())
    }),
    ("onboarding-arrange-dual", |ui| {
        board_scene(ui, Board::fixture_dual())
    }),
    // Terminal held over workspace 3.
    ("onboarding-arrange-drag", |ui| {
        let mut board = Board::fixture_laptop();
        board.fixture_drag();
        board_scene(ui, board);
    }),
    // One window open: nothing to arrange.
    ("onboarding-arrange-empty", |ui| {
        board_scene(ui, Board::fixture_single())
    }),
    ("onboarding-try-it", |ui| play_scene(ui, &[])),
    ("onboarding-try-it-ws2", |ui| play_scene(ui, &[Move::There])),
    ("onboarding-try-it-floated", |ui| {
        play_scene(ui, &[Move::There, Move::Back, Move::Float]);
    }),
    ("onboarding-try-it-fullscreen", |ui| {
        play_scene(ui, &ALL_LESSONS[..5]);
    }),
    // Option-1 again in Fullscreen Layout: Terminal has come forward from behind Safari.
    ("onboarding-try-it-cycled", |ui| {
        play_scene(ui, &ALL_LESSONS[..6]);
    }),
    // Every lesson learned, back on the tiles and free to play.
    ("onboarding-try-it-complete", |ui| {
        play_scene(ui, &ALL_LESSONS);
        if let Some(agent) = &mut ui.agent {
            agent.launch_at_login = UiLaunchAtLogin::On;
        }
    }),
    // Control-Option as the base modifier: every prompt's keys follow it.
    ("onboarding-try-it-modifier", |ui| {
        play_scene(ui, &[Move::There, Move::Back]);
        ui.edit(|doc| doc.set_shortcut_modifier(crate::panes::shortcuts::PRESETS[1].1));
    }),
];
