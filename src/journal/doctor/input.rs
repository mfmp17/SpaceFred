//! The Input & Shortcuts section of `spaceman doctor`: Secure Input episodes, the ⌥ presses
//! they swallowed, and keyboard tap shutdowns, plus the live state where `doctor` runs.

use super::{SecureInputState, Summary, TapDisabledReason, human_duration, top_bundles};

/// What `doctor` reads live, outside the journal.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LiveInput {
    /// `off`, or `active (pid 8570, OpenCode)`.
    pub secure_input: String,
    /// Whether `[shortcuts] modifier` holds ⌘ or ⌃, so the built-in shortcuts keep working
    /// during Secure Input; `None` when the config could not be read.
    pub modifier_immune: Option<bool>,
    /// `[shortcuts]` bindings that pause during Secure Input.
    pub paused_bindings: usize,
    /// Spaceman's hold on the Dock's `⌘Tab` (`[labs] command_tab`): `off`, or
    /// `active (watchdog pid 9102)`.
    pub command_tab: String,
}

/// The name a journaled Secure Input line counts under.
fn app_label(app: Option<&str>) -> String {
    app.unwrap_or("unreported").to_owned()
}

/// Counts one `SecureInput` line: `(t, state, app, duration_ms)`. `since` is when the open
/// episode began, if one is open.
pub(super) fn count_secure_input(
    summary: &mut Summary<'_>,
    since: &mut Option<u64>,
    (t, state, app, duration_ms): (u64, SecureInputState, Option<&str>, Option<u64>),
) {
    match state {
        SecureInputState::Blocked => {
            *summary
                .secure_input_blocked
                .entry(app_label(app))
                .or_default() += 1;
        }
        SecureInputState::Begin => {
            let held = &mut summary.secure_input_held;
            held.count += 1;
            *held.bundles.entry(app_label(app)).or_default() += 1;
            *since = Some(t.saturating_sub(duration_ms.unwrap_or_default()));
        }
        SecureInputState::End => {
            if since.take().is_some() {
                let held = &mut summary.secure_input_held;
                let duration = duration_ms.unwrap_or_default();
                held.total_ms += duration;
                held.longest_ms = held.longest_ms.max(duration);
            }
        }
    }
}

/// Appends the section when `live` is known or the journal recorded anything for it.
pub(super) fn append_section(out: &mut String, summary: &Summary<'_>, live: Option<&LiveInput>) {
    let blocked: usize = summary.secure_input_blocked.values().sum();
    let held = &summary.secure_input_held;
    let taps = |reason| {
        summary
            .tap_disabled
            .get(&reason)
            .copied()
            .unwrap_or_default()
    };
    let recorded = blocked > 0 || held.count > 0 || !summary.tap_disabled.is_empty();
    if live.is_none() && !recorded {
        return;
    }
    out.push_str("\nInput & Shortcuts:\n");
    if let Some(live) = live {
        out.push_str(&format!("  secure_input: {}\n", live.secure_input));
        match live.modifier_immune {
            Some(true) => out.push_str(
                "  modifier_secure_input_immune: true (built-in shortcuts hold ⌃ or ⌘ and keep working during password entry)\n",
            ),
            Some(false) => out.push_str(
                "  modifier_secure_input_immune: false (⌥ shortcuts pause while any app holds Secure Input; ctrl+alt, cmd+alt or ctrl+alt+cmd keep working)\n",
            ),
            None => out.push_str("  modifier_secure_input_immune: unknown (config unreadable)\n"),
        }
        if !live.command_tab.is_empty() {
            out.push_str(&format!(
                "  symbolic_cmd_tab_override: {}\n",
                live.command_tab
            ));
        }
        if live.paused_bindings > 0 {
            out.push_str(&format!(
                "  bindings_paused_by_secure_input: {} (no ⌃ or ⌘ in their chord)\n",
                live.paused_bindings
            ));
        }
    }
    out.push_str(&format!("  secure_input_blocked: {blocked}"));
    if blocked > 0 {
        out.push_str(&format!(
            " ({})",
            top_bundles(
                summary
                    .secure_input_blocked
                    .iter()
                    .map(|(app, count)| (app.as_str(), *count))
            )
        ));
    }
    out.push('\n');
    if held.count > 0 {
        out.push_str(&format!(
            "  secure_input_held: {}x 1.5s or longer, longest {}{} ({})\n",
            held.count,
            human_duration(held.longest_ms),
            if held.open > 0 { ", still held" } else { "" },
            top_bundles(
                held.bundles
                    .iter()
                    .map(|(app, count)| (app.as_str(), *count))
            )
        ));
    }
    out.push_str(&format!(
        "  {}: {}\n",
        TapDisabledReason::Timeout.label(),
        taps(TapDisabledReason::Timeout)
    ));
    let by_input = taps(TapDisabledReason::UserInput);
    if by_input > 0 {
        out.push_str(&format!(
            "  {}: {by_input}\n",
            TapDisabledReason::UserInput.label()
        ));
    }
    if blocked > 0 || held.count > 0 {
        out.push_str(
            "  macOS may name the frontmost app or loginwindow when a background app holds it; locking and unlocking the screen clears a stuck hold\n",
        );
    }
}
