//! A second window its app leaves out of the Accessibility snapshot past the omission settle,
//! while still on screen, then lists again (Slack's second window did this repeatedly): it
//! floats in place until observed steadily, instead of splitting its app's tile each time.

use super::*;

const MAIN: u32 = 10;
const SECOND: u32 = 11;

fn listed(
    runtime: &WorkspaceRuntime<FakeBackend>,
    focused: u32,
    ids: &[u32],
) -> crate::NativeObservation {
    let windows: Vec<_> = ids
        .iter()
        .map(|&id| {
            (
                window(id),
                runtime
                    .backend
                    .frames
                    .get(&window(id))
                    .copied()
                    .unwrap_or(frame(50)),
            )
        })
        .collect();
    observation_for_windows("com.example.Test", &window(focused), &windows)
}

fn cycle(runtime: &mut WorkspaceRuntime<FakeBackend>) {
    runtime.cycle(outputs(), &AtomicBool::new(false)).unwrap();
}

fn written(runtime: &WorkspaceRuntime<FakeBackend>, window: &crate::PhysicalWindowId) -> bool {
    runtime.backend.calls.iter().any(|call| {
        matches!(call, BackendCall::Apply(applied, _) | BackendCall::SetPosition(applied, _) if applied == window)
    })
}

fn tiles(
    runtime: &WorkspaceRuntime<FakeBackend>,
    workspace: WorkspaceId,
) -> Vec<crate::PhysicalWindowId> {
    runtime.workspaces.engine(workspace).bound_windows()
}

/// The main window tiled alone; the second window shows up and tiles beside it at once.
fn split_pair() -> WorkspaceRuntime<FakeBackend> {
    let backend = FakeBackend {
        frames: [(window(MAIN), frame(50)), (window(SECOND), frame(50))]
            .into_iter()
            .collect(),
        focused: Some(window(MAIN)),
        frontmost: Some(window(MAIN).app),
        ..FakeBackend::default()
    };
    let mut runtime = runtime(backend);
    runtime.backend.observation = Some(listed(&runtime, MAIN, &[MAIN, SECOND]));
    bind(&mut runtime, WorkspaceId::ONE, &window(MAIN));
    cycle(&mut runtime);
    runtime
}

/// Drops the second window from the snapshot until its tile retires, while the window server
/// keeps it on screen.
fn omit_until_retired(runtime: &mut WorkspaceRuntime<FakeBackend>) {
    runtime.backend.observation = Some(listed(runtime, MAIN, &[MAIN]));
    cycle(runtime);
    assert_eq!(
        runtime.workspaces.workspace_of(&window(SECOND)),
        Some(WorkspaceId::ONE)
    );
    runtime
        .backend
        .advance(OMISSION_SETTLE + Duration::from_millis(100));
    cycle(runtime);
    assert_eq!(runtime.workspaces.residency(&window(SECOND)), None);
    assert_eq!(
        runtime.backend.frames[&window(MAIN)],
        outputs().main().frame
    );
}

fn relist(runtime: &mut WorkspaceRuntime<FakeBackend>, focused: u32) {
    runtime.backend.observation = Some(listed(runtime, focused, &[MAIN, SECOND]));
    runtime.backend.calls.clear();
    cycle(runtime);
}

/// The second window back after a settled omission, floating in place on workspace one.
fn held() -> WorkspaceRuntime<FakeBackend> {
    let mut runtime = split_pair();
    omit_until_retired(&mut runtime);
    relist(&mut runtime, MAIN);
    assert_floats_in_place(&runtime, "first listing back");
    runtime
}

fn assert_floats_in_place(runtime: &WorkspaceRuntime<FakeBackend>, context: &str) {
    assert!(
        matches!(
            runtime.workspaces.residency(&window(SECOND)),
            Some(crate::workspace::Residency::Floating {
                workspace,
                cause: crate::workspace::FloatCause::Automatic,
                ..
            }) if workspace == WorkspaceId::ONE
        ),
        "{context}: an automatic float on the workspace showing it"
    );
    assert!(
        !written(runtime, &window(SECOND)),
        "{context}: not moved or resized"
    );
    assert_eq!(
        runtime.backend.frames[&window(MAIN)],
        outputs().main().frame,
        "{context}: the main tile keeps the whole display"
    );
}

