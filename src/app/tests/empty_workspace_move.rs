//! #201: after switching to an empty workspace on a display other than main,
//! moving the focused workspace moves that empty workspace, not main's.
use super::*;

fn moved_first(occupied: u8, empty: u8, x: i32) -> Option<WorkspaceId> {
    let ws = |n| WorkspaceId::new(n).unwrap();
    let (main, other) = (window(10), window(60));
    let mut backend = FakeBackend {
        focused: Some(other.clone()),
        frontmost: Some(other.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main.clone(), frame(50));
    backend.frames.insert(other.clone(), frame(x));
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main);
    bind(&mut rt, ws(occupied), &other);
    let cancelled = AtomicBool::new(false);
    for n in [occupied, empty] {
        rt.switch(ws(n), three_outputs(), &cancelled).unwrap();
    }
    assert_eq!(rt.focus.history().current, Some(ws(empty)));
    rt.move_workspace_to_display(DisplayTarget::Next, three_outputs(), &cancelled)
        .unwrap();
    rt.backend.persisted_monitors.first().map(|moved| moved.0)
}

#[test]
fn moves_the_empty_workspace_on_secondary() {
    assert_eq!(moved_first(6, 7, 1050), Some(WorkspaceId::new(7).unwrap()));
}

#[test]
fn control_moves_the_empty_workspace_on_main() {
    assert_eq!(moved_first(2, 3, 60), Some(WorkspaceId::new(3).unwrap()));
}

#[test]
fn a_focused_window_on_a_visible_workspace_still_wins() {
    let ws = |n| WorkspaceId::new(n).unwrap();
    let (main, other) = (window(10), window(60));
    let mut backend = FakeBackend {
        focused: Some(main.clone()),
        frontmost: Some(main.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main.clone(), frame(50));
    backend.frames.insert(other.clone(), frame(1050));
    let mut rt = runtime(backend);
    bind(&mut rt, ws(1), &main);
    bind(&mut rt, ws(6), &other);
    let cancelled = AtomicBool::new(false);
    rt.switch(ws(6), three_outputs(), &cancelled).unwrap();
    // Simulate focus settling on ws(6) before the user clicks main on ws(1).
    rt.focus.age_request(super::super::focus::FOCUS_SETTLE);
    rt.backend.focused = Some(main.clone());
    rt.move_workspace_to_display(DisplayTarget::Next, three_outputs(), &cancelled)
        .unwrap();
    assert_eq!(
        rt.backend.persisted_monitors.first().map(|moved| moved.0),
        Some(ws(1))
    );
}

#[test]
fn moving_with_follow_switches_and_focuses_the_moved_window() {
    let moved = window(10);
    let existing = window(20);
    let target = WorkspaceId::new(2).unwrap();
    let mut backend = FakeBackend {
        focused: Some(moved.clone()),
        observation: Some(observation(&moved, frame(50))),
        ..FakeBackend::default()
    };
    backend.frames.insert(moved.clone(), frame(50));
    backend
        .frames
        .insert(existing.clone(), main_parked_frame(frame(100)));
    let mut runtime = runtime_with_parked(backend, HashMap::from([(existing.clone(), frame(100))]));
    bind(&mut runtime, WorkspaceId::ONE, &moved);
    bind(&mut runtime, target, &existing);
    runtime.workspaces.remember_focus(target, &existing);

    runtime
        .move_focused_follow(target, outputs(), &AtomicBool::new(false))
        .unwrap();

    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(target)
    );
    assert_eq!(runtime.workspaces.workspace_of(&moved), Some(target));
    assert!(!runtime.parked.contains_key(&moved));
    assert_eq!(runtime.backend.focused.as_ref(), Some(&moved));
}

#[test]
fn per_display_move_workspace_on_empty_workspace_is_a_no_op() {
    let config = Config::parse(
        "version = 1
[settings]
per_display_workspaces = true
mouse_follows_focus = 'window'
",
    )
    .unwrap();
    let main_win = window(10);
    let sec_ws2 = WorkspaceId::for_pool(1, 2).unwrap();
    let mut backend = FakeBackend::default();
    backend.frames.insert(main_win.clone(), frame(50));
    let mut rt = runtime_with_config(backend, config);
    rt.note_outputs(&outputs());
    bind(&mut rt, WorkspaceId::ONE, &main_win);
    let cancelled = AtomicBool::new(false);
    rt.switch(sec_ws2, outputs(), &cancelled).unwrap();
    rt.backend.calls.clear();

    let status = rt
        .move_workspace_to_display(DisplayTarget::Next, outputs(), &cancelled)
        .unwrap();
    assert_eq!(status.active, vec![WorkspaceId::ONE, sec_ws2]);
    assert!(status.hud.is_none(), "empty move must not flash HUD");
    assert!(
        !rt.backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::WarpPointer(_))),
        "empty move must not warp pointer"
    );
}

struct FailNthStatePersistBackend {
    inner: FakeBackend,
    persist_calls: usize,
    fail_on_call: usize,
}

