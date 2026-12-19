//! #747: selecting another tab of a floated AppKit tab group swaps the window the group shows.
//! The outgoing tab's float was forgotten once it left the snapshot, and the incoming tab was
//! tiled as a new window: the group turned into a full-size tile and no longer parked with
//! the workspace it floated on. Reported by @coygeek.

use super::super::reconciliation::{app_window, column, studio_display};
use super::super::*;
use crate::workspace::FloatCause;

const TABS: &str = "com.example.Tabs";
const OTHER: &str = "com.example.Other";

fn app(
    bundle_id: &str,
    focused: Option<&crate::PhysicalWindowId>,
    windows: &[(&crate::PhysicalWindowId, crate::Rect)],
    app: &AppInstanceId,
) -> crate::AppObservation {
    crate::AppObservation::Complete {
        app: crate::ObservedApplication {
            id: app.clone(),
            bundle_id: bundle_id.into(),
        },
        focused: focused.cloned(),
        windows: windows
            .iter()
            .map(|(window, frame)| crate::ObservedWindow {
                id: (*window).clone(),
                frame: *frame,
                resizable: true,
                title: None,
                document: None,
            })
            .collect(),
    }
}

fn observe(applications: Vec<crate::AppObservation>) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications,
    }
}

const FLOAT: crate::Rect = crate::Rect {
    x: 300,
    y: 120,
    width: 620,
    height: 420,
};

/// `tab` floated by hand over `neighbor`, the one tile; `next_tab` is the group's other tab.
fn floated_group() -> (
    WorkspaceRuntime<FakeBackend>,
    crate::PhysicalWindowId,
    crate::PhysicalWindowId,
    crate::PhysicalWindowId,
) {
    let (tab, next_tab, neighbor) = (
        app_window(1, 1, 10),
        app_window(1, 1, 11),
        app_window(2, 1, 20),
    );
    let full = column(0, 2560);
    let mut runtime = runtime(FakeBackend {
        frames: [(tab.clone(), FLOAT), (neighbor.clone(), full)].into(),
        focused: Some(tab.clone()),
        observation: Some(observe(vec![
            app(TABS, Some(&tab), &[(&tab, FLOAT)], &tab.app),
            app(OTHER, None, &[(&neighbor, full)], &neighbor.app),
        ])),
        ..FakeBackend::default()
    });
    bind(&mut runtime, WorkspaceId::ONE, &neighbor);
    runtime
        .workspaces
        .float(tab.clone(), WorkspaceId::ONE, FloatCause::Manual);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(runtime.backend.frames[&tab], FLOAT);
    runtime.backend.calls.clear();
    (runtime, tab, next_tab, neighbor)
}

/// The window server orders `tab` out and `next_tab` is the group's selected, focused tab.
fn select_next_tab(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    tab: &crate::PhysicalWindowId,
    next_tab: &crate::PhysicalWindowId,
    neighbor: &crate::PhysicalWindowId,
) {
    runtime.backend.frames.remove(tab);
    runtime.backend.server_frames.insert(tab.clone(), FLOAT);
    runtime.backend.ordered_out.insert(tab.window_id);
    runtime.backend.frames.insert(next_tab.clone(), FLOAT);
    runtime.backend.focused = Some(next_tab.clone());
    let full = runtime.backend.frames[neighbor];
    runtime.backend.observation = Some(observe(vec![
        app(TABS, Some(next_tab), &[(next_tab, FLOAT)], &tab.app),
        app(OTHER, None, &[(neighbor, full)], &neighbor.app),
    ]));
}

fn assert_float_moved_to(
    runtime: &WorkspaceRuntime<FakeBackend>,
    tab: &crate::PhysicalWindowId,
    next_tab: &crate::PhysicalWindowId,
    neighbor: &crate::PhysicalWindowId,
) {
    assert_eq!(runtime.workspaces.workspace_of(next_tab), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(next_tab),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.workspaces.is_manual_float(next_tab));
    assert_eq!(runtime.workspaces.workspace_of_any(tab), None);
    assert_eq!(runtime.backend.frames[next_tab], FLOAT);
    assert_eq!(
        runtime.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![neighbor.clone()]
    );
}

#[test]
fn the_incoming_tab_of_a_floated_group_keeps_the_float() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    select_next_tab(&mut runtime, &tab, &next_tab, &neighbor);

    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    assert_float_moved_to(&runtime, &tab, &next_tab, &neighbor);
    let moved =
        |call: &BackendCall| matches!(call, BackendCall::Apply(window, _) if *window == next_tab);
    assert!(
        !runtime.backend.calls.iter().any(moved),
        "the incoming tab stays where the float was"
    );
}

