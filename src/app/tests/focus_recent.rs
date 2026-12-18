//! `focus recent` (#926): toggling focus between the two most recently focused
//! windows on the focused workspace, tiled or floating.

use super::*;

const BUNDLE: &str = "com.example.Test";

/// The editor (10), browser (30) and floating terminal (20) on the main display, editor
/// focused, as Accessibility reports them.
fn backend() -> FakeBackend {
    let frames = [
        (window(10), frame(50)),
        (window(20), frame(300)),
        (window(30), frame(550)),
    ];
    FakeBackend {
        frames: frames.iter().cloned().collect(),
        focused: Some(window(10)),
        frontmost: Some(window(10).app),
        observation: Some(observation_for_windows(BUNDLE, &window(10), &frames)),
        ..FakeBackend::default()
    }
}

/// Workspace 1: editor and browser tiled, terminal floating.
fn seed(runtime: &mut WorkspaceRuntime<FakeBackend>) {
    bind(runtime, WorkspaceId::ONE, &window(10));
    bind(runtime, WorkspaceId::ONE, &window(30));
    runtime
        .workspaces
        .own_floating(window(20), WorkspaceId::ONE);
}

fn workspace() -> (
    WorkspaceRuntime<FakeBackend>,
    crate::PhysicalWindowId,
    crate::PhysicalWindowId,
    crate::PhysicalWindowId,
) {
    let mut runtime = runtime(backend());
    seed(&mut runtime);
    (runtime, window(10), window(20), window(30))
}

fn act(
    runtime: &mut WorkspaceRuntime<FakeBackend>,
    action: WorkerAction,
) -> Result<(), WorkerError> {
    match runtime.execute(
        WorkerCommand::Action(action, outputs()),
        &AtomicBool::new(false),
    ) {
        Some(WorkerResult::Status { result, .. }) => result.map(|_| ()),
        _ => panic!("expected worker status"),
    }
}

fn toggle(runtime: &mut WorkspaceRuntime<FakeBackend>) {
    act(runtime, WorkerAction::FocusRecent).unwrap();
}

/// A click: Accessibility reports the window focused, and a retile accepts it into the
/// workspace-local history.
fn click(runtime: &mut WorkspaceRuntime<FakeBackend>, target: &crate::PhysicalWindowId) {
    runtime.backend.focused = Some(target.clone());
    runtime.backend.frontmost = Some(target.app.clone());
    act(runtime, WorkerAction::Retile).unwrap();
}

fn focus_calls(runtime: &WorkspaceRuntime<FakeBackend>) -> Vec<u32> {
    runtime
        .backend
        .calls
        .iter()
        .filter_map(|call| match call {
            BackendCall::Focus(window) => Some(window.window_id),
            _ => None,
        })
        .collect()
}

fn history(runtime: &WorkspaceRuntime<FakeBackend>) -> Vec<u32> {
    runtime
        .focus
        .mru()
        .entries()
        .map(|entry| entry.window.window_id)
        .collect()
}

#[test]
fn toggling_returns_to_the_editor_then_back_to_the_terminal() {
    let (mut runtime, editor, terminal, _) = workspace();
    click(&mut runtime, &editor);
    click(&mut runtime, &terminal);

    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(editor.clone()));
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(terminal));
}

#[test]
fn two_windows_of_the_same_app_toggle_between_each_other() {
    let (mut runtime, editor, _, browser) = workspace();
    assert_eq!(editor.app, browser.app);
    click(&mut runtime, &editor);
    click(&mut runtime, &browser);

    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(editor));
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(browser));
}

#[test]
fn clicking_a_third_window_makes_the_terminal_the_previous_one() {
    let (mut runtime, editor, terminal, browser) = workspace();
    click(&mut runtime, &editor);
    click(&mut runtime, &terminal);
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(editor));
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(terminal.clone()));

    click(&mut runtime, &browser);
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(terminal));
}

#[test]
fn a_closed_previous_window_falls_back_to_the_next_live_one() {
    let (mut runtime, editor, terminal, browser) = workspace();
    click(&mut runtime, &browser);
    click(&mut runtime, &editor);
    click(&mut runtime, &terminal);
    assert_eq!(history(&runtime), vec![20, 10, 30]);

    runtime.forget_window(WorkspaceId::ONE, &editor);
    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(browser));
}

