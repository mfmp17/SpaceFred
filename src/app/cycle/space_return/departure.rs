//! Capturing and committing the tiled layout of a macOS Space as it leaves the
//! screen (#826, #845, #848, #850, #851, #857).

use super::*;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Snapshot `resolved`'s settled tiles right before a macOS Space slide
    /// releases them onto the desktop just left.
    pub(in crate::app::cycle) fn capture_departing_space(
        &mut self,
        resolved: &ResolvedWorkspace,
        scoped_observation: &crate::NativeObservation,
        settings: &Settings,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> Option<PendingSpaceDeparture> {
        let slide_settled = self.space_slide_just_settled();
        let active_return =
            self.has_active_space_return(resolved.workspace, Some(&resolved.display_id));
        if scoped_observation.mouse_down || (!slide_settled && !active_return) {
            return None;
        }
        let (server_frames, onscreen_frames) = (server_frames?, onscreen_frames?);
        let key = (resolved.workspace, resolved.display_id.clone());
        let provisional = self
            .space_transition
            .departed_layouts
            .provisional
            .remove(&key);
        let observed_here = complete_windows(scoped_observation);
        if slide_settled
            && let Some(departure) = self.capture_settled_departure(
                resolved,
                scoped_observation,
                settings,
                &observed_here,
                (server_frames, onscreen_frames),
                provisional.is_none(),
            )
        {
            return Some(departure);
        }
        // A mid-swipe cycle tiled the returning windows beside these tiles
        // (or retired them early) before the hold started, so the engine no
        // longer holds the departing layout alone; commit the one saved right
        // before that cycle (#845).
        let snapshot = provisional?;
        let now = self.backend.now();
        if now >= snapshot.saved_at + PROVISIONAL_FRESH {
            return None;
        }
        if !snapshot.windows.iter().all(|window| {
            eligible_for_workspace(&self.workspaces, window, resolved.workspace)
                && !self.parked.contains_key(window)
        }) {
            return None;
        }
        if snapshot.windows.iter().all(|window| {
            self.departed_off_screen(
                window,
                scoped_observation,
                &observed_here,
                server_frames,
                onscreen_frames,
            )
        }) {
            log_event!(
                "space slide: workspace {} on {} saved departing layout from before a mid-swipe cycle",
                resolved.workspace,
                resolved.display_id
            );
            return Some(PendingSpaceDeparture {
                workspace: resolved.workspace,
                display_id: resolved.display_id.clone(),
                snapshot,
                from_provisional: true,
            });
        }
        // Another mid-swipe cycle still sees the departing tiles; the engine
        // is already mixed, so this save cannot be redone. Keep it while those
        // tiles stay bound (or already departed off screen) and fresh for the
        // pass that sees them leave (#848).
        let bound: HashSet<_> = self
            .workspaces
            .engine(resolved.workspace)
            .bound_windows()
            .into_iter()
            .collect();
        if !snapshot.windows.is_disjoint(&bound)
            && snapshot.windows.iter().all(|window| {
                bound.contains(window)
                    || self.departed_off_screen(
                        window,
                        scoped_observation,
                        &observed_here,
                        server_frames,
                        onscreen_frames,
                    )
            })
        {
            self.space_transition
                .departed_layouts
                .provisional
                .insert(key, snapshot);
        }
        None
    }

    /// Whether `window`, a tile of the desktop just left, is now off screen on
    /// it: alive, unobserved, known to the window server but not on screen,
    /// and neither parked, set aside, nor in native fullscreen.
    fn departed_off_screen(
        &mut self,
        window: &crate::PhysicalWindowId,
        scoped_observation: &crate::NativeObservation,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        server_frames: &HashMap<u32, crate::Rect>,
        onscreen_frames: &HashMap<u32, crate::Rect>,
    ) -> bool {
        let app_unavailable = scoped_observation.applications.iter().any(|app| {
            matches!(app, crate::AppObservation::Unavailable { app, .. } if *app == window.app)
        });
        !(app_unavailable
            || observed_here.contains(window)
            || !server_frames.contains_key(&window.window_id)
            || onscreen_frames.contains_key(&window.window_id)
            || self.parked.contains_key(window)
            || self.backend.confirms_set_aside(window)
            || self.backend.confirms_native_fullscreen(window)
            || !self.backend.is_process_running(&window.app))
    }

    /// Snapshot the settled tiles when every one of them left with the
    /// departing desktop. With `allow_moved_out`, tiles already shown on the
    /// arriving desktop (moved there in Mission Control before the departing
    /// desktop retiled) are left out of the save as if they had closed, so the
    /// rest keep their order on return (#887).
    /// Whether `(workspace, display_id)` still holds a live, non-expired
    /// un-restored deferred Space-return snapshot whose windows intersect
    /// `slots`, so an aborted return must not overwrite the full saved layout
    /// with a partial or scrambled one.
    fn has_active_deferred_return(
        &self,
        workspace: WorkspaceId,
        display_id: &str,
        slots: &[(crate::SlotId, crate::PhysicalWindowId)],
    ) -> bool {
        let now = self.backend.now();
        self.space_transition
            .departed_layouts
            .by_target
            .iter()
            .any(|((ws, disp), snapshots)| {
                *ws == workspace
                    && disp == display_id
                    && snapshots.iter().any(|existing| {
                        (existing.is_deferred_return_active(now)
                            || existing.preserve_against_departure)
                            && slots
                                .iter()
                                .any(|(_, window)| existing.claims_bound(window))
                    })
            })
    }

    fn capture_settled_departure(
        &mut self,
        resolved: &ResolvedWorkspace,
        scoped_observation: &crate::NativeObservation,
        settings: &Settings,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        (server_frames, onscreen_frames): (&HashMap<u32, crate::Rect>, &HashMap<u32, crate::Rect>),
        allow_moved_out: bool,
    ) -> Option<PendingSpaceDeparture> {
        let workspace = resolved.workspace;
        let engine = self.workspaces.engine(workspace).space_snapshot()?;
        if self.has_active_deferred_return(workspace, &resolved.display_id, &engine.slots) {
            return None;
        }
        let mut kept = HashSet::new();
        let mut moved_out = 0usize;
        for (_, window) in &engine.slots {
            if self.departed_off_screen(
                window,
                scoped_observation,
                observed_here,
                server_frames,
                onscreen_frames,
            ) {
                kept.insert(window.clone());
            } else if allow_moved_out
                && self.moved_to_arriving_space(resolved, window, observed_here, onscreen_frames)
            {
                moved_out += 1;
            } else {
                return None;
            }
        }
        let engine = if moved_out == 0 {
            engine
        } else {
            if kept.is_empty() {
                return None;
            }
            log_event!(
                "space slide: workspace {workspace} on {} saved departing layout without {moved_out} tile(s) moved to the arriving desktop",
                resolved.display_id
            );
            engine.retain_windows(&kept, settings)?
        };
        Some(PendingSpaceDeparture {
            workspace,
            display_id: resolved.display_id.clone(),
            snapshot: self.departure_snapshot(workspace, engine, settings),
            from_provisional: false,
        })
    }

    /// Whether `window`, a settled tile of the desktop just left, is instead
    /// on screen on the arriving desktop, and is not one of that desktop's own
    /// saved windows returning (#887).
    fn moved_to_arriving_space(
        &mut self,
        resolved: &ResolvedWorkspace,
        window: &crate::PhysicalWindowId,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        onscreen_frames: &HashMap<u32, crate::Rect>,
    ) -> bool {
        let key = (resolved.workspace, resolved.display_id.clone());
        let returning = self
            .space_transition
            .departed_layouts
            .by_target
            .get(&key)
            .is_some_and(|snapshots| {
                snapshots
                    .iter()
                    .any(|snapshot| snapshot.claims_bound(window))
            });
        observed_here.contains(window)
            && onscreen_frames.contains_key(&window.window_id)
            && !returning
            && !self.parked.contains_key(window)
            && !self.backend.confirms_set_aside(window)
            && !self.backend.confirms_native_fullscreen(window)
    }

    fn departure_snapshot(
        &self,
        workspace: WorkspaceId,
        engine: EngineSpaceSnapshot,
        settings: &Settings,
    ) -> DepartedSpaceSnapshot {
        let windows: HashSet<_> = engine
            .slots
            .iter()
            .map(|(_, window)| window.clone())
            .collect();
        let minimum_sizes = windows
            .iter()
            .filter_map(|window| {
                self.minimum_sizes
                    .get(window)
                    .copied()
                    .map(|min| (window.clone(), min))
            })
            .collect();
        let constrained_table = &self.frame_state[workspace.index()].constrained;
        let constrained = windows
            .iter()
            .filter_map(|window| {
                constrained_table
                    .get(window)
                    .copied()
                    .map(|pair| (window.clone(), pair))
            })
            .collect();
        DepartedSpaceSnapshot {
            windows,
            engine,
            deck: self.workspaces.deck(workspace),
            last_focused: self.workspaces.last_focused_tile(workspace),
            spacing: settings.spacing,
            minimum_sizes,
            constrained,
            saved_at: self.backend.now(),
            awaiting_report_since: None,
            return_seen_at: None,
            pre_settled_extras: HashSet::new(),
            preserve_against_departure: false,
        }
    }

    /// Save the departing tiles' layout before this mid-swipe cycle tiles the
    /// returning windows beside them, if the engine still holds only those
    /// tiles; a later mid-swipe cycle sees them already mixed and keeps the
    /// first save (#845).
    pub(super) fn save_provisional_departure(
        &mut self,
        resolved: &ResolvedWorkspace,
        returning: &[DepartedSpaceSnapshot],
        settings: &Settings,
    ) {
        let workspace = resolved.workspace;
        let Some(engine) = self.workspaces.engine(workspace).space_snapshot() else {
            return;
        };
        if self.has_active_deferred_return(workspace, &resolved.display_id, &engine.slots) {
            return;
        }
        let departing_only = engine.slots.iter().all(|(_, window)| {
            !self.parked.contains_key(window)
                && !returning
                    .iter()
                    .any(|snapshot| snapshot.claims_bound(window))
        });
        if !departing_only {
            return;
        }
        let snapshot = self.departure_snapshot(workspace, engine, settings);
        self.space_transition
            .departed_layouts
            .provisional
            .insert((workspace, resolved.display_id.clone()), snapshot);
    }

    /// Save the departing tiles' layout before this cycle tiles windows beside
    /// them that a Space slide is bringing on screen, when the arriving
    /// desktop has no saved layout of its own to trigger the save in
    /// `try_restore_departed_space` (#857). Arrivals must be untracked windows
    /// the window server last saw off screen; a save from a few moments ago
    /// that the engine has only grown past since is kept, as #848 requires.
    pub(super) fn save_departure_before_arrivals(
        &mut self,
        resolved: &ResolvedWorkspace,
        scoped_observation: &crate::NativeObservation,
        settings: &Settings,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
    ) {
        let Some(onscreen_frames) = onscreen_frames else {
            return;
        };
        if scoped_observation.mouse_down {
            return;
        }
        let workspace = resolved.workspace;
        let bound: HashSet<_> = self
            .workspaces
            .engine(workspace)
            .bound_windows()
            .into_iter()
            .collect();
        if bound.is_empty() {
            return;
        }
        let scratchpad = self.workspaces.scratchpad();
        let mut arrivals = complete_windows(scoped_observation)
            .into_iter()
            .filter(|window| !bound.contains(window))
            .peekable();
        if arrivals.peek().is_none() {
            return;
        }
        let from_other_space = arrivals.all(|window| {
            self.settled_offscreen(window.window_id)
                && onscreen_frames.contains_key(&window.window_id)
                && !self.parked.contains_key(&window)
                && !scratchpad.contains(&window)
                && self.workspaces.workspace_of_any(&window).is_none()
        });
        if !from_other_space {
            return;
        }
        let key = (workspace, resolved.display_id.clone());
        let now = self.backend.now();
        if self
            .space_transition
            .departed_layouts
            .provisional
            .get(&key)
            .is_some_and(|saved| {
                now < saved.saved_at + PROVISIONAL_FRESH && saved.windows.is_subset(&bound)
            })
        {
            return;
        }
        self.save_provisional_departure(resolved, &[], settings);
    }

    /// Whether every tile of `workspace` outside the `returning` layouts is
    /// neither observed nor on screen.
    pub(super) fn departing_tiles_left(
        &self,
        workspace: WorkspaceId,
        returning: &[DepartedSpaceSnapshot],
        observed_here: &HashSet<crate::PhysicalWindowId>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> bool {
        let Some(onscreen_frames) = onscreen_frames else {
            return false;
        };
        self.workspaces
            .engine(workspace)
            .bound_windows()
            .iter()
            .filter(|window| {
                !returning
                    .iter()
                    .any(|snapshot| snapshot.claims_bound(window))
            })
            .all(|window| {
                !observed_here.contains(window) && !onscreen_frames.contains_key(&window.window_id)
            })
    }

    pub(in crate::app::cycle) fn commit_departing_space(
        &mut self,
        departing: Option<PendingSpaceDeparture>,
    ) {
        let Some(PendingSpaceDeparture {
            workspace,
            display_id,
            snapshot,
            from_provisional,
        }) = departing
        else {
            return;
        };
        let bound_now: HashSet<_> = self
            .workspaces
            .engine(workspace)
            .bound_windows()
            .into_iter()
            .collect();
        if !snapshot.windows.is_disjoint(&bound_now) {
            if from_provisional && self.backend.now() < snapshot.saved_at + PROVISIONAL_FRESH {
                self.space_transition
                    .departed_layouts
                    .provisional
                    .entry((workspace, display_id))
                    .or_insert(snapshot);
            }
            return;
        }
        if self.has_active_deferred_return(workspace, &display_id, &snapshot.engine.slots) {
            return;
        }
        self.space_transition
            .departed_layouts
            .remove_intersecting(None, &snapshot.windows);
        let snapshots = self
            .space_transition
            .departed_layouts
            .by_target
            .entry((workspace, display_id))
            .or_default();
        snapshots.push(snapshot);
        if snapshots.len() > MAX_DEPARTED_SPACES_PER_KEY {
            snapshots.remove(0);
        }
    }
}