#[test]
fn an_incoming_tab_listed_beside_its_outgoing_float_waits_for_the_handoff() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    let full = runtime.backend.frames[&neighbor];
    // Mid-switch: both tabs are listed at the group's frame.
    runtime.backend.frames.insert(next_tab.clone(), FLOAT);
    runtime.backend.focused = Some(next_tab.clone());
    runtime.backend.observation = Some(observe(vec![
        app(
            TABS,
            Some(&next_tab),
            &[(&tab, FLOAT), (&next_tab, FLOAT)],
            &tab.app,
        ),
        app(OTHER, None, &[(&neighbor, full)], &neighbor.app),
    ]));
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(runtime.workspaces.workspace_of_any(&next_tab), None);
    assert_eq!(runtime.backend.frames[&next_tab], FLOAT);

    runtime.backend.advance(Duration::from_millis(75));
    select_next_tab(&mut runtime, &tab, &next_tab, &neighbor);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    assert_float_moved_to(&runtime, &tab, &next_tab, &neighbor);
}

#[test]
fn a_new_window_at_a_float_that_stays_listed_is_adopted_after_the_wait() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    let full = runtime.backend.frames[&neighbor];
    runtime.backend.frames.insert(next_tab.clone(), FLOAT);
    runtime.backend.observation = Some(observe(vec![
        app(
            TABS,
            Some(&tab),
            &[(&tab, FLOAT), (&next_tab, FLOAT)],
            &tab.app,
        ),
        app(OTHER, None, &[(&neighbor, full)], &neighbor.app),
    ]));
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(runtime.workspaces.workspace_of_any(&next_tab), None);

    runtime.backend.advance(cycle::TAB_HANDOFF_SETTLE);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    assert_eq!(
        runtime.workspaces.workspace_of(&next_tab),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&tab),
        Some(WorkspaceId::ONE)
    );
}

/// #754: a native tab group shown from the Scratchpad selects another tab. The incoming tab
/// takes the Scratchpad entry, so Toggle hides the group instead of finding the Scratchpad
/// empty, and it summons again at the size it was shown at. Reported by @coygeek.
#[test]
fn the_incoming_tab_of_a_shown_scratchpad_group_stays_in_the_scratchpad() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    runtime.replace_config(Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap());
    let size = Some((FLOAT.width, FLOAT.height));
    assert!(runtime.workspaces.stash(tab.clone(), size));
    runtime.workspaces.show_scratchpad(&tab, WorkspaceId::ONE);
    select_next_tab(&mut runtime, &tab, &next_tab, &neighbor);

    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    let pad = runtime.workspaces.scratchpad();
    let entry = pad
        .entry(&next_tab)
        .expect("the incoming tab is in the scratchpad");
    assert_eq!(entry.shown_on, Some(WorkspaceId::ONE));
    assert_eq!(entry.size, size);
    assert!(pad.entry(&tab).is_none());
    assert_eq!(runtime.workspaces.workspace_of(&next_tab), None);
    assert_eq!(runtime.backend.frames[&next_tab], FLOAT);
    assert_eq!(
        runtime.workspaces.engine(WorkspaceId::ONE).bound_windows(),
        vec![neighbor.clone()]
    );
}

/// #769: leaving a desktop orders a hand float out while the window server still lists it at
/// its frame, and a window of its app on the arriving desktop can sit at that same frame. That
/// window is not a tab replacing the float: it must not take the float (or wait for it).
/// Reported by @coygeek.
#[test]
fn a_window_on_the_arriving_desktop_at_a_floats_frame_does_not_take_the_float() {
    let (mut runtime, tab, arriving, neighbor) = floated_group();
    runtime.backend.space_changed_at = Some(runtime.backend.now());
    runtime
        .backend
        .advance(SPACE_TRANSITION_SETTLE + Duration::from_millis(100));
    select_next_tab(&mut runtime, &tab, &arriving, &neighbor);

    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    assert_eq!(runtime.workspaces.floating_workspace_of(&arriving), None);
    assert_eq!(
        runtime.workspaces.workspace_of(&arriving),
        Some(WorkspaceId::ONE)
    );
}

