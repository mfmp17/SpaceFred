use std::sync::atomic::{AtomicUsize, Ordering};

use spaceman::WorkspaceId;

use super::arrange::{Board, Geometry, Target, Tile};
use super::conflicts::{Conflict, switch_on};
use super::flow::{
    Effect, Flow, Input, SetupState, Step, completion_recorded_at, launch_step_at,
    record_completion_at, record_step_at, saved_step_at,
};
use crate::{apps::window_manager_name, controls::PermissionControl, rules::Place};

const SAFARI: &str = "com.apple.Safari";
const TERMINAL: &str = "com.apple.Terminal";
const STICKIES: &str = "com.apple.Stickies";
const CALCULATOR: &str = "com.apple.calculator";

fn temp_dir(name: &str) -> std::path::PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "spaceman-onboarding-test-{name}-{}-{id}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn state(accessibility: bool, tiling: bool) -> SetupState {
    SetupState {
        accessibility,
        launch_at_login: false,
        tiling,
    }
}

/// A first-run flow walked to the step, with Accessibility granted on the way.
fn flow_at(step: Step) -> Flow {
    let mut flow = Flow::new(Step::Welcome, state(true, false), false);
    while flow.step() != step {
        flow.on(Input::Continue);
    }
    flow
}

#[test]
fn fresh_untrusted_launch_opens_welcome_and_blocks_continue_until_granted() {
    let dir = temp_dir("fresh");
    assert_eq!(launch_step_at(&dir, false), Some(Step::Welcome));

    let mut flow = Flow::new(Step::Welcome, state(false, false), false);
    assert_eq!(flow.view().step, Step::Welcome);
    assert_eq!(flow.view().count, 4);
    assert!(!flow.view().can_go_back);

    assert_eq!(flow.on(Input::Continue), Effect::None);
    assert_eq!(flow.view().step, Step::Setup);
    assert_eq!(flow.view().direction, 1);
    assert_eq!(flow.view().index, 1);
    assert_eq!(flow.view().accessibility, PermissionControl::Allow);
    assert!(!flow.view().ready);

    // Continue stays blocked while Accessibility is missing.
    assert_eq!(flow.on(Input::Continue), Effect::None);
    assert_eq!(flow.view().step, Step::Setup);

    // Asking opens the Accessibility guide and enters Waiting.
    assert_eq!(
        flow.on(Input::GrantAccessibility),
        Effect::OpenAccessibility
    );
    assert_eq!(flow.view().accessibility, PermissionControl::Waiting);

    // Granting triggers AdvanceSoon so the green check settles before advancing.
    assert_eq!(
        flow.on(Input::Status(state(true, false))),
        Effect::AdvanceSoon
    );
    assert_eq!(
        flow.view().accessibility,
        PermissionControl::Allowed { animated: true }
    );
    assert!(flow.view().ready);

    // Then the plan for the open windows, whose primary button is what starts tiling.
    assert_eq!(flow.on(Input::Continue), Effect::None);
    assert_eq!(flow.view().step, Step::Arrange);
    assert_eq!(flow.view().index, 2);
    assert!(flow.view().launch_at_login);
    assert_eq!(
        flow.on(Input::Continue),
        Effect::Arrange {
            launch_at_login: true
        }
    );
    assert_eq!(flow.view().step, Step::TryIt);
    assert_eq!(flow.view().index, 3);
    assert!(flow.view().launch_at_login);

    assert_eq!(
        flow.on(Input::Continue),
        Effect::Finish {
            apply_launch_at_login: None,
            start_tiling: false,
        }
    );
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn existing_trusted_install_records_completion_without_opening_window() {
    let dir = temp_dir("trusted-upgrade");
    assert_eq!(launch_step_at(&dir, true), None);
    assert!(completion_recorded_at(&dir));
    // Subsequent launches even without Accessibility do not restart Welcome.
    assert_eq!(launch_step_at(&dir, false), None);
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn saved_setup_step_resumes_at_the_arrangement_after_accessibility_grant_relaunch() {
    let dir = temp_dir("resume");
    record_step_at(&dir, Step::Setup).unwrap();
    assert_eq!(saved_step_at(&dir), Some(Step::Setup));
    assert_eq!(launch_step_at(&dir, true), Some(Step::Setup));

    let flow = Flow::new(Step::Setup, state(true, false), false);
    assert_eq!(flow.step(), Step::Arrange);

    record_completion_at(&dir).unwrap();
    assert!(completion_recorded_at(&dir));
    assert_eq!(saved_step_at(&dir), None);
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn an_in_progress_tour_saved_on_a_removed_step_resumes_at_the_arrangement() {
    // "rules" went in 0.3.2 and "done" in 0.3.5. Both were past the Accessibility grant with
    // tiling still held, which is where Arrange is.
    for saved in ["rules", "done"] {
        let dir = temp_dir("step-migration");
        std::fs::write(dir.join("onboarding-step"), saved).unwrap();
        assert_eq!(saved_step_at(&dir), Some(Step::Arrange), "{saved}");
        assert_eq!(launch_step_at(&dir, true), Some(Step::Arrange), "{saved}");
        drop(std::fs::remove_dir_all(dir));
    }
    // Every step the tour writes reads back as a step.
    for step in Step::TOUR {
        let dir = temp_dir("step-roundtrip");
        record_step_at(&dir, step).unwrap();
        assert_eq!(
            saved_step_at(&dir).is_some(),
            step != Step::Welcome,
            "{step:?}"
        );
        drop(std::fs::remove_dir_all(dir));
    }
}

#[test]
fn first_run_tour_can_be_dismissed_and_only_a_manual_one_is_complete() {
    let mut first_run = Flow::new(Step::Welcome, state(false, false), false);
    assert!(!first_run.view().manual);
    assert_eq!(
        first_run.on(Input::Dismiss),
        Effect::Finish {
            apply_launch_at_login: None,
            start_tiling: false,
        }
    );

    let manual = Flow::new(Step::Welcome, state(true, true), true);
    assert!(manual.view().manual);
}

#[test]
fn manual_tour_walks_all_steps_and_allows_dismiss() {
    let mut flow = Flow::new(Step::Welcome, state(true, true), true);
    assert!(
        !flow.view().launch_at_login,
        "manual tour keeps current off state"
    );
    assert_eq!(flow.on(Input::Continue), Effect::None);
    assert_eq!(flow.step(), Step::Setup);
    assert!(flow.view().ready);
    assert_eq!(flow.on(Input::Continue), Effect::None);
    assert_eq!(flow.step(), Step::Arrange);
    assert_eq!(flow.on(Input::Back), Effect::None);
    assert_eq!(flow.step(), Step::Setup);
    assert_eq!(flow.view().direction, -1);
    assert_eq!(
        flow.on(Input::Dismiss),
        Effect::Finish {
            apply_launch_at_login: None,
            start_tiling: false,
        }
    );
}

#[test]
fn launch_at_login_defaults_on_across_arrange_and_try_it_and_can_be_unchecked_on_either() {
    use spaceman::app::UiLaunchAtLogin;

    // Permission steps ask for Accessibility alone.
    for step in [Step::Welcome, Step::Setup] {
        assert_eq!(
            flow_at(step).on(Input::ToggleLaunchAtLogin),
            Effect::None,
            "{step:?}"
        );
    }

    let login = |ui: &crate::Ui| ui.tour.as_ref().unwrap().flow.view().launch_at_login;
    let agent_login = |ui: &crate::Ui| ui.agent.as_ref().unwrap().launch_at_login.clone();

    // Arrange defaults Launch at login ON without mutating SMAppService until Skip or Arrange & start.
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    assert!(login(&ui));
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::Off);

    // Dismissing with Close / Escape before confirming leaves Launch at login untouched.
    super::input(&mut ui, Input::Dismiss);
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::Off);

    // Leaving Launch at login checked on Arrange and clicking Skip enables it so Spaceman survives reboot.
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    super::input(&mut ui, Input::Skip);
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::On);

    // Unchecking Launch at login on Arrange and clicking Skip keeps it off.
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    super::input(&mut ui, Input::ToggleLaunchAtLogin);
    assert!(!login(&ui));
    super::input(&mut ui, Input::Skip);
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::Off);

    // Confirming Arrange & start enables Launch at login on Try it; Undo & restore reverts it;
    // unchecking on Try it turns it off in one click.
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    super::input(&mut ui, Input::Continue);
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::TryIt);
    assert!(login(&ui));
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::On);

    super::input(&mut ui, Input::Undo);
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Arrange);
    assert!(login(&ui), "staged default stays checked back on Arrange");
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::Off);

    super::input(&mut ui, Input::Continue);
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::On);
    super::input(&mut ui, Input::ToggleLaunchAtLogin);
    assert!(!login(&ui));
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::Off);
    super::input(&mut ui, Input::ToggleLaunchAtLogin);
    assert!(login(&ui));
    assert_eq!(agent_login(&ui), UiLaunchAtLogin::On);
}