#[test]
fn a_relisted_second_window_floats_in_place_until_steady_then_tiles_once() {
    let mut runtime = held();

    // Dropped again for a moment, then back: the steady wait starts over.
    runtime.backend.advance(OMISSION_SETTLE / 2);
    runtime.backend.observation = Some(listed(&runtime, MAIN, &[MAIN]));
    cycle(&mut runtime);
    runtime.backend.advance(OMISSION_SETTLE / 2);
    relist(&mut runtime, MAIN);
    assert_floats_in_place(&runtime, "back after a brief omission");
    runtime.backend.advance(OMISSION_SETTLE / 2);
    relist(&mut runtime, MAIN);
    assert_floats_in_place(&runtime, "observed for less than the settle");

    runtime.backend.advance(OMISSION_SETTLE / 2);
    relist(&mut runtime, MAIN);
    assert_eq!(
        tiles(&runtime, WorkspaceId::ONE),
        vec![window(MAIN), window(SECOND)]
    );
    assert!(runtime.settled_omissions.is_empty());
    runtime.backend.advance(OMISSION_SETTLE);
    relist(&mut runtime, MAIN);
    assert_eq!(
        tiles(&runtime, WorkspaceId::ONE),
        vec![window(MAIN), window(SECOND)],
        "tiled once, not again"
    );
}

#[test]
fn an_unavailable_snapshot_proves_nothing() {
    let mut runtime = held();
    runtime.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Unavailable {
            app: window(MAIN).app,
            error: "timed out".into(),
        }],
    });
    runtime.backend.advance(OMISSION_SETTLE / 2);
    cycle(&mut runtime);
    assert!(runtime.settled_omissions.contains_key(&window(SECOND)));

    // The listing it already had still counts toward steady.
    runtime.backend.advance(OMISSION_SETTLE / 2);
    relist(&mut runtime, MAIN);
    assert_eq!(
        runtime.workspaces.workspace_of(&window(SECOND)),
        Some(WorkspaceId::ONE)
    );
}

#[test]
fn another_new_window_tiles_at_once_while_one_is_held() {
    let mut runtime = held();
    runtime.backend.frames.insert(window(12), frame(50));
    runtime.backend.observation = Some(listed(&runtime, MAIN, &[MAIN, SECOND, 12]));
    cycle(&mut runtime);
    assert_eq!(
        runtime.workspaces.workspace_of(&window(12)),
        Some(WorkspaceId::ONE)
    );
    assert!(
        runtime
            .workspaces
            .floating_workspace_of(&window(SECOND))
            .is_some()
    );
}

#[test]
fn a_lone_window_back_after_a_settled_omission_tiles_at_once() {
    let mut runtime = split_pair();
    omit_until_retired(&mut runtime);

    // Its app no longer holds a tile: nothing to split, so nothing to wait for.
    runtime.backend.frames.remove(&window(MAIN));
    runtime.backend.focused = None;
    runtime.backend.observation = Some(listed(&runtime, SECOND, &[]));
    runtime.backend.advance(OMISSION_SETTLE * 2);
    cycle(&mut runtime);
    cycle(&mut runtime);
    assert_eq!(runtime.workspaces.workspace_of(&window(MAIN)), None);
    runtime.backend.focused = Some(window(SECOND));
    runtime.backend.observation = Some(listed(&runtime, SECOND, &[SECOND]));
    cycle(&mut runtime);
    assert_eq!(
        runtime.workspaces.workspace_of(&window(SECOND)),
        Some(WorkspaceId::ONE)
    );
    assert!(runtime.settled_omissions.is_empty());
}

#[test]
fn a_float_or_tile_rule_still_decides() {
    for action in ["float", "tile"] {
        let mut runtime = split_pair();
        omit_until_retired(&mut runtime);
        runtime.config = Config::parse(&format!(
            "version = 1\n[[rules]]\nbundle_id = 'com.example.Test'\naction = '{action}'"
        ))
        .unwrap();
        relist(&mut runtime, MAIN);
        cycle(&mut runtime);
        let floats = runtime
            .workspaces
            .floating_workspace_of(&window(SECOND))
            .is_some();
        assert_eq!(floats, action == "float", "{action} rule");
        assert!(runtime.settled_omissions.is_empty(), "{action} rule");
    }
}

#[test]
fn a_route_for_the_first_window_only_still_holds_the_second() {
    let mut runtime = split_pair();
    omit_until_retired(&mut runtime);
    runtime.config = Config::parse(
        "version = 1\n[[rules]]\nbundle_id = 'com.example.Test'\naction = 'route'\nworkspace = 1",
    )
    .unwrap();
    relist(&mut runtime, MAIN);
    assert_floats_in_place(&runtime, "bundle-level route");
}