/// #765 (a): two-cycle race where AppKit orders the outgoing tab of a shown Scratchpad
/// group out on cycle 1 before the incoming tab enters `AXWindows` on cycle 2. The
/// Scratchpad entry waits out `TAB_SWITCH_SETTLE` instead of being forgotten on cycle 1,
/// hands over on cycle 2, and Toggle hides the group at its saved size.
#[test]
fn two_cycle_tab_switch_in_shown_scratchpad_group_preserves_scratchpad() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    runtime.replace_config(Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap());
    let size = Some((FLOAT.width, FLOAT.height));
    assert!(runtime.workspaces.stash(tab.clone(), size));
    runtime.workspaces.show_scratchpad(&tab, WorkspaceId::ONE);
    let full = runtime.backend.frames[&neighbor];

    // Cycle 1: AppKit ordered `tab` out before `next_tab` enters AXWindows; the window
    // server lists both surfaces at the group's corner, and AX reports an empty list for TABS.
    runtime.backend.frames.remove(&tab);
    runtime.backend.server_frames.insert(tab.clone(), FLOAT);
    runtime.backend.ordered_out.insert(tab.window_id);
    runtime.backend.frames.insert(next_tab.clone(), FLOAT);
    runtime.backend.ordered_out.insert(next_tab.window_id);
    runtime.backend.focused = None;
    runtime.backend.observation = Some(observe(vec![
        app(TABS, None, &[], &tab.app),
        app(OTHER, None, &[(&neighbor, full)], &neighbor.app),
    ]));

    let status = runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert!(
        runtime.workspaces.scratchpad().entry(&tab).is_some(),
        "outgoing tab must keep Scratchpad residency while waiting for incoming tab"
    );
    assert!(status.close_recheck.is_some());

    // Cycle 2: 75ms later, `next_tab` enters AXWindows and takes focus.
    runtime.backend.advance(Duration::from_millis(75));
    runtime.backend.ordered_out.remove(&next_tab.window_id);
    runtime.backend.focused = Some(next_tab.clone());
    runtime.backend.observation = Some(observe(vec![
        app(TABS, Some(&next_tab), &[(&next_tab, FLOAT)], &tab.app),
        app(OTHER, None, &[(&neighbor, full)], &neighbor.app),
    ]));
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    let entry = runtime
        .workspaces
        .scratchpad()
        .entry(&next_tab)
        .expect("incoming tab inherits Scratchpad residency");
    assert_eq!(entry.shown_on, Some(WorkspaceId::ONE));
    assert_eq!(entry.size, size);
    assert!(runtime.workspaces.scratchpad().entry(&tab).is_none());
    assert_eq!(runtime.workspaces.workspace_of(&next_tab), None);

    // Toggle now hides the group instead of reporting "Scratchpad is empty".
    let toggle = runtime.scratchpad_command(
        crate::scratchpad::ScratchpadCommand::Toggle,
        studio_display(),
        &AtomicBool::new(false),
    );
    assert!(toggle.is_ok(), "toggle failed: {:?}", toggle.err());
    assert_eq!(
        runtime
            .workspaces
            .scratchpad()
            .entry(&next_tab)
            .and_then(|entry| entry.shown_on),
        None
    );
}

/// #765 (b): switching tabs while `summon_scratchpad` still awaits window-server
/// confirmation (`parked.summon_destination(&tab).is_some()`) still hands Scratchpad
/// residency to the incoming tab and retires the outgoing tab's pending summon record.
#[test]
fn tab_switch_while_scratchpad_summon_is_pending_preserves_scratchpad() {
    let (mut runtime, tab, next_tab, neighbor) = floated_group();
    runtime.replace_config(Config::parse("version = 1\n[labs]\nscratchpad = true\n").unwrap());
    let size = Some((FLOAT.width, FLOAT.height));
    assert!(runtime.workspaces.stash(tab.clone(), size));
    runtime.workspaces.show_scratchpad(&tab, WorkspaceId::ONE);
    runtime.parked.insert(tab.clone(), FLOAT, None);
    runtime
        .parked
        .summon_written(&tab, FLOAT, runtime.backend.now());

    select_next_tab(&mut runtime, &tab, &next_tab, &neighbor);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();

    let entry = runtime
        .workspaces
        .scratchpad()
        .entry(&next_tab)
        .expect("incoming tab inherits Scratchpad residency during pending summon");
    assert_eq!(entry.shown_on, Some(WorkspaceId::ONE));
    assert_eq!(entry.size, size);
    assert!(!runtime.parked.contains_key(&tab));
    assert_eq!(runtime.workspaces.workspace_of(&next_tab), None);
}

#[test]
fn float_tab_handover_requires_positive_tab_evidence_when_tracking_window_ids() {
    // 1. Brand-new standalone window (unknown ID, not multi-tabbed) does not inherit the float.
    let (mut runtime, tab, fresh, neighbor) = floated_group();
    runtime.backend.tracks_all_window_ids = true;
    select_next_tab(&mut runtime, &tab, &fresh, &neighbor);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(runtime.workspaces.floating_workspace_of(&fresh), None);
    assert_eq!(
        runtime.workspaces.workspace_of(&fresh),
        Some(WorkspaceId::ONE)
    );

    // 2. Brand-new ⌘T tab (unknown ID, focused and multi-tabbed) keeps the float.
    let (mut runtime, tab, new_tab, neighbor) = floated_group();
    runtime.backend.tracks_all_window_ids = true;
    runtime.backend.multi_tab_windows.insert(new_tab.clone());
    select_next_tab(&mut runtime, &tab, &new_tab, &neighbor);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_float_moved_to(&runtime, &tab, &new_tab, &neighbor);

    // 3. Pre-existing inactive tab (known to WindowServer on prior cycle) keeps the float.
    let (mut runtime, tab, existing_tab, neighbor) = floated_group();
    runtime.backend.tracks_all_window_ids = true;
    runtime
        .backend
        .server_frames
        .insert(existing_tab.clone(), FLOAT);
    runtime.backend.ordered_out.insert(existing_tab.window_id);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    runtime.backend.ordered_out.remove(&existing_tab.window_id);
    select_next_tab(&mut runtime, &tab, &existing_tab, &neighbor);
    runtime
        .cycle(studio_display(), &AtomicBool::new(false))
        .unwrap();
    assert_float_moved_to(&runtime, &tab, &existing_tab, &neighbor);
}