#[test]
fn try_it_never_advances_by_itself() {
    let mut flow = flow_at(Step::TryIt);
    // The grant that moves the permission step on does nothing here, however it arrives.
    for next in [state(false, true), state(true, true), state(true, false)] {
        assert_eq!(flow.on(Input::Status(next)), Effect::None);
        assert_eq!(flow.step(), Step::TryIt);
    }
    // Try it goes back only through Undo & restore.
    assert!(!flow.view().can_go_back);
    assert_eq!(flow.on(Input::Back), Effect::None);
    assert_eq!(flow.step(), Step::TryIt);

    // Making every move leaves the tour on Try it: Done is the only way on.
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::TryIt, true, false);
    for mv in super::ALL_LESSONS {
        let pressed = super::press(&mut ui, mv, 0.0);
        assert!(pressed.is_some_and(|pressed| pressed.learned), "{mv:?}");
    }
    let tour = ui.tour.as_ref().unwrap();
    assert!(tour.play.demo.complete());
    assert_eq!(tour.flow.step(), Step::TryIt);
    // Nor do the beats that let the keys up, the tick go and the HUD leave.
    assert!(ui.tour.as_mut().unwrap().play.settle(10.0));
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::TryIt);
    super::input(&mut ui, Input::Continue);
    assert!(ui.tour.is_none());
}

