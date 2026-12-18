use super::*;

/// Per-cycle memoization of `WorkspaceBackend::window_owners` queries so
/// multiple omitted windows share one WindowServer lookup per window ID.
pub(super) type WindowOwnersCache = HashMap<u32, Option<AppInstanceId>>;

/// One prompt retry while AX and the window server settle, without raising
/// the steady-state observation rate for a minimized or unresponsive app.
const CLOSE_RECHECK: Duration = Duration::from_millis(75);
/// How long an app's one tile, ordered out while another surface of its native tab group is
/// listed at the tile's corner, waits for that tab before an empty AXWindows list may confirm
/// a close: AppKit can order the outgoing tab out before the incoming one is on screen (#707).
const TAB_SWITCH_SETTLE: Duration = Duration::from_millis(300);

pub(in crate::app) struct Omission {
    since: Instant,
    probe: Probe,
    /// An omitted float a Space slide left on a desktop that isn't shown (#768).
    off_desktop: bool,
}

enum Probe {
    First,
    RetryAt(Instant),
    Done,
}

impl Omission {
    pub(in crate::app) fn new(since: Instant) -> Self {
        Self {
            since,
            probe: Probe::First,
            off_desktop: false,
        }
    }

    pub(in crate::app) const fn is_off_desktop(&self) -> bool {
        self.off_desktop
    }

    pub(super) fn is_settling(&self, now: Instant) -> bool {
        now.duration_since(self.since) < OMISSION_SETTLE
    }

    /// Next prompt recheck while an omitted window is still settling, bounded
    /// by the end of `OMISSION_SETTLE` so reflow happens as soon as macOS drops
    /// a closing window from the window server instead of waiting for the 1s
    /// fallback refresh.
    pub(super) fn next_recheck(&self, now: Instant) -> Instant {
        (now + CLOSE_RECHECK).min(self.since + OMISSION_SETTLE)
    }

    fn awaits_incoming_tab(&self, now: Instant) -> bool {
        now.duration_since(self.since) < TAB_SWITCH_SETTLE
    }

    fn next_tab_recheck(&self, now: Instant) -> Instant {
        (now + CLOSE_RECHECK).min(self.since + TAB_SWITCH_SETTLE)
    }