#[test]
fn a_single_window_workspace_is_a_clean_no_op() {
    let editor = window(10);
    let frames = [(editor.clone(), frame(50))];
    let backend = FakeBackend {
        frames: frames.iter().cloned().collect(),
        focused: Some(editor.clone()),
        frontmost: Some(editor.app.clone()),
        observation: Some(observation_for_windows(BUNDLE, &editor, &frames)),
        ..FakeBackend::default()
    };
    let mut runtime = runtime(backend);
    bind(&mut runtime, WorkspaceId::ONE, &editor);
    runtime.backend.calls.clear();

    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(editor));
    assert!(focus_calls(&runtime).is_empty());
}

#[test]
fn an_empty_workspace_is_a_clean_no_op() {
    let mut runtime = runtime(FakeBackend::default());

    toggle(&mut runtime);

    assert!(focus_calls(&runtime).is_empty());
}

#[test]
fn windows_of_other_workspaces_are_never_jumped_to() {
    let editor = window(10);
    let terminal = window(20);
    let hidden = window(40);
    // A parked window on the hidden workspace 2 stays live there across retiles.
    let parked = main_parked_frame(frame(100));
    let mut backend = backend();
    backend.frames.insert(hidden.clone(), parked);
    let mut runtime = runtime_with_parked(backend, [(hidden.clone(), parked)]);
    seed(&mut runtime);
    bind(&mut runtime, WorkspaceId::new(2).unwrap(), &hidden);
    click(&mut runtime, &editor);
    click(&mut runtime, &terminal);
    // The hidden workspace's window sits ahead of both editor and terminal in global MRU.
    runtime.note_mru_focus(&hidden);
    assert_eq!(history(&runtime), vec![40, 20, 10]);

    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(editor));
    assert!(!focus_calls(&runtime).contains(&40));
}

#[test]
fn toggling_right_after_an_unobserved_click_still_bounces_back() {
    let (mut runtime, editor, terminal, browser) = workspace();
    click(&mut runtime, &browser);
    click(&mut runtime, &editor);
    // User clicks terminal and presses `focus recent` before a cycle touches terminal into MRU.
    runtime.backend.focused = Some(terminal.clone());
    runtime.backend.frontmost = Some(terminal.app.clone());
    assert_eq!(history(&runtime), vec![10, 30]);

    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(editor));
    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(terminal));
}

#[test]
fn a_more_recent_window_on_another_visible_display_is_skipped() {
    let other = window(40);
    let mut backend = backend();
    backend.frames.insert(other.clone(), frame(1100));
    let mut runtime = runtime(backend);
    seed(&mut runtime);
    bind(&mut runtime, WorkspaceId::new(6).unwrap(), &other);
    click(&mut runtime, &window(10));
    runtime.note_mru_focus(&other);
    click(&mut runtime, &window(20));
    assert_eq!(history(&runtime), vec![20, 40, 10]);

    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(window(10)));
    assert!(!focus_calls(&runtime).contains(&40));
}

#[test]
fn pinned_window_with_hidden_home_can_be_toggled_without_recording_hidden_home() {
    let pin = window(40);
    let ws2 = WorkspaceId::new(2).unwrap();
    let ws3 = WorkspaceId::new(3).unwrap();
    let mut backend = backend();
    backend.frames.insert(pin.clone(), frame(400));
    let mut runtime = runtime(backend);
    seed(&mut runtime);
    runtime.workspaces.own_floating(pin.clone(), ws2);
    assert!(runtime.workspaces.pin(pin.clone()));
    runtime.record_focused_workspace(ws3);
    runtime.record_focused_workspace(WorkspaceId::ONE);
    click(&mut runtime, &window(10));
    runtime.note_mru_focus(&pin);
    runtime.note_mru_focus(&window(10));
    assert_eq!(history(&runtime), vec![10, 40]);

    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(pin.clone()));
    assert_eq!(runtime.focus.shown_focus(), Some(&(pin, WorkspaceId::ONE)));

    toggle(&mut runtime);
    assert_eq!(runtime.backend.focused, Some(window(10)));

    // Focusing the pin must not have poisoned back-and-forth with its hidden home (workspace 2).
    act(&mut runtime, WorkerAction::WorkspaceBackAndForth).unwrap();
    assert_eq!(
        runtime.workspaces.active_for(&DisplaySelector::Main),
        Some(ws3)
    );
}