#[test]
fn skip_leaves_the_windows_alone_and_undo_goes_back_to_the_plan() {
    // Before tiling has started on first run, Skip ends the tour and starts tiling in place (#898).
    let mut first_run = flow_at(Step::Arrange);
    assert_eq!(
        first_run.on(Input::Skip),
        Effect::Finish {
            apply_launch_at_login: Some(true),
            start_tiling: true,
        }
    );
    // If Accessibility was lost while on Arrange, Skip steps back to Setup like Continue.
    let mut revoked = Flow::new(Step::Arrange, state(false, false), false);
    assert_eq!(revoked.on(Input::Skip), Effect::None);
    assert_eq!(revoked.step(), Step::Setup);
    // Re-run from Settings while manually paused leaves tiling paused.
    let mut manual_paused = Flow::new(Step::Arrange, state(true, false), true);
    assert_eq!(
        manual_paused.on(Input::Skip),
        Effect::Finish {
            apply_launch_at_login: Some(false),
            start_tiling: false,
        }
    );
    // Re-run from Settings with tiling on, there are still shortcuts to try.
    let mut manual = Flow::new(Step::Welcome, state(true, true), true);
    manual.on(Input::Continue);
    manual.on(Input::Continue);
    assert_eq!(manual.on(Input::Skip), Effect::None);
    assert_eq!(manual.step(), Step::TryIt);
    // Skip and Undo mean nothing on the other steps.
    assert_eq!(flow_at(Step::Setup).on(Input::Skip), Effect::None);
    assert_eq!(flow_at(Step::Arrange).on(Input::Undo), Effect::None);

    let mut flow = flow_at(Step::TryIt);
    assert_eq!(
        flow.on(Input::Undo),
        Effect::Undo {
            revert_launch_at_login: true
        }
    );
    assert_eq!(flow.step(), Step::Arrange);
    assert_eq!(flow.view().direction, -1);
}

#[test]
fn recognizes_conflicting_window_managers_by_bundle_or_daemon_name() {
    assert_eq!(
        window_manager_name(Some("bobko.aerospace"), None),
        Some("AeroSpace")
    );
    assert_eq!(
        window_manager_name(Some("com.knollsoft.Rectangle"), None),
        Some("Rectangle")
    );
    assert_eq!(window_manager_name(None, Some("yabai")), Some("yabai"));
    assert_eq!(
        window_manager_name(Some("com.apple.Safari"), Some("Safari")),
        None
    );
}

#[test]
fn a_conflict_shows_only_when_its_switch_is_on() {
    // Stage Manager is off until someone turns it on; macOS 15's edge tiling is on until
    // someone turns it off.
    assert!(!switch_on(None, false));
    assert!(switch_on(Some(true), false));
    assert!(switch_on(None, true));
    assert!(!switch_on(Some(false), true));

    assert_eq!(Conflict::StageManager.label(), "Stage Manager is on");
    assert_eq!(Conflict::EdgeTiling.label(), "macOS edge tiling is on");
    assert_eq!(Conflict::EdgeTiling.action(), "Turn off");
    let other = Conflict::WindowManager("AeroSpace".into());
    assert_eq!(other.label(), "AeroSpace is running");
    assert_eq!(other.action(), "Quit");

    // A row goes when its button worked; a scene has nothing to switch, so it always does.
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Setup, false, false);
    assert!(ui.tour.as_ref().unwrap().conflicts.is_empty());
    ui.tour.as_mut().unwrap().conflicts = vec![Conflict::StageManager, Conflict::EdgeTiling];
    super::resolve(&mut ui, 0);
    assert_eq!(
        ui.tour.as_ref().unwrap().conflicts,
        vec![Conflict::EdgeTiling]
    );
    super::resolve(&mut ui, 5);
    assert_eq!(ui.tour.as_ref().unwrap().conflicts.len(), 1);
}

fn tiles_on(board: &Board, workspace: WorkspaceId) -> Vec<&str> {
    board
        .plan
        .workspaces
        .iter()
        .find(|planned| planned.workspace == workspace)
        .map(|planned| planned.tiles.iter().map(String::as_str).collect())
        .unwrap_or_default()
}

