use super::super::*;
use super::INACCESSIBLE_GRACE;

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Whether an Accessibility "gone" for `window` is real: the window
    /// server no longer lists it, its process exited, or Accessibility has
    /// failed to find it for [`INACCESSIBLE_GRACE`] of continuous checks while
    /// a display is awake and the screen is unlocked. Time with every display
    /// asleep (#739) or on the lock screen never counts, and neither does a gap
    /// longer than the grace between two checks: background retiles pause
    /// while the displays sleep, so a grace started during a brief wake must
    /// not run out on the first check after the next one (#961). A parked
    /// window never times out: Accessibility cannot reach a window on another
    /// macOS desktop, and dropping its recovery frame would strand it off
    /// screen (#328), so only the window server or its process may retire it.
    pub(super) fn confirm_gone(&mut self, window: &crate::PhysicalWindowId) -> bool {
        self.confirm_gone_with(window, None)
    }

    pub(super) fn confirm_gone_with(
        &mut self,
        window: &crate::PhysicalWindowId,
        server_frames: Option<&HashMap<u32, crate::Rect>>,
    ) -> bool {
        let missing_from_server = match server_frames {
            Some(frames) if !frames.is_empty() => !frames.contains_key(&window.window_id),
            _ => self.backend.window_server_frame(window).is_none(),
        };
        if missing_from_server || !self.backend.is_process_running(&window.app) {
            self.inaccessible_since.remove(window);
            self.inaccessible_checked.remove(window);
            return true;
        }
        if self.parked.contains_key(window) {
            if !self.inaccessible_since.contains_key(window) {
                log_event!(
                    "keeping recovery for {:?}: Accessibility cannot reach it but the window server lists it (another macOS desktop?); it restores once that desktop is shown",
                    window
                );
                let now = self.backend.now();
                self.inaccessible_since.insert(window.clone(), now);
            }
            return false;
        }
        let now = self.backend.now();
        let since = *self
            .inaccessible_since
            .entry(window.clone())
            .or_insert_with(|| {
                log_event!(
                    "keeping {:?}: Accessibility cannot find it but the window server still lists it",
                    window
                );
                now
            });
        let inaccessible = &self.inaccessible_since;
        self.inaccessible_checked
            .retain(|checked, _| inaccessible.contains_key(checked));
        let last_checked = self.inaccessible_checked.insert(window.clone(), now);
        let unchecked_gap =
            last_checked.is_some_and(|at| now.saturating_duration_since(at) > INACCESSIBLE_GRACE);
        if unchecked_gap || self.backend.displays_asleep() || self.backend.screen_locked() {
            // Asleep or locked, Accessibility misses windows that are still
            // there; a background wake must not run out the grace (#739), nor
            // a grace left over from a brief earlier wake (#961). It restarts
            // once a display is awake and unlocked to recheck.
            self.inaccessible_since.insert(window.clone(), now);
            return false;
        }
        if now.saturating_duration_since(since) < INACCESSIBLE_GRACE {
            return false;
        }
        log_event!(
            "forgetting {:?}: inaccessible for {}s although the window server lists it",
            window,
            INACCESSIBLE_GRACE.as_secs()
        );
        self.inaccessible_since.remove(window);
        self.inaccessible_checked.remove(window);
        true
    }
}
