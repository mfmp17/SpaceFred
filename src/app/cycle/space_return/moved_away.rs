//! Saved Space tiles moved to another desktop while their desktop was away,
//! for example dragged in Mission Control onto a desktop other than the one
//! switched to (#932).
//!
//! A saved window that is still open but off screen when its desktop returns
//! settled no longer belongs there: the rest of the saved layout is restored
//! without it, as if it had closed, so the remaining tiles keep their order.
//! Seeing a minority of a saved layout's windows on another desktop instead
//! drops just those windows from the save and keeps the rest for their own
//! desktop's return.

use super::*;

impl DepartedSpaceSnapshot {
    /// The saved windows observed here, when every other saved window is off
    /// screen. `None` without the window server's on-screen list.
    fn moved_away_split(
        &self,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> Option<HashSet<crate::PhysicalWindowId>> {
        let onscreen = onscreen_frames?;
        let present: HashSet<_> = self.windows.intersection(observed_here).cloned().collect();
        let others_off_screen = self
            .windows
            .iter()
            .filter(|window| !present.contains(*window))
            .all(|window| !onscreen.contains_key(&window.window_id));
        others_off_screen.then_some(present)
    }

    /// Keep only `kept` of the saved tiles, dropping the others the way a
    /// closing tile leaves the layout. Leaves the snapshot unchanged and
    /// returns `false` when the trimmed layout is not valid.
    fn retain_saved(
        &mut self,
        kept: &HashSet<crate::PhysicalWindowId>,
        settings: &Settings,
    ) -> bool {
        let Some(engine) = self.engine.clone().retain_windows(kept, settings) else {
            return false;
        };
        let slots: HashSet<_> = engine.slots.iter().map(|(slot, _)| *slot).collect();
        self.windows.retain(|window| kept.contains(window));
        self.minimum_sizes.retain(|window, _| kept.contains(window));
        self.constrained.retain(|window, _| kept.contains(window));
        self.last_focused = self.last_focused.filter(|slot| slots.contains(slot));
        self.engine = engine;
        true
    }

    /// On a settled return that brings back most, but not all, of the saved
    /// windows with nothing new beside them, drop the saved windows still open
    /// on another desktop so the rest restore in their saved order.
    pub(super) fn trim_moved_away(
        &mut self,
        resolved: &ResolvedWorkspace,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
        settings: &Settings,
    ) {
        if !observed_here.is_subset(&self.windows) {
            return;
        }
        let Some(present) = self.moved_away_split(observed_here, onscreen_frames) else {
            return;
        };
        let total = self.windows.len();
        if present.len() == total || present.len() * 2 <= total {
            return;
        }
        if self.retain_saved(&present, settings) {
            log_event!(
                "space slide: workspace {} on {} restoring departed Space layout without {} tile(s) moved to another desktop",
                resolved.workspace,
                resolved.display_id,
                total - present.len()
            );
        }
    }
}

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// On a settled arrival, take out of `matching` each saved layout of which
    /// only a minority of windows showed up here while the rest stay off
    /// screen: those windows moved here from the saved desktop. Keep the
    /// layout saved without them for that desktop's own return.
    pub(super) fn split_moved_here(
        &mut self,
        resolved: &ResolvedWorkspace,
        matching: &mut Vec<DepartedSpaceSnapshot>,
        observed_here: &HashSet<crate::PhysicalWindowId>,
        onscreen_frames: Option<&HashMap<u32, crate::Rect>>,
        settings: &Settings,
    ) {
        let mut index = 0;
        while index < matching.len() {
            let snapshot = &mut matching[index];
            let rest = snapshot
                .moved_away_split(observed_here, onscreen_frames)
                .filter(|present| !present.is_empty() && present.len() * 2 < snapshot.windows.len())
                .map(|present| {
                    snapshot
                        .windows
                        .difference(&present)
                        .cloned()
                        .collect::<HashSet<_>>()
                });
            if let Some(rest) = rest
                && snapshot.retain_saved(&rest, settings)
            {
                log_event!(
                    "space slide: workspace {} on {} kept departed Space layout without tile(s) moved to this desktop",
                    resolved.workspace,
                    resolved.display_id
                );
                let kept = matching.remove(index);
                self.space_transition
                    .departed_layouts
                    .by_target
                    .entry((resolved.workspace, resolved.display_id.clone()))
                    .or_default()
                    .push(kept);
            } else {
                index += 1;
            }
        }
    }
}