/// Drags tile `index` of `from` to a board point, as the pointer would.
fn drag_to(board: &mut Board, from: WorkspaceId, index: usize, to: (f32, f32)) {
    let geometry = Geometry::new(&board.plan);
    let (card, planned) = geometry
        .cards
        .iter()
        .zip(&board.plan.workspaces)
        .find(|(card, _)| card.workspace == from)
        .unwrap();
    let frame = geometry.tiles(card, planned.tiles.len())[index];
    let tile = Tile {
        workspace: from,
        index,
        bundle_id: planned.tiles[index].clone(),
        frame,
    };
    let start = (frame[2] / 2.0, frame[3] / 2.0);
    let delta = (to.0 - frame[0] - start.0, to.1 - frame[1] - start.1);
    board.drag_step(
        rune::Phase::Down,
        start,
        (0.0, 0.0),
        false,
        &tile,
        &geometry,
    );
    board.drag_step(rune::Phase::Move, start, delta, false, &tile, &geometry);
    board.drag_step(rune::Phase::Up, start, delta, false, &tile, &geometry);
}

fn card_centre(board: &Board, workspace: WorkspaceId) -> (f32, f32) {
    let geometry = Geometry::new(&board.plan);
    let card = geometry
        .cards
        .iter()
        .find(|card| card.workspace == workspace)
        .unwrap();
    (card.x + card.w / 2.0, card.y + 40.0)
}

#[test]
fn the_board_moves_a_tile_by_click_or_drag_and_floats_by_drop() {
    let mut board = Board::fixture_laptop();
    // Four browser windows are two and two, never four on one workspace.
    assert_eq!(tiles_on(&board, WorkspaceId::ONE), [SAFARI, SAFARI]);
    assert_eq!(tiles_on(&board, WorkspaceId::TWO), [TERMINAL]);
    assert_eq!(board.plan.floating, [CALCULATOR, STICKIES]);
    assert!(!board.nothing_to_arrange());

    // A click sends a tile to the next workspace.
    assert!(board.click(WorkspaceId::ONE, 1));
    assert_eq!(tiles_on(&board, WorkspaceId::ONE), [SAFARI]);
    assert_eq!(tiles_on(&board, WorkspaceId::TWO), [TERMINAL, SAFARI]);

    // A drag drops it on the card under the pointer.
    let three = card_centre(&board, WorkspaceId::THREE);
    let before = tiles_on(&board, WorkspaceId::THREE).len();
    drag_to(&mut board, WorkspaceId::TWO, 0, three);
    assert_eq!(tiles_on(&board, WorkspaceId::TWO), [SAFARI]);
    assert_eq!(tiles_on(&board, WorkspaceId::THREE).len(), before + 1);
    assert_eq!(tiles_on(&board, WorkspaceId::THREE).last(), Some(&TERMINAL));
    assert!(board.drag.is_none());

    // Dropped between cards, nothing moves.
    let geometry = Geometry::new(&board.plan);
    assert_eq!(geometry.target_at(-20.0, 30.0), None);
    drag_to(&mut board, WorkspaceId::TWO, 0, (-20.0, 30.0));
    assert_eq!(tiles_on(&board, WorkspaceId::TWO), [SAFARI]);

    // Dropped on the Floating line, the app floats; pressing its name tiles it again.
    let strip = (320.0, geometry.strip_y + 10.0);
    assert_eq!(geometry.target_at(strip.0, strip.1), Some(Target::Float));
    drag_to(&mut board, WorkspaceId::THREE, before, strip);
    assert!(board.plan.floating.iter().any(|app| app == TERMINAL));
    assert!(!tiles_on(&board, WorkspaceId::THREE).contains(&TERMINAL));
    board.set_floating(TERMINAL, false);
    assert!(!board.plan.floating.iter().any(|app| app == TERMINAL));
    assert_eq!(tiles_on(&board, WorkspaceId::TWO).last(), Some(&TERMINAL));

    // A cancelled drag puts nothing anywhere.
    let geometry = Geometry::new(&board.plan);
    let card = &geometry.cards[0];
    let tile = Tile {
        workspace: card.workspace,
        index: 0,
        bundle_id: SAFARI.into(),
        frame: geometry.tiles(card, 1)[0],
    };
    board.drag_step(
        rune::Phase::Down,
        (4.0, 4.0),
        (0.0, 0.0),
        false,
        &tile,
        &geometry,
    );
    board.drag_step(
        rune::Phase::Move,
        (4.0, 4.0),
        (300.0, 0.0),
        false,
        &tile,
        &geometry,
    );
    assert!(board.drag.is_some());
    board.drag_step(
        rune::Phase::Up,
        (4.0, 4.0),
        (300.0, 0.0),
        true,
        &tile,
        &geometry,
    );
    assert_eq!(tiles_on(&board, WorkspaceId::ONE), [SAFARI]);
}