    fn should_probe(&mut self, now: Instant) -> bool {
        match self.probe {
            Probe::First => self.probe = Probe::RetryAt(now + CLOSE_RECHECK),
            Probe::RetryAt(at) if now >= at => self.probe = Probe::Done,
            _ => return false,
        }
        true
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// An owned float that a Complete Accessibility snapshot omitted while the
    /// window server still shows it on screen keeps its workspace until the
    /// omission outlasts [`OMISSION_SETTLE`], like a bound tile does (#179),
    /// and schedules a prompt recheck so a closing float retires once its
    /// animation leaves the screen instead of waiting for an unrelated event.
    /// A failed window-server read proves nothing closed, so it keeps the float
    /// too. `onscreen` caches the window-server read for the rest of the cycle.
    pub(super) fn omitted_float_is_settling(
        &mut self,
        window: &crate::PhysicalWindowId,
        onscreen: &mut Option<Option<HashMap<u32, crate::Rect>>>,
        close_recheck: &mut Option<Instant>,
    ) -> bool {
        let frames = onscreen.get_or_insert_with(|| self.backend.onscreen_window_frames());
        let Some(frames) = frames.as_ref() else {
            return true;
        };
        if !frames.contains_key(&window.window_id) {
            return false;
        }
        let now = self.backend.now();
        let omission = self
            .omitted_windows
            .entry(window.clone())
            .or_insert_with(|| {
                log_event!(
                    "observation omitted floating {:?}: window server shows it on screen; keeping its workspace",
                    window
                );
                Omission::new(now)
            });
        if !omission.is_settling(now) {
            return false;
        }
        let deadline = omission.next_recheck(now);
        *close_recheck = Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
        true
    }

    /// An owned float (or shown Scratchpad window) omitted from its app's
    /// Complete snapshot and ordered out while another surface of its native
    /// tab group sits at its corner waits briefly ([`TAB_SWITCH_SETTLE`]) for
    /// the incoming tab to enter `AXWindows` (#765).
    pub(super) fn omitted_float_awaits_incoming_tab(
        &mut self,
        window: &crate::PhysicalWindowId,
        server_frames: &HashMap<u32, crate::Rect>,
        close_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) -> bool {
        if !server_frames.contains_key(&window.window_id)
            || (self.parked.contains_key(window)
                && self.parked.summon_destination(window).is_none())
            || self.space_slide_just_settled()
        {
            return false;
        }
        let now = self.backend.now();
        if self
            .omitted_windows
            .get(window)
            .is_some_and(|omission| !omission.awaits_incoming_tab(now))
            || !self.has_sibling_tab_surface(window, server_frames, window_owners)
        {
            return false;
        }
        let omission = self
            .omitted_windows
            .entry(window.clone())
            .or_insert_with(|| {
                log_event!(
                    "observation omitted floating {:?}: ordered out beside another tab of its group; keeping its float",
                    window
                );
                Omission::new(now)
            });
        let deadline = omission.next_tab_recheck(now);
        *close_recheck = Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
        true
    }

    /// An owned float a Complete snapshot omits because a macOS Space slide
    /// left it on a desktop that isn't shown: the window server still lists it,
    /// off screen, and the slide settled moments ago. Its app is observed only
    /// because it has another window on the shown desktop (#768). The float
    /// keeps its workspace until it is observed again or the window server
    /// drops it (a real close); a float ordered out with no slide just settled
    /// is not kept. Known gap: a float closed within `SLIDE_ARRIVAL_WINDOW` (2 s)
    /// of a slide by an app that orders closed windows out instead of
    /// destroying them is kept too, until the window server drops it.
    pub(super) fn omitted_float_is_on_another_desktop(
        &mut self,
        window: &crate::PhysicalWindowId,
        server_frames: &HashMap<u32, crate::Rect>,
        onscreen: &mut Option<Option<HashMap<u32, crate::Rect>>>,
    ) -> bool {
        if !server_frames.contains_key(&window.window_id) {
            return false;
        }
        let frames = onscreen.get_or_insert_with(|| self.backend.onscreen_window_frames());
        let Some(frames) = frames.as_ref() else {
            return false;
        };
        if frames.contains_key(&window.window_id) {
            // Back on screen: an omission from here on is a fresh one with its own
            // settle (#179), not the one the slide began.
            if self
                .omitted_windows
                .get(window)
                .is_some_and(|omission| omission.off_desktop)
            {
                self.omitted_windows.remove(window);
            }
            return false;
        }
        if self
            .omitted_windows
            .get(window)
            .is_some_and(|omission| omission.off_desktop)
        {
            return true;
        }
        if !self.space_slide_just_settled() {
            return false;
        }
        log_event!(
            "observation omitted floating {:?}: off screen after a Space slide; keeping its float on the desktop it left",
            window
        );
        let now = self.backend.now();
        self.omitted_windows
            .entry(window.clone())
            .or_insert_with(|| Omission::new(now))
            .off_desktop = true;
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn ordered_out_window_is_settling(
        &mut self,
        workspace: WorkspaceId,
        window: &crate::PhysicalWindowId,
        sibling_visible_without_drag: bool,
        server_frames: &HashMap<u32, crate::Rect>,
        now: Instant,
        close_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) -> bool {
        // A synthesized empty app snapshot retires every slot for that
        // app on this workspace. Limit early confirmation to one bound
        // tile, and leave native tab replacement to its settling policy.
        let slots = &self.workspaces.engine(workspace).model().workspace.slots;
        let mut owned = slots.iter().filter(|slot| slot.belongs_to(&window.app));
        let probe = sibling_visible_without_drag
            && !self.parked.contains_key(window)
            && owned.next().and_then(crate::Slot::bound_window) == Some(window)
            && owned.next().is_none()
            && self
                .bundle_id(&window.app)
                .is_some_and(|bundle| bundle != "com.mitchellh.ghostty");
        let omission = self
            .omitted_windows
            .entry(window.clone())
            .or_insert_with(|| {
                log_event!(
                    "observation omitted {:?}: window server lists it off screen; releasing its slot unless it returns",
                    window
                );
                Omission::new(now)
            });
        if !omission.is_settling(now) {
            return false;
        }
        // ⌘H or ⌘M is not a flaky snapshot; reflow now instead of after the settle.
        if !self.parked.contains_key(window) && self.backend.confirms_set_aside(window) {
            self.note_set_aside_app(&window.app);
            self.released_set_aside_tiles.insert(window.clone());
            return false;
        }
        // Between an AppKit tab leaving the screen and the next arriving, the app has no
        // window on screen and can report an empty AXWindows list, which would confirm a
        // close and give the incoming tab a new tile (#707).
        let awaiting_tab = probe && omission.awaits_incoming_tab(now);
        let tab_deadline = omission.next_tab_recheck(now);
        if awaiting_tab && self.has_sibling_tab_surface(window, server_frames, window_owners) {
            *close_recheck =
                Some(close_recheck.map_or(tab_deadline, |other| other.min(tab_deadline)));
            return true;
        }
        let Some(omission) = self.omitted_windows.get_mut(window) else {
            return true;
        };
        if probe && omission.should_probe(now) && self.backend.confirms_no_windows(&window.app) {
            return false;
        }
        if probe && let Probe::RetryAt(deadline) = omission.probe {
            *close_recheck = Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
        }
        true
    }

    /// A bound window the window server still shows on screen, but which the
    /// app's Accessibility snapshot omitted (including a visible window left
    /// with its center off-display after a display disconnect or shrink), has
    /// not gone anywhere: the snapshot is incomplete for that app. Downgrade
    /// the app to `Unavailable` so reconciliation keeps its slots instead of
    /// retiring one and re-adopting the window as new a cycle later. The
    /// omission is believed once it outlasts [`OMISSION_SETTLE`].
    #[cfg(test)]
    pub(in crate::app) fn guard_omitted_windows(
        &mut self,
        workspace: WorkspaceId,
        observation: &mut crate::NativeObservation,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
        close_recheck: &mut Option<Instant>,
    ) {
        self.guard_omitted_windows_with_cache(
            workspace,
            observation,
            server_frames,
            onscreen_frames,
            close_recheck,
            &mut WindowOwnersCache::new(),
        );
    }

    pub(super) fn guard_omitted_windows_with_cache(
        &mut self,
        workspace: WorkspaceId,
        observation: &mut crate::NativeObservation,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
        close_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) {
        if observation.mouse_down {
            return;
        }
        let bound = self.workspaces.engine(workspace).bound_windows();
        if bound.is_empty() && self.omitted_windows.is_empty() {
            return;
        }
        let observed: HashSet<_> = observation
            .applications
            .iter()
            .flat_map(|app| match app {
                crate::AppObservation::Complete { windows, .. } => windows.as_slice(),
                crate::AppObservation::Unavailable { .. }
                | crate::AppObservation::Terminated { .. } => &[],
            })
            .map(|window| window.id.clone())
            .collect();
        let parked = &self.parked;
        let workspaces = &self.workspaces;
        self.omitted_windows.retain(|window, _| {
            if parked.contains_key(window) && !parked.is_restoring(window) {
                return false;
            }
            match workspaces.workspace_of(window) {
                Some(owner) => owner != workspace || !observed.contains(window),
                // An omitted float's settle is tracked by affinity freezing.
                None => workspaces.floating_workspace_of(window).is_some(),
            }
        });
        let now = self.backend.now();
        let Some(onscreen_frames) = onscreen_frames else {
            // A failed window-server read proves nothing closed: fail open and
            // protect omitted bound tiles still listed by the window server,
            // bounded by `OMISSION_SETTLE` so a permanently failing snapshot
            // does not loop every 75 ms forever.
            for app_observation in &mut observation.applications {
                let crate::AppObservation::Complete { app, .. } = app_observation else {
                    continue;
                };
                let settling = bound
                    .iter()
                    .filter(|window| {
                        window.app == app.id
                            && !observed.contains(*window)
                            && server_frames
                                .is_none_or(|frames| frames.contains_key(&window.window_id))
                    })
                    .filter(|window| {
                        let omission = self
                            .omitted_windows
                            .entry((*window).clone())
                            .or_insert_with(|| Omission::new(now));
                        if omission.is_settling(now) {
                            let deadline = omission.next_recheck(now);
                            *close_recheck =
                                Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
                            true
                        } else {
                            false
                        }
                    })
                    .count();
                if settling > 0 {
                    *app_observation = crate::AppObservation::Unavailable {
                        app: app.id.clone(),
                        error: format!(
                            "on-screen window snapshot unavailable while {settling} bound window(s) omitted"
                        ),
                    };
                }
            }
            return;
        };
        for app_observation in &mut observation.applications {
            let crate::AppObservation::Complete {
                app,
                focused,
                windows,
            } = app_observation
            else {
                continue;
            };
            // The app's focused window is a new one in the snapshot: reconciliation can
            // already tell whether it replaces a tile, so it needs no hold.
            let focus_on_new = focused.as_ref().is_some_and(|focused| {
                !bound.contains(focused) && windows.iter().any(|window| &window.id == focused)
            });
            // Only one of the app's tiles may be missing: a native tab switch replaces one
            // window. Its app may hold other tiles here, such as a second tab group (#749).
            let mut missing = bound
                .iter()
                .filter(|window| window.app == app.id && !observed.contains(*window));
            let lone_missing = missing.next().filter(|_| missing.next().is_none());
            let awaiting_tab = !focus_on_new
                && server_frames.is_some_and(|server_frames| {
                    lone_missing
                        .filter(|window| !onscreen_frames.contains_key(&window.window_id))
                        .is_some_and(|window| {
                            self.ordered_out_tab_awaits_successor(
                                workspace,
                                window,
                                server_frames,
                                now,
                                close_recheck,
                                window_owners,
                            )
                        })
                });
            if awaiting_tab {
                *app_observation = crate::AppObservation::Unavailable {
                    app: app.id.clone(),
                    error: "native tab switch settling".into(),
                };
                continue;
            }
            let mut settled_on_screen = Vec::new();
            let settling = bound
                .iter()
                .filter(|window| window.app == app.id && !observed.contains(*window))
                .filter(|window| onscreen_frames.contains_key(&window.window_id))
                .filter(|window| {
                    let omission = self
                        .omitted_windows
                        .entry((*window).clone())
                        .or_insert_with(|| {
                            log_event!(
                                "observation omitted {:?}: window server shows it on screen; keeping its slot",
                                window
                            );
                            Omission::new(now)
                        });
                    if omission.is_settling(now) {
                        let deadline = omission.next_recheck(now);
                        *close_recheck =
                            Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
                        true
                    } else {
                        settled_on_screen.push((*window).clone());
                        false
                    }
                })
                .count();
            if settling == 0 {
                for window in &settled_on_screen {
                    self.note_settled_omission(window, false, false);
                }
                continue;
            }
            *app_observation = crate::AppObservation::Unavailable {
                app: app.id.clone(),
                error: format!(
                    "accessibility snapshot omitted {settling} on-screen bound window(s)"
                ),
            };
        }
    }

    /// Whether `window`, the one tile of its app on `workspace` missing from a snapshot that
    /// still lists the app, and ordered out, waits briefly for the next tab of its native tab
    /// group: mid-switch, Accessibility can list neither tab while the window server already
    /// shows the incoming one (#719), or focus can pass through the app's other tab group
    /// first (#749), and the tile would otherwise retire before that tab takes it.
    fn ordered_out_tab_awaits_successor(
        &mut self,
        workspace: WorkspaceId,
        window: &crate::PhysicalWindowId,
        server_frames: &HashMap<u32, crate::Rect>,
        now: Instant,
        close_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) -> bool {
        if !server_frames.contains_key(&window.window_id)
            || self.parked.contains_key(window)
            || self.space_slide_just_settled()
        {
            return false;
        }
        if self.workspaces.workspace_of(window) != Some(workspace) {
            return false;
        }
        if self
            .omitted_windows
            .get(window)
            .is_some_and(|omission| !omission.awaits_incoming_tab(now))
            || self.backend.confirms_set_aside(window)
            || !self.has_sibling_tab_surface(window, server_frames, window_owners)
        {
            return false;
        }
        let omission = self
            .omitted_windows
            .entry(window.clone())
            .or_insert_with(|| {
                log_event!(
                    "observation omitted {:?}: ordered out beside another tab of its group; keeping its slot",
                    window
                );
                Omission::new(now)
            });
        let deadline = omission.next_tab_recheck(now);
        *close_recheck = Some(close_recheck.map_or(deadline, |other| other.min(deadline)));
        true
    }

    /// Whether the window server lists another window of `window`'s app, held by no
    /// workspace and not parked, at the omitted tile's top-left corner: the other surface of
    /// its native tab group. AppKit keeps a group's tabs as separate windows at the group's
    /// origin, and a tab not shown since a resize can still have its old size. An older
    /// window the app keeps ordered out at that same corner also counts; it only delays that
    /// close by [`TAB_SWITCH_SETTLE`].
    fn has_sibling_tab_surface(
        &mut self,
        window: &crate::PhysicalWindowId,
        server_frames: &HashMap<u32, crate::Rect>,
        window_owners: &mut WindowOwnersCache,
    ) -> bool {
        let Some(&frame) = server_frames.get(&window.window_id) else {
            return false;
        };
        let tolerance = crate::reconcile::DEFAULT_FRAME_TOLERANCE;
        let nearby: Vec<u32> = server_frames
            .iter()
            .filter(|(id, other)| {
                **id != window.window_id && other.position_approximately_equals(frame, tolerance)
            })
            .map(|(id, _)| *id)
            .collect();
        if nearby.is_empty() {
            return false;
        }
        let missing: HashSet<u32> = nearby
            .iter()
            .copied()
            .filter(|id| !window_owners.contains_key(id))
            .collect();
        if !missing.is_empty() {
            let mut fetched = self.backend.window_owners(&missing);
            for id in missing {
                window_owners.insert(id, fetched.remove(&id));
            }
        }
        nearby.into_iter().any(|window_id| {
            let Some(Some(app)) = window_owners.get(&window_id) else {
                return false;
            };
            if *app != window.app {
                return false;
            }
            let sibling = crate::PhysicalWindowId {
                app: app.clone(),
                window_id,
            };
            self.workspaces.workspace_of_any(&sibling).is_none()
                && !self.parked.contains_key(&sibling)
        })
    }

    /// Apps the snapshot omitted entirely keep their slots while the window
    /// server still lists one of their bound windows. The window server also
    /// lists windows that are ordered out (a closed window its app keeps
    /// alive, a minimized window), and keeping those slots leaves an empty
    /// tile. So while another window of this workspace, or one it is about to
    /// adopt, is observed on screen, meaning the display is not showing
    /// another Space, an ordered-out window keeps its app's slots only until
    /// the omission outlasts [`OMISSION_SETTLE`]. A fresh empty AXWindows list
    /// can confirm a last-window close earlier.
    /// Unresolved replacement candidates keep the plain window-server rule.
    ///
    /// Right after a macOS Space slide, though, an ordered-out window is on the
    /// desktop the slide left. When the snapshot is clean and windows of this
    /// display arrived on screen with the slide, keeping its slot would tile
    /// both desktops' windows together, each at half width, until the
    /// omission settled (#431); it is released at once instead.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apps_with_window_server_evidence(
        &mut self,
        workspace: WorkspaceId,
        observation: &crate::NativeObservation,
        observed: &HashMap<crate::PhysicalWindowId, crate::Rect>,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
        close_recheck: &mut Option<Instant>,
        window_owners: &mut WindowOwnersCache,
    ) -> HashSet<AppInstanceId> {
        let mut apps = HashSet::new();
        let Some(server_frames) = server_frames else {
            return apps;
        };
        let present: HashSet<_> = observation
            .applications
            .iter()
            .map(|app| app.app_id().clone())
            .collect();
        let left_by_slide = onscreen_frames
            .filter(|onscreen| {
                observation
                    .applications
                    .iter()
                    .all(|app| matches!(app, crate::AppObservation::Complete { .. }))
                    && observed
                        .keys()
                        .any(|window| onscreen.contains_key(&window.window_id))
            })
            .filter(|_| {
                self.space_slide_just_settled() || self.has_active_space_return(workspace, None)
            });
        // A window this cycle is about to adopt counts too: after a desktop
        // swipe the arriving desktop's window is often not a tile yet, and
        // keeping the outgoing desktop's slot would tile the two together
        // until the next cycle (#431).
        let mut observed_tiles = observed
            .keys()
            .filter(|window| {
                self.workspaces
                    .workspace_of(window)
                    .is_none_or(|owner| owner == workspace)
            })
            .peekable();
        let onscreen_frames = onscreen_frames.filter(|_| observed_tiles.peek().is_some());
        // The newer CG snapshot must still show a sibling. A Space switch
        // between the AX and CG reads can order out the entire workspace.
        let sibling_on_screen = onscreen_frames
            .is_some_and(|frames| observed_tiles.any(|tile| frames.contains_key(&tile.window_id)));
        let windows: Vec<_> = self
            .workspaces
            .engine(workspace)
            .model()
            .workspace
            .slots
            .iter()
            .flat_map(|slot| match &slot.binding {
                BindingState::Bound(window) => vec![(window.clone(), true)],
                BindingState::Unresolved {
                    previous,
                    candidates,
                    ..
                } => std::iter::once((previous.clone(), true))
                    .chain(candidates.iter().map(|window| (window.clone(), false)))
                    .collect(),
            })
            .filter(|(window, _)| {
                !present.contains(&window.app) && server_frames.contains_key(&window.window_id)
            })
            .collect();
        let now = self.backend.now();
        for (window, settles) in windows {
            if settles
                && !self.parked.contains_key(&window)
                && left_by_slide.is_some_and(|onscreen| !onscreen.contains_key(&window.window_id))
            {
                log_event!(
                    "space slide: releasing {:?}, left on the desktop the slide left",
                    window
                );
                self.omitted_windows.remove(&window);
                continue;
            }
            let Some(onscreen_frames) = onscreen_frames.filter(|_| settles) else {
                // ⌘M or ⌘H sets a window aside even when nothing else on the
                // display is observed, as when it was the workspace's only
                // window; keeping its slot would bring it back on the next
                // switch to this workspace (#496).
                if settles
                    && !self.parked.contains_key(&window)
                    && self.backend.confirms_set_aside(&window)
                {
                    self.note_set_aside_app(&window.app);
                    self.released_set_aside_tiles.insert(window.clone());
                    log_event!(
                        "observation omitted {:?}: minimized or hidden; releasing its slot",
                        window
                    );
                    self.omitted_windows.remove(&window);
                    continue;
                }
                // Off-screen time spent on another Space must not count
                // toward the settle once the display shows this workspace.
                self.omitted_windows.remove(&window);
                apps.insert(window.app);
                continue;
            };
            if onscreen_frames.contains_key(&window.window_id) {
                self.omitted_windows.remove(&window);
                apps.insert(window.app);
                continue;
            }
            if self.ordered_out_window_is_settling(
                workspace,
                &window,
                sibling_on_screen && !observation.mouse_down,
                server_frames,
                now,
                close_recheck,
                window_owners,
            ) {
                apps.insert(window.app);
            }
        }
        apps
    }
}