impl WorkspaceBackend for FailNthStatePersistBackend {
    fn now(&self) -> Instant {
        self.inner.now()
    }
    fn pause(&mut self, duration: Duration) {
        self.inner.pause(duration);
    }
    fn snapshot(
        &mut self,
        cycle: u64,
        outputs: &macos::DisplayOutputs,
    ) -> Result<crate::NativeObservation, String> {
        self.inner.snapshot(cycle, outputs)
    }
    fn is_process_running(&mut self, app: &AppInstanceId) -> bool {
        self.inner.is_process_running(app)
    }
    fn confirms_no_windows(&mut self, app: &AppInstanceId) -> bool {
        self.inner.confirms_no_windows(app)
    }
    fn confirms_set_aside(&mut self, window: &crate::PhysicalWindowId) -> bool {
        self.inner.confirms_set_aside(window)
    }
    fn frame(
        &mut self,
        window: &crate::PhysicalWindowId,
    ) -> Result<crate::Rect, macos::WindowAccessError> {
        self.inner.frame(window)
    }
    fn window_server_frame(&mut self, window: &crate::PhysicalWindowId) -> Option<crate::Rect> {
        self.inner.window_server_frame(window)
    }
    fn window_server_frames(&mut self) -> Option<HashMap<u32, crate::Rect>> {
        self.inner.window_server_frames()
    }
    fn onscreen_window_frames(&mut self) -> Option<HashMap<u32, crate::Rect>> {
        self.inner.onscreen_window_frames()
    }
    fn onscreen_window_order(&mut self) -> Option<Vec<u32>> {
        self.inner.onscreen_window_order()
    }
    fn window_owners(&mut self, window_ids: &HashSet<u32>) -> HashMap<u32, AppInstanceId> {
        self.inner.window_owners(window_ids)
    }
    fn set_position(
        &mut self,
        window: &crate::PhysicalWindowId,
        target: crate::Rect,
    ) -> macos::ApplyOutcome {
        self.inner.set_position(window, target)
    }
    fn focused_window(&mut self) -> Option<crate::PhysicalWindowId> {
        self.inner.focused_window()
    }
    fn frontmost_application(&mut self) -> Option<AppInstanceId> {
        self.inner.frontmost_application()
    }
    fn raise_window(&mut self, window: &crate::PhysicalWindowId) -> bool {
        self.inner.raise_window(window)
    }
    fn focus_window(&mut self, window: &crate::PhysicalWindowId) -> bool {
        self.inner.focus_window(window)
    }
    fn detach_tab(&mut self, window: &crate::PhysicalWindowId) -> macos::TabDetachResult {
        self.inner.detach_tab(window)
    }
    fn apply_managed(
        &mut self,
        placements: &[crate::Placement],
        settings: &Settings,
        cancelled: &AtomicBool,
    ) -> Vec<macos::ApplyResult> {
        self.inner.apply_managed(placements, settings, cancelled)
    }
    fn apply_managed_during_drag(
        &mut self,
        placements: &[crate::Placement],
        settings: &Settings,
        dragged: &crate::PhysicalWindowId,
        cancelled: &AtomicBool,
    ) -> Vec<macos::ApplyResult> {
        self.inner
            .apply_managed_during_drag(placements, settings, dragged, cancelled)
    }
    fn persist_parked(
        &mut self,
        parked: &HashMap<crate::PhysicalWindowId, crate::Rect>,
    ) -> Result<(), String> {
        self.inner.persist_parked(parked)
    }
    fn persist_workspace_state(
        &mut self,
        state: &crate::workspace::WorkspaceState,
    ) -> Result<(), String> {
        self.persist_calls += 1;
        if self.persist_calls == self.fail_on_call {
            return Err("injected state persistence failure".into());
        }
        self.inner.persist_workspace_state(state)
    }
    fn persist_window_memory(
        &mut self,
        memory: &crate::window_memory::WindowMemory,
    ) -> Result<(), String> {
        self.inner.persist_window_memory(memory)
    }
    fn persist_workspace_monitor(
        &mut self,
        workspace: WorkspaceId,
        selector: &DisplaySelector,
    ) -> Result<(), String> {
        self.inner.persist_workspace_monitor(workspace, selector)
    }
    fn journal(&mut self, line: &crate::journal::JournalLine) {
        self.inner.journal(line);
    }
}

#[test]
fn per_display_move_workspace_rolls_back_on_mid_loop_failure() {
    let config = Config::parse(
        "version = 1
[settings]
per_display_workspaces = true
",
    )
    .unwrap();
    let w1 = window(10);
    let w2 = window(11);
    let sec_ws4 = WorkspaceId::for_pool(1, 4).unwrap();
    let main_ws2 = WorkspaceId::TWO;
    let sec_ws2 = WorkspaceId::for_pool(1, 2).unwrap();
    let mut inner = FakeBackend {
        focused: Some(w1.clone()),
        frontmost: Some(w1.app.clone()),
        ..FakeBackend::default()
    };
    inner.frames.insert(w1.clone(), frame(50));
    inner.frames.insert(w2.clone(), frame(300));
    let mut rt = WorkspaceRuntime::with_backend_and_config(
        ManagementScope::Both,
        FailNthStatePersistBackend {
            inner,
            persist_calls: 0,
            // Call 1: passive switch of Secondary to sec_ws2; Call 2: moving w1; Call 3: moving w2.
            fail_on_call: 3,
        },
        HashMap::new(),
        config,
    );
    rt.note_outputs(&outputs());
    rt.workspaces.show_on("main-id", main_ws2);
    rt.workspaces.show_on("secondary-id", sec_ws4);
    rt.workspaces.own_floating(w1.clone(), main_ws2);
    rt.workspaces.own_floating(w2.clone(), main_ws2);
    rt.backend.persist_calls = 0;

    let err = rt.move_workspace_to_display(DisplayTarget::Next, outputs(), &AtomicBool::new(false));
    assert!(err.is_err());
    assert_eq!(rt.workspaces.workspace_of_any(&w1), Some(main_ws2));
    assert_eq!(rt.workspaces.workspace_of_any(&w2), Some(main_ws2));
    assert!(rt.workspaces.windows(sec_ws2).is_empty());
    let visible: Vec<_> = rt
        .visible_workspaces(&outputs())
        .into_iter()
        .map(|resolved| resolved.workspace)
        .collect();
    assert_eq!(visible, vec![main_ws2, sec_ws4]);
}