#[test]
fn the_board_lays_out_one_display_two_displays_and_one_window() {
    // One display: its cards share a line and fit the step.
    let laptop = Board::fixture_laptop();
    let geometry = Geometry::new(&laptop.plan);
    assert_eq!(geometry.cards.len(), 5);
    assert!(geometry.cards.iter().all(|card| card.caption.is_none()));
    assert!(
        geometry
            .cards
            .iter()
            .all(|card| card.y == geometry.cards[0].y)
    );
    let last = geometry.cards.last().unwrap();
    assert!(geometry.cards[0].x >= 0.0 && last.x + last.w <= super::arrange::WIDTH);
    // Tiles stay inside their card and never overlap.
    let frames = geometry.tiles(&geometry.cards[0], 3);
    for (index, [x, y, w, h]) in frames.iter().copied().enumerate() {
        let card = &geometry.cards[0];
        assert!(x >= card.x && x + w <= card.x + card.w, "tile {index}");
        assert!(y > card.y && w > 0.0 && h > 0.0, "tile {index}");
    }
    assert!(frames[0][0] + frames[0][2] <= frames[1][0]);
    assert!(frames[1][1] + frames[1][3] <= frames[2][1]);

    // Two displays: each names itself above its first card.
    let dual = Board::fixture_dual();
    let geometry = Geometry::new(&dual.plan);
    let captions: Vec<_> = geometry
        .cards
        .iter()
        .filter_map(|card| card.caption.map(|_| card.workspace))
        .collect();
    assert_eq!(captions, [WorkspaceId::ONE, WorkspaceId::SIX]);
    assert_eq!(tiles_on(&dual, WorkspaceId::ONE), [SAFARI, SAFARI]);
    assert_eq!(tiles_on(&dual, WorkspaceId::SIX).len(), 2);

    // One window: the starter line shows, and only once the windows were read.
    assert!(Board::fixture_single().nothing_to_arrange());
    assert!(!Board::default().nothing_to_arrange());
}

#[test]
fn arrange_and_start_saves_no_rules_for_utilities_that_float_by_default() {
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    let before = ui.doc.rules();
    assert!(!ui.agent.as_ref().unwrap().automatic);

    super::input(&mut ui, Input::Continue);

    let tour = ui.tour.as_ref().unwrap();
    assert_eq!(tour.flow.step(), Step::TryIt);
    assert!(ui.agent.as_ref().unwrap().automatic, "tiling started");
    let added: Vec<_> = ui
        .doc
        .rules()
        .into_iter()
        .filter(|rule| !before.iter().any(|old| old.bundle_id == rule.bundle_id))
        .collect();
    // Stickies and Calculator float by default, so nothing needed a rule, and no browser,
    // terminal, mail or notes app got a home.
    assert!(added.is_empty(), "{added:?}");

    // Arranging again writes nothing new.
    let rules = ui.doc.rules().len();
    super::input(&mut ui, Input::Undo);
    let tour = ui.tour.as_ref().unwrap();
    assert_eq!(tour.flow.step(), Step::Arrange);
    assert!(!ui.agent.as_ref().unwrap().automatic, "paused and restored");
    super::input(&mut ui, Input::Continue);
    assert_eq!(ui.doc.rules().len(), rules);

    // Undo once more, then Skip: the tour ends and starts tiling with windows left where they were (#898).
    super::input(&mut ui, Input::Undo);
    assert!(!ui.agent.as_ref().unwrap().automatic, "paused after undo");
    super::input(&mut ui, Input::Skip);
    assert!(ui.tour.is_none());
    assert!(
        ui.agent.as_ref().unwrap().automatic,
        "Skip starts tiling in place without rearranging"
    );
}

#[test]
fn the_worker_inventory_becomes_the_plan_only_while_a_tour_is_open() {
    use spaceman::onboarding_plan::{Inventory, Lane, OpenApp, OpenWindow};
    let inventory = || Inventory {
        apps: vec![OpenApp {
            bundle_id: TERMINAL.into(),
            category: None,
            windows: vec![
                OpenWindow {
                    resizable: true,
                    width: 900,
                    height: 700,
                };
                3
            ],
        }],
        main: Lane {
            width: 1512,
            workspaces: vec![WorkspaceId::ONE, WorkspaceId::TWO, WorkspaceId::THREE],
        },
        secondary: None,
    };
    let mut ui = crate::playground::blank_fixture();
    assert!(!super::inventory(&mut ui, inventory()));

    super::tour_scene(&mut ui, Step::Arrange, true, false);
    assert!(super::inventory(&mut ui, inventory()));
    let board = &ui.tour.as_ref().unwrap().board;
    // Code starts on workspace 2; three terminals are two there and one on an empty one.
    assert_eq!(tiles_on(board, WorkspaceId::TWO), [TERMINAL, TERMINAL]);
    assert_eq!(tiles_on(board, WorkspaceId::ONE), [TERMINAL]);
    assert!(ui.apps.cached(TERMINAL).is_some(), "its icon was looked up");
}

#[test]
fn every_tour_scene_draws() {
    let p = crate::controls::Paint::new(true, 2.0);
    for (name, apply) in super::SCENES {
        let mut ui = crate::playground::blank_fixture();
        apply(&mut ui);
        assert!(super::overlay(&ui, p, false).is_some(), "{name}");
        let light = crate::controls::Paint::new(false, 1.0);
        assert!(super::overlay(&ui, light, false).is_some(), "{name}");
        // Under Reduce Motion too.
        assert!(super::overlay(&ui, p, true).is_some(), "{name}");
    }
}

