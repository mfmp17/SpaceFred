//! Float liveness and exited-app sweeps run while freezing cycle affinities.

use super::omission::WindowOwnersCache;
use super::*;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Retires floats belonging to exited apps or resident apps the window server
    /// no longer lists. Apps with an `AppObservation::Complete` entry are known to
    /// be running and are checked per-window by [`Self::sweep_complete_app_floats`],
    /// avoiding a per-app LaunchServices lookup (`Terminated` and `Unavailable`
    /// still probe `is_process_running`).
    pub(super) fn sweep_floating_apps(
        &mut self,
        observation: &crate::NativeObservation,
        server_snapshot: Option<&HashMap<u32, crate::Rect>>,
        onscreen_frames: &mut Option<Option<HashMap<u32, crate::Rect>>>,
    ) {
        if self.workspaces.floating_entries().next().is_none() {
            return;
        }
        let mut complete_apps = HashSet::new();
        let mut observed_apps = HashSet::with_capacity(observation.applications.len());
        for application in &observation.applications {
            observed_apps.insert(application.app_id());
            if let crate::AppObservation::Complete { app, .. } = application {
                complete_apps.insert(&app.id);
            }
        }
        let floating_apps = self
            .workspaces
            .floating_entries()
            .map(|(window, _)| window.app.clone())
            .collect::<HashSet<_>>();
        for app in floating_apps {
            if complete_apps.contains(&app) {
                continue;
            }
            if !self.backend.is_process_running(&app) {
                let windows = self.workspaces.floating_windows_for_app(&app);
                if self.window_server_lists_app_window(&windows) {
                    log_event!(
                        "keeping floating {app:?}: incarnation lookup failed but \
                         the window server still lists its windows"
                    );
                    continue;
                }
                let mut parked = Vec::new();
                for window in windows {
                    log_event!("forget floating {:?}: app exited", window);
                    if self.parked.contains_key(&window) {
                        parked.push(window.clone());
                    }
                    self.retire_floating_window(&window);
                }
                if !parked.is_empty() {
                    self.restore_windows(parked);
                }
            } else if !observed_apps.contains(&app) {
                // Resident apps (1Password, menu-bar utilities) stay running with zero
                // on-screen windows after their last window closes, so `snapshot` stops
                // listing them. A live minimized, hidden, parked, or other-Space float is
                // still listed by `OptionAll`; one the window server dropped is closed.
                for window in self.workspaces.floating_windows_for_app(&app) {
                    if self.parked.contains_key(&window) {
                        if self.parked.summon_destination(&window).is_none() {
                            self.omitted_windows.remove(&window);
                        }
                    } else if let Some(frames) = server_snapshot {
                        if frames.contains_key(&window.window_id) {
                            if self
                                .omitted_windows
                                .get(&window)
                                .is_some_and(Omission::is_off_desktop)
                                || (self.space_slide_just_settled()
                                    && !self.backend.confirms_set_aside(&window)
                                    && self.omitted_float_is_on_another_desktop(
                                        &window,
                                        frames,
                                        onscreen_frames,
                                    ))
                            {
                                // Left on another macOS desktop (#768).
                            } else {
                                self.omitted_windows.remove(&window);
                            }
                        } else {
                            log_event!(
                                "forget floating {:?}: not in window server and not parked",
                                window
                            );
                            self.retire_floating_window(&window);
                        }
                    }
                }
            }
        }
    }

    /// Reconciles owned floating windows of an app whose snapshot is `Complete`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sweep_complete_app_floats(
        &mut self,
        app: &crate::ObservedApplication,
        focused: Option<&crate::PhysicalWindowId>,
        windows: &[crate::ObservedWindow],
        server_snapshot: Option<&HashMap<u32, crate::Rect>>,
        server_frames: &HashMap<u32, crate::Rect>,
        onscreen_frames: &mut Option<Option<HashMap<u32, crate::Rect>>>,
        handoff_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) {
        let floating_windows = self.workspaces.floating_windows_for_app(&app.id);
        for window in floating_windows {
            let pending_summon = self.parked.summon_destination(&window).is_some();
            if windows.iter().any(|observed| observed.id == window)
                || (self.parked.contains_key(&window) && !pending_summon)
            {
                self.omitted_windows.remove(&window);
            } else if server_frames.contains_key(&window.window_id)
                && self.backend.confirms_set_aside(&window)
            {
                // Minimized (⌘M) or its app hidden (⌘H): set aside, not closed. It
                // keeps its float, so restoring it brings it back floating (#699).
                self.note_set_aside_app(&window.app);
                self.omitted_windows.remove(&window);
            } else if self.hand_float_to_incoming_tab(
                &app.bundle_id,
                &window,
                focused,
                windows,
                server_frames,
            ) {
                // The tab group now shows another tab, which keeps the float (#747).
                self.omitted_windows.remove(&window);
            } else if pending_summon {
                // Summon still awaiting window-server confirmation: keep its
                // Scratchpad residency until confirmed or handed off (#765).
                self.omitted_windows.remove(&window);
            } else if self.omitted_float_is_on_another_desktop(
                &window,
                server_frames,
                onscreen_frames,
            ) {
                // Left on the desktop a Space slide left; its omission entry
                // remembers that until the window is observed again (#768).
            } else if self.omitted_float_awaits_incoming_tab(
                &window,
                server_frames,
                handoff_recheck,
                window_owners,
            ) {
                // Ordered out while another tab of its group is still settling (#765).
            } else if server_snapshot.is_some()
                && !self.omitted_float_is_settling(&window, onscreen_frames, handoff_recheck)
            {
                log_event!("forget floating {:?}: not observed and not parked", window);
                let manual_on_screen = matches!(
                    self.workspaces.residency(&window),
                    Some(crate::workspace::Residency::Floating {
                        cause: crate::workspace::FloatCause::Manual,
                        ..
                    })
                ) && onscreen_frames
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_some_and(|frames| frames.contains_key(&window.window_id));
                let pinned = self.workspaces.is_pinned_by_hand(&window);
                self.retire_floating_window(&window);
                if manual_on_screen {
                    self.note_settled_omission(&window, true, pinned);
                }
            }
        }
    }

    /// Hidden workspaces are not reconciled, so an app that quit while its
    /// windows were parked would otherwise keep their tiles until the
    /// workspace was shown again.
    pub(super) fn forget_exited_apps_on_hidden_workspaces(
        &mut self,
        visible: &[ResolvedWorkspace],
    ) {
        let mut running = HashMap::new();
        for workspace in WorkspaceId::all_slots() {
            if visible
                .iter()
                .any(|resolved| resolved.workspace == workspace)
            {
                continue;
            }
            let apps = self
                .workspaces
                .app_instances(workspace)
                .cloned()
                .collect::<HashSet<_>>();
            for app in apps {
                let alive = *running
                    .entry(app.clone())
                    .or_insert_with(|| self.backend.is_process_running(&app));
                if alive {
                    continue;
                }
                let windows = self
                    .workspaces
                    .engine(workspace)
                    .model()
                    .workspace
                    .slots
                    .iter()
                    .filter(|slot| slot.belongs_to(&app))
                    .map(|slot| slot.identity_window().clone())
                    .collect::<Vec<_>>();
                // A failed incarnation lookup is not proof of exit (#735). A window ID
                // belongs to the process that created it and dies with it, so the window
                // server itself (read directly, without asking `NSRunningApplication`)
                // still listing one of these windows under the app's pid means the app
                // is alive.
                if self.window_server_lists_app_window(&windows) {
                    log_event!(
                        "workspace {workspace}: keeping {app:?}: incarnation lookup failed but \
                         the window server still lists its windows"
                    );
                    running.insert(app, true);
                    continue;
                }
                self.note_departure(&app);
                let canvas = self.known_workspace_canvas(workspace);
                self.workspaces
                    .forget_app_with(workspace, &app, self.config.layout(), canvas);
                for window in &windows {
                    self.forget_window(workspace, window);
                }
                self.known_apps[workspace.index()].remove(&app);
                log_event!(
                    "workspace {workspace}: forgot {app:?}: app exited while hidden ({} tile(s))",
                    windows.len()
                );
                let parked = windows
                    .into_iter()
                    .filter(|window| self.parked.contains_key(window))
                    .collect();
                self.restore_windows(parked);
            }
        }
    }

    fn retire_floating_window(&mut self, window: &crate::PhysicalWindowId) {
        self.workspaces.forget_floating(window);
        self.omitted_windows.remove(window);
        self.parked.forget_heals(window);
        self.inaccessible_since.remove(window);
        self.float_frames.remove(window);
    }

    /// Whether the window server lists any of `windows` under its app's pid.
    fn window_server_lists_app_window(&mut self, windows: &[crate::PhysicalWindowId]) -> bool {
        windows
            .iter()
            .any(|window| self.backend.window_server_frame(window).is_some())
    }
}