#[test]
fn toggle_float_on_a_held_window_tiles_it_at_once() {
    let mut runtime = held();
    runtime.backend.focused = Some(window(SECOND));
    relist(&mut runtime, SECOND);
    runtime
        .toggle_float(outputs(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        tiles(&runtime, WorkspaceId::ONE),
        vec![window(MAIN), window(SECOND)]
    );
    cycle(&mut runtime);
    assert!(runtime.settled_omissions.is_empty());

    // Toggled again it floats by hand, as any tile does.
    runtime
        .toggle_float(outputs(), &AtomicBool::new(false))
        .unwrap();
    assert!(runtime.workspaces.is_manual_float(&window(SECOND)));
}

#[test]
fn pin_or_move_keeps_a_held_window_where_the_user_put_it() {
    let mut runtime = held();
    runtime.backend.focused = Some(window(SECOND));
    relist(&mut runtime, SECOND);
    runtime
        .toggle_pin(outputs(), &AtomicBool::new(false))
        .unwrap();
    runtime.backend.advance(OMISSION_SETTLE * 2);
    relist(&mut runtime, SECOND);
    assert!(runtime.workspaces.is_manual_float(&window(SECOND)));
    assert!(runtime.workspaces.is_pinned_by_hand(&window(SECOND)));
    assert_eq!(tiles(&runtime, WorkspaceId::ONE), vec![window(MAIN)]);

    let mut runtime = held();
    runtime
        .move_window(
            window(SECOND),
            WorkspaceId::TWO,
            outputs(),
            &AtomicBool::new(false),
        )
        .unwrap();
    runtime.backend.advance(OMISSION_SETTLE * 2);
    relist(&mut runtime, MAIN);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&window(SECOND)),
        Some(WorkspaceId::TWO)
    );
    assert!(runtime.workspaces.is_manual_float(&window(SECOND)));
    assert!(runtime.settled_omissions.is_empty());
}

#[test]
fn it_tiles_on_the_workspace_it_came_back_on_not_the_one_switched_to() {
    let mut runtime = held();
    runtime
        .switch(WorkspaceId::TWO, outputs(), &AtomicBool::new(false))
        .unwrap();
    // Even listed while workspace two shows, it waits with workspace one.
    for _ in 0..3 {
        runtime.backend.advance(OMISSION_SETTLE);
        relist(&mut runtime, MAIN);
    }
    assert!(tiles(&runtime, WorkspaceId::TWO).is_empty());
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&window(SECOND)),
        Some(WorkspaceId::ONE)
    );

    runtime
        .switch(WorkspaceId::ONE, outputs(), &AtomicBool::new(false))
        .unwrap();
    relist(&mut runtime, MAIN);
    assert!(
        runtime
            .workspaces
            .floating_workspace_of(&window(SECOND))
            .is_some()
    );
    runtime.backend.advance(OMISSION_SETTLE);
    relist(&mut runtime, MAIN);
    assert_eq!(
        tiles(&runtime, WorkspaceId::ONE),
        vec![window(MAIN), window(SECOND)]
    );
    assert!(tiles(&runtime, WorkspaceId::TWO).is_empty());
}

#[test]
fn a_window_that_really_closes_leaves_nothing_behind() {
    let mut runtime = held();
    runtime.backend.frames.remove(&window(SECOND));
    runtime.backend.observation = Some(listed(&runtime, MAIN, &[MAIN]));
    runtime.backend.advance(OMISSION_SETTLE * 2);
    cycle(&mut runtime);
    cycle(&mut runtime);
    assert_eq!(runtime.workspaces.residency(&window(SECOND)), None);
    assert!(runtime.settled_omissions.is_empty());
}

#[test]
fn a_pinned_hand_float_comes_back_pinned_in_place() {
    let mut runtime = split_pair();
    runtime.backend.focused = Some(window(SECOND));
    relist(&mut runtime, SECOND);
    runtime
        .toggle_float(outputs(), &AtomicBool::new(false))
        .unwrap();
    runtime
        .toggle_pin(outputs(), &AtomicBool::new(false))
        .unwrap();
    let floated = runtime.backend.frames[&window(SECOND)];

    runtime.backend.focused = Some(window(MAIN));
    runtime.backend.observation = Some(listed(&runtime, MAIN, &[MAIN]));
    cycle(&mut runtime);
    runtime.backend.advance(Duration::from_millis(2500));
    cycle(&mut runtime);
    assert_eq!(runtime.workspaces.residency(&window(SECOND)), None);

    relist(&mut runtime, MAIN);
    assert!(runtime.workspaces.is_manual_float(&window(SECOND)));
    assert!(runtime.workspaces.is_pinned_by_hand(&window(SECOND)));
    assert_eq!(runtime.backend.frames[&window(SECOND)], floated);
    assert_eq!(
        runtime.backend.frames[&window(MAIN)],
        outputs().main().frame
    );
    runtime
        .switch(WorkspaceId::TWO, outputs(), &AtomicBool::new(false))
        .unwrap();
    relist(&mut runtime, MAIN);
    assert!(!runtime.parked.contains_key(&window(SECOND)));
}