#[test]
fn tiling_a_built_in_float_on_the_board_saves_a_tile_rule() {
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    let before = ui.doc.rules();
    ui.tour
        .as_mut()
        .unwrap()
        .board
        .set_floating(STICKIES, false);

    super::input(&mut ui, Input::Continue);

    let added: Vec<_> = ui
        .doc
        .rules()
        .into_iter()
        .filter(|rule| !before.iter().any(|old| old.bundle_id == rule.bundle_id))
        .map(|rule| (rule.bundle_id, rule.place))
        .collect();
    assert_eq!(added, [(Some(STICKIES.to_owned()), Place::Tile)]);
}

#[test]
fn granting_accessibility_does_not_complete_tour_before_arrange() {
    use rune::{Env, Runtime};

    let dir = temp_dir("grant-before-arrange");
    assert_eq!(launch_step_at(&dir, false), Some(Step::Welcome));

    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Welcome, false, false);
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());

    // Step from Welcome to Setup: records "setup".
    super::input(&mut ui, Input::Continue);
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Setup);
    assert_eq!(saved_step_at(&dir), Some(Step::Setup));

    // Grant Accessibility and run poll(): must NOT record completion before Arrange.
    ui.agent.as_mut().unwrap().accessibility = true;
    let mut rt = Runtime::new(ui, crate::view::view, (920.0, 660.0), Env::new(true, 2.0));
    rt.update_if(|ui, tx| {
        super::poll(ui, tx);
        false
    });
    assert!(
        !completion_recorded_at(&dir),
        "granting Accessibility must not mark onboarding complete before Arrange"
    );
    // Quitting immediately after grant still resumes onto Arrange on relaunch.
    let resumed_from_setup = launch_step_at(&dir, true).expect("tour must still resume");
    assert_eq!(
        Flow::new(resumed_from_setup, state(true, false), false).step(),
        Step::Arrange
    );

    // Advance onto Arrange, then drop/quit the tour before clicking Arrange & start or Skip.
    rt.update_if(|ui, _| {
        super::input(ui, Input::Continue);
        assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Arrange);
        ui.tour = None;
        false
    });
    assert!(!completion_recorded_at(&dir));
    assert_eq!(
        launch_step_at(&dir, true),
        Some(Step::Arrange),
        "dropping the tour on Arrange must resume on Arrange next launch"
    );

    // Finishing the tour (Skip or Done) is what records completion.
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    super::input(&mut ui, Input::Skip);
    assert!(completion_recorded_at(&dir));
    assert_eq!(launch_step_at(&dir, true), None);

    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn light_mode_warning_ink_passes_wcag_aa_contrast() {
    fn luminance(color: rune::Color) -> f64 {
        let linear = |channel: f32| {
            let v = f64::from(channel);
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }
    fn contrast(a: rune::Color, b: rune::Color) -> f64 {
        let (l1, l2) = (luminance(a), luminance(b));
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    let light = crate::controls::Paint::new(false, 2.0);
    let fg = light.warning();
    let on_card = contrast(fg, light.k.c.bg_base);
    let on_page = contrast(fg, light.k.c.bg_deep);
    assert!(on_card >= 4.5, "warning on light card: {on_card:.2}:1");
    assert!(on_page >= 4.5, "warning on light page: {on_page:.2}:1");
}

#[test]
fn conflict_resolution_re_reads_actual_state_and_edge_tiling_checks_all_switches() {
    use super::conflicts::edge_tiling_on;

    // Edge tiling is active if any of the three macOS 15+ switches is unset (default on) or true.
    assert!(edge_tiling_on([None, None, None]));
    assert!(edge_tiling_on([Some(false), None, Some(false)]));
    assert!(edge_tiling_on([Some(false), Some(false), Some(true)]));
    assert!(!edge_tiling_on([Some(false), Some(false), Some(false)]));

    // A refused quit or ignored defaults write must NOT optimistically delete the row.
    let mut conflicts = vec![
        Conflict::StageManager,
        Conflict::WindowManager("AeroSpace".into()),
    ];
    let still_present = super::resolve_with(
        &mut conflicts,
        1,
        |_| true,
        || {
            vec![
                Conflict::StageManager,
                Conflict::WindowManager("AeroSpace".into()),
            ]
        },
    );
    assert_eq!(still_present, Some(true));
    assert_eq!(conflicts.len(), 2);

    // Once re-reading shows it cleared, the row disappears.
    let still_present = super::resolve_with(
        &mut conflicts,
        0,
        |_| true,
        || vec![Conflict::WindowManager("AeroSpace".into())],
    );
    assert_eq!(still_present, Some(false));
    assert_eq!(conflicts, vec![Conflict::WindowManager("AeroSpace".into())]);
}

#[test]
fn undo_partial_restore_notice_surfaces_on_arrange_and_clears_on_rearrange() {
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    assert!(!super::undo_kept(&mut ui, 0));
    assert_eq!(ui.tour.as_ref().unwrap().undo_notice, None);

    assert!(super::undo_kept(&mut ui, 2));
    assert_eq!(
        ui.tour.as_ref().unwrap().undo_notice.as_deref(),
        Some("2 windows kept their tiled size")
    );
    // Renders cleanly on Arrange alongside conflicts in both themes.
    ui.tour.as_mut().unwrap().conflicts = vec![Conflict::EdgeTiling];
    for dark in [true, false] {
        let p = crate::controls::Paint::new(dark, 2.0);
        assert!(super::overlay(&ui, p, false).is_some());
    }

    // Arranging again clears the previous notice.
    super::input(&mut ui, Input::Continue);
    assert_eq!(ui.tour.as_ref().unwrap().undo_notice, None);
}

#[test]
fn skip_starts_tiling_in_place_while_early_dismiss_and_undo_persist_pause() {
    use spaceman::config::paused_after_skip_at;

    // Clicking Skip on first-run Arrange records completion, clears `paused-after-skip`, and
    // starts automatic tiling right where the user's windows already are (#898).
    let skip_dir = temp_dir("skip-starts-tiling");
    let mut skip_ui = crate::playground::blank_fixture();
    super::tour_scene(&mut skip_ui, Step::Arrange, true, false);
    skip_ui.tour.as_mut().unwrap().state_dir = Some(skip_dir.clone());
    super::input(&mut skip_ui, Input::Skip);
    assert!(completion_recorded_at(&skip_dir));
    assert!(!paused_after_skip_at(&skip_dir));
    assert!(skip_ui.agent.as_ref().unwrap().automatic);
    assert_eq!(launch_step_at(&skip_dir, true), None);
    drop(std::fs::remove_dir_all(skip_dir));

    // Closing the tour window on Arrange (Dismiss) records completion AND `paused-after-skip`,
    // so subsequent launches neither re-open Welcome nor start automatic tiling by surprise.
    let dir = temp_dir("paused-after-skip-flow");
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Arrange, true, false);
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    super::dismiss(&mut ui);
    assert!(completion_recorded_at(&dir));
    assert!(paused_after_skip_at(&dir));
    assert!(!ui.agent.as_ref().unwrap().automatic);
    assert_eq!(launch_step_at(&dir, true), None);

    // Resuming from UI/menu bar opens Arrange directly with no Back button to Welcome/Setup,
    // and keeps tile edits if `open_arrange_preview` is invoked again while already open.
    ui.open_arrange_preview();
    {
        let tour = ui.tour.as_mut().unwrap();
        tour.state_dir = Some(dir.clone());
        tour.board = Board::fixture_laptop();
        assert_eq!(tour.flow.step(), Step::Arrange);
        assert!(!tour.flow.view().can_go_back);
        assert!(tour.board.click(WorkspaceId::ONE, 1));
    }
    let edited_ws1 = tiles_on(&ui.tour.as_ref().unwrap().board, WorkspaceId::ONE).len();
    ui.open_arrange_preview();
    assert_eq!(
        tiles_on(&ui.tour.as_ref().unwrap().board, WorkspaceId::ONE).len(),
        edited_ws1
    );

    // Dismissing the resumed preview keeps `paused-after-skip` intact.
    super::dismiss(&mut ui);
    assert!(paused_after_skip_at(&dir));
    assert!(!ui.agent.as_ref().unwrap().automatic);

    // Clicking Skip from the resumed preview (e.g. legacy v0.3.9 marker or post-dismiss resume)
    // clears `paused-after-skip` and starts tiling without forcing auto-arrange (#898).
    ui.open_arrange_preview();
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    super::input(&mut ui, Input::Skip);
    assert!(!paused_after_skip_at(&dir));
    assert!(ui.agent.as_ref().unwrap().automatic);

    // Confirming Arrange & start clears `paused-after-skip`; Undo & restore re-arms it so
    // quitting after Undo still stays paused on next launch; confirming again clears it.
    ui.agent.as_mut().unwrap().automatic = false;
    spaceman::config::record_paused_after_skip_at(&dir).unwrap();
    ui.open_arrange_preview();
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    super::input(&mut ui, Input::Continue);
    assert!(!paused_after_skip_at(&dir));
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::TryIt);

    super::input(&mut ui, Input::Undo);
    assert!(paused_after_skip_at(&dir));
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Arrange);

    super::input(&mut ui, Input::Continue);
    assert!(!paused_after_skip_at(&dir));
    super::input(&mut ui, Input::Continue);
    assert!(ui.tour.is_none());
    assert!(!paused_after_skip_at(&dir));
    drop(std::fs::remove_dir_all(dir));

    // Closing the first-run window before arranging also records `paused-after-skip`.
    let early_dir = temp_dir("early-dismiss-paused");
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Welcome, false, false);
    ui.tour.as_mut().unwrap().state_dir = Some(early_dir.clone());
    super::dismiss(&mut ui);
    assert!(completion_recorded_at(&early_dir));
    assert!(paused_after_skip_at(&early_dir));
    drop(std::fs::remove_dir_all(early_dir));

    // If headless `spaceman ctl resume` starts tiling while the Arrange preview is open,
    // dismissing or closing the preview afterward must leave `paused-after-skip` cleared.
    let ctl_dir = temp_dir("ctl-resume-then-close");
    spaceman::config::record_paused_after_skip_at(&ctl_dir).unwrap();
    let mut ui = crate::playground::blank_fixture();
    ui.hud_preview = Some(crate::hud::HudPreview::sample());
    super::tour_scene(&mut ui, Step::Setup, true, false);
    // `open_arrange_preview` clears Playground stages and replaces a non-Arrange tour.
    ui.open_arrange_preview();
    assert!(ui.hud_preview.is_none());
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Arrange);
    ui.tour.as_mut().unwrap().state_dir = Some(ctl_dir.clone());
    // Simulate `spaceman ctl resume` turning automatic tiling on and clearing the file.
    spaceman::config::clear_paused_after_skip_at(&ctl_dir);
    ui.agent.as_mut().unwrap().automatic = true;
    super::dismiss(&mut ui);
    assert!(ui.tour.is_none());
    assert!(
        !paused_after_skip_at(&ctl_dir),
        "closing an open preview after `ctl resume` must not re-write paused-after-skip"
    );
    drop(std::fs::remove_dir_all(ctl_dir));
}