#[test]
fn home_pin_dragged_to_another_display_and_set_aside_foreign_pin_are_skipped() {
    let dragged_pin = window(40);
    let hidden_pin = window(50);
    let mut backend = backend();
    backend.frames.insert(dragged_pin.clone(), frame(1100));
    backend.frames.insert(hidden_pin.clone(), frame(450));
    backend.set_aside.insert(hidden_pin.clone());
    backend.ordered_out.insert(hidden_pin.window_id);
    let mut runtime = runtime(backend);
    seed(&mut runtime);
    runtime
        .workspaces
        .own_floating(dragged_pin.clone(), WorkspaceId::ONE);
    assert!(runtime.workspaces.pin(dragged_pin.clone()));
    runtime
        .workspaces
        .own_floating(hidden_pin.clone(), WorkspaceId::new(2).unwrap());
    assert!(runtime.workspaces.pin(hidden_pin.clone()));
    click(&mut runtime, &window(10));
    runtime.note_mru_focus(&dragged_pin);
    runtime.note_mru_focus(&hidden_pin);
    click(&mut runtime, &window(20));

    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(window(10)));
}

#[test]
fn cancelled_focus_recent_propagates_cancellation() {
    let mut runtime = runtime(FakeBackend {
        focused: Some(window(99)),
        frontmost: Some(window(99).app),
        ..FakeBackend::default()
    });
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        runtime.focus_recent(outputs(), &cancelled),
        Err(WorkerError::Cancelled)
    ));
}

struct RejectFocusBackend {
    inner: FakeBackend,
    reject: crate::PhysicalWindowId,
}

impl WorkspaceBackend for RejectFocusBackend {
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
        if window == &self.reject {
            self.inner.calls.push(BackendCall::Focus(window.clone()));
            return false;
        }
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
fn unfocusable_top_candidate_falls_through_to_next_mru_window() {
    let editor = window(10);
    let terminal = window(20);
    let browser = window(30);
    let mut rt = WorkspaceRuntime::with_backend(
        ManagementScope::Both,
        RejectFocusBackend {
            inner: backend(),
            reject: editor.clone(),
        },
        HashMap::new(),
    );
    for win in [&editor, &browser] {
        rt.workspaces
            .engine_mut(WorkspaceId::ONE)
            .insert_slot(Slot {
                id: SlotId(u64::from(win.window_id)),
                binding: BindingState::Bound(win.clone()),
            });
    }
    rt.workspaces
        .own_floating(terminal.clone(), WorkspaceId::ONE);
    rt.note_mru_focus(&browser);
    rt.note_mru_focus(&editor);
    rt.backend.inner.focused = Some(terminal.clone());
    rt.backend.inner.frontmost = Some(terminal.app.clone());

    rt.focus_recent(outputs(), &AtomicBool::new(false)).unwrap();
    assert_eq!(rt.backend.inner.focused, Some(browser));
    let mru: Vec<u32> = rt
        .focus
        .mru()
        .entries()
        .map(|entry| entry.window.window_id)
        .collect();
    assert_eq!(mru, vec![30, 20, 10]);
}

#[test]
fn all_unfocusable_candidates_roll_back_mru() {
    let (mut runtime, editor, terminal, browser) = workspace();
    click(&mut runtime, &browser);
    click(&mut runtime, &editor);
    // Unobserved click on terminal before focus_recent runs; every focus attempt fails.
    runtime.backend.focused = Some(terminal.clone());
    runtime.backend.frontmost = Some(terminal.app.clone());
    runtime.backend.focus_outcome = Some(false);
    assert_eq!(history(&runtime), vec![10, 30]);

    let result = act(&mut runtime, WorkerAction::FocusRecent);
    assert!(result.is_err());
    assert_eq!(history(&runtime), vec![10, 30]);
}

#[test]
fn home_pin_with_unreadable_frame_is_skipped_and_onscreen_is_fetched_once() {
    let unreadable_pin = window(40);
    let foreign_pin = window(50);
    let mut backend = backend();
    backend.frames.insert(foreign_pin.clone(), frame(450));
    let mut runtime = runtime(backend);
    seed(&mut runtime);
    runtime
        .workspaces
        .own_floating(unreadable_pin.clone(), WorkspaceId::ONE);
    assert!(runtime.workspaces.pin(unreadable_pin.clone()));
    runtime
        .workspaces
        .own_floating(foreign_pin.clone(), WorkspaceId::new(2).unwrap());
    assert!(runtime.workspaces.pin(foreign_pin.clone()));
    click(&mut runtime, &window(10));
    runtime.note_mru_focus(&foreign_pin);
    runtime.note_mru_focus(&unreadable_pin);
    click(&mut runtime, &window(20));

    runtime.backend.server_frames_calls = 0;
    toggle(&mut runtime);

    assert_eq!(runtime.backend.focused, Some(foreign_pin));
    assert_eq!(runtime.backend.server_frames_calls, 1);
}
