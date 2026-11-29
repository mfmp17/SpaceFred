//! `[shortcuts]` applied while Spaceman runs, and Settings › Shortcuts and the setup tour holding
//! the hotkeys off. The decisions are the [`InputSupervisor`](crate::input_supervisor)'s.

use crate::shortcuts::Shortcuts;

use super::*;

impl MainThreadAgent {
    /// Keeps the active Option-click event tap installed only while automatic tiling
    /// is running, the setting is on, and Spaceman is not exiting.
    pub(super) fn sync_option_click_guard(&mut self) {
        let want = self.automatic
            && self.input.shortcuts().option_click_keep_visible
            && self.exit_intent.is_none();
        match (want, self.option_click_guard.is_some()) {
            (true, false) => match macos::OptionClickGuard::install() {
                Ok(guard) => self.option_click_guard = Some(guard),
                Err(error) => log_event!("option-click guard unavailable: {error}"),
            },
            (false, true) => {
                self.option_click_guard = None;
            }
            _ => {}
        }
    }

    /// Applies a `[shortcuts]` table read from `config.toml`, on a Settings save or a hand edit.
    /// A table that can't be registered leaves the previous hotkeys working and says why.
    pub fn apply_shortcuts(&mut self, shortcuts: Shortcuts) {
        let upkeep = self.input.set_shortcuts(shortcuts);
        self.sync_option_click_guard();
        self.upkeep(upkeep);
    }

    /// Holds the hotkeys off for this tick, or lets them back: `recording` while Settings ›
    /// Shortcuts records a chord, `practicing` while the setup tour's Try it step has the
    /// keyboard.
    pub fn hold_hotkeys(&mut self, recording: bool, practicing: bool) {
        let upkeep = self.input.hold(Instant::now(), recording, practicing);
        self.upkeep(upkeep);
        // A hold gives ⌘Tab back to macOS too, so the recorder and the tour hear it.
        self.sync_command_tab();
    }

    /// Whether the previous table still runs after the saved one was rejected: tiling is on and
    /// its shortcuts are registered, or only held off for a recording.
    pub(super) fn previous_shortcuts_run(&self) -> bool {
        rejected_table_keeps_previous(
            self.automatic,
            self.input.has_shortcuts(),
            self.is_shortcuts_not_applied_error(),
        )
    }

    pub(super) fn is_shortcuts_not_applied_error(&self) -> bool {
        self.last_error
            .as_deref()
            .is_some_and(|error| error.starts_with(NOT_APPLIED))
    }

    pub(super) fn shortcuts_not_applied(&mut self, error: &str) {
        let message = format!("{NOT_APPLIED}: {error}");
        log_event!("hotkeys: {message}");
        self.last_error = Some(message);
        self.ui_dirty = true;
    }
}

pub(super) const NOT_APPLIED: &str = "Shortcuts not applied";

/// A rejected table leaves the previous one running only while tiling is on and the hotkeys are
/// registered (or held for a recording). A failed rollback or a pause leaves none registered.
fn rejected_table_keeps_previous(automatic: bool, registered: bool, rejected: bool) -> bool {
    automatic && registered && rejected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_rollback_that_kept_its_shortcuts_says_they_still_run() {
        // Reverted: tiling on, the previous table registered, the rejection reported.
        assert!(rejected_table_keeps_previous(true, true, true));
        // The rollback failed too, or tiling was paused after the rejection: the reason stays,
        // but tiling is off and no shortcut is registered.
        assert!(!rejected_table_keeps_previous(false, false, true));
        // Never while tiling is off, whatever is left registered.
        assert!(!rejected_table_keeps_previous(false, true, true));
        // Tiling on but the shortcuts gone.
        assert!(!rejected_table_keeps_previous(true, false, true));
        // Applied: no rejection to report.
        assert!(!rejected_table_keeps_previous(true, true, false));
    }
}