#[test]
fn start_tour_preserves_open_first_run_tour_without_persisting_pause() {
    use spaceman::config::paused_after_skip_at;

    let dir = temp_dir("start-tour-preserves-first-run");
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::Setup, false, false);
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    // Clicking `Setup Tour…` while a first-run tour is already open must keep it non-manual
    // and must NOT dismiss it or write `paused-after-skip`.
    ui.start_tour();
    assert!(!paused_after_skip_at(&dir));
    assert!(!ui.tour.as_ref().unwrap().flow.manual());
    assert_eq!(ui.tour.as_ref().unwrap().flow.step(), Step::Setup);
    drop(std::fs::remove_dir_all(dir));
}

#[test]
fn live_undo_poll_keeps_clamping_stale_true_bridge_snapshot() {
    let dir = temp_dir("live-undo-stale-snap");
    for do_skip in [true, false] {
        let mut ui = crate::playground::blank_fixture();
        super::tour_scene(&mut ui, Step::TryIt, true, false);
        ui.fixture = false;
        ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
        ui.agent.as_mut().unwrap().automatic = true;
        super::input(&mut ui, Input::Undo);
        // Optimistic false poll before bridge news must NOT disarm snapshot clamping.
        let optimistic = super::ui_setup_state(&ui);
        super::input(&mut ui, Input::Status(optimistic));
        let mut stale = ui.agent.clone().unwrap();
        stale.automatic = true;
        super::filter_agent_snapshot(&mut ui, &mut stale);
        assert!(!stale.automatic);
        ui.agent = Some(stale);
        let after_stale = super::ui_setup_state(&ui);
        super::input(&mut ui, Input::Status(after_stale));
        assert!(!ui.tour.as_ref().unwrap().flow.view().tiling);
        if do_skip {
            super::input(&mut ui, Input::Skip);
            assert!(ui.tour.is_none());
            assert!(!spaceman::config::paused_after_skip_at(&dir));
        } else {
            super::dismiss(&mut ui);
            assert!(spaceman::config::paused_after_skip_at(&dir));
        }
    }
    // Coalesced post-Undo ack: `automatic: false` overwritten by `ctl resume` `automatic: true`
    // at `undo_ack == 1` (or Undo while already paused) passes through unclamped and clears Flow.
    let mut ui = crate::playground::blank_fixture();
    super::tour_scene(&mut ui, Step::TryIt, true, false);
    ui.fixture = false;
    ui.tour.as_mut().unwrap().state_dir = Some(dir.clone());
    ui.agent.as_mut().unwrap().automatic = false;
    super::input(&mut ui, Input::Undo);
    let mut resumed = ui.agent.clone().unwrap();
    resumed.undo_ack = 1;
    assert_ne!(ui.agent.as_ref(), Some(&resumed));
    resumed.automatic = true;
    super::filter_agent_snapshot(&mut ui, &mut resumed);
    assert!(resumed.automatic);
    ui.agent = Some(resumed);
    let st = super::ui_setup_state(&ui);
    super::input(&mut ui, Input::Status(st));
    assert!(ui.tour.as_ref().unwrap().flow.view().tiling);
    super::dismiss(&mut ui);
    assert!(!spaceman::config::paused_after_skip_at(&dir));
    drop(std::fs::remove_dir_all(dir));
}
