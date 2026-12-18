//! Labs pane: experimental features, each behind its own `[labs]` switch and off by default,
//! grouped by task with zero collisions against top-level pane names. With every switch off
//! Spaceman behaves as if Labs did not exist.

use rune::El;
use spaceman::{app::UiAction, config::LabFeature, shortcuts::Modifiers};

use crate::{Ui, controls, controls::Paint, view::scroll_body};

/// A Lab's row: its switch, its name, and a dynamic outcome description parameterized by the
/// user's current base modifier so chords stay accurate when the modifier changes.
type Lab = (LabFeature, &'static str, fn(Modifiers) -> String);

fn focus_border_copy(_: Modifiers) -> String {
    "Highlights the focused window with a subtle ring".to_owned()
}

fn dim_inactive_copy(_: Modifiers) -> String {
    "Dims displays you aren't typing on".to_owned()
}

fn focus_follows_mouse_copy(_: Modifiers) -> String {
    "Focuses the tile under the pointer without clicking".to_owned()
}

fn window_overlay_copy(modifier: Modifiers) -> String {
    let chord = chord_with_shift(modifier);
    format!("Hold {chord} over a window to move, float, pin, or swap it")
}

fn scratchpad_copy(_: Modifiers) -> String {
    // Scratchpad's Lab chords are fixed at Option+\ and Option+Shift+\ regardless of
    // `[shortcuts] modifier` (`push_scratchpad` in `src/hotkeys.rs`).
    "Stash a window with ⌥⇧\\ and toggle it with ⌥\\".to_owned()
}

fn command_tab_copy(_: Modifiers) -> String {
    "Cycles windows across every workspace, most recent first".to_owned()
}

fn swipe_scrub_copy(_: Modifiers) -> String {
    "Glides across workspaces in the HUD while swiping; switches on lift".to_owned()
}

fn activity_copy(_: Modifiers) -> String {
    "Adds the Activity pane to the sidebar for logs and diagnostics".to_owned()
}

fn chord_with_shift(modifier: Modifiers) -> String {
    Modifiers {
        shift: true,
        ..modifier
    }
    .keycaps()
    .concat()
}

/// The pane's groups, in order: a key, a title, and their Labs.
const GROUPS: [(&str, &str, &[Lab]); 4] = [
    (
        "focus",
        "Focus",
        &[
            (LabFeature::FocusBorder, "Focus border", focus_border_copy),
            (
                LabFeature::DimInactiveDisplays,
                "Dim inactive displays",
                dim_inactive_copy,
            ),
            (
                LabFeature::FocusFollowsMouse,
                "Focus follows mouse",
                focus_follows_mouse_copy,
            ),
        ],
    ),
    (
        "window-tools",
        "Window tools",
        &[
            (
                LabFeature::WindowOverlay,
                "Window overlay",
                window_overlay_copy,
            ),
            (LabFeature::Scratchpad, "Scratchpad", scratchpad_copy),
        ],
    ),
    (
        "switching",
        "Switching",
        &[
            (LabFeature::CommandTab, "⌘Tab switcher", command_tab_copy),
            (
                LabFeature::SwipeScrub,
                "Interactive swipe picker",
                swipe_scrub_copy,
            ),
        ],
    ),
    (
        "diagnostics",
        "Diagnostics",
        &[(LabFeature::Activity, "Activity", activity_copy)],
    ),
];

/// The `spaceman://labs/<slug>` that highlights `feature`'s row, such as `window-overlay`.
pub fn slug(feature: LabFeature) -> String {
    feature.key().replace('_', "-")
}

pub fn pane(ui: &Ui, p: Paint) -> El {
    let focus = ui.highlight_lab.as_deref();
    let modifier = ui.doc.shortcuts().modifier;
    let sections = GROUPS
        .iter()
        .map(|(key, title, labs)| {
            let rows = labs
                .iter()
                .map(|&(feature, name, describe)| {
                    let slug = slug(feature);
                    let row = controls::toggle_row(
                        p,
                        &slug,
                        name,
                        Some((describe(modifier), p.muted())),
                        ui.doc.lab(feature),
                        move |ui| {
                            let on = !ui.doc.lab(feature);
                            ui.edit(|doc| doc.set_lab(feature, on));
                            if ui.error.is_none()
                                && matches!(
                                    feature,
                                    LabFeature::FocusBorder | LabFeature::DimInactiveDisplays
                                )
                            {
                                ui.send_action(UiAction::SetFocusLab(feature, on));
                            }
                        },
                    );
                    controls::highlight(p, row, focus == Some(slug.as_str()))
                })
                .collect();
            controls::section(p, key, title, rows)
        })
        .collect();
    scroll_body("labs-body", controls::page("sections", sections))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lab_has_one_row_and_dynamic_modifiers() {
        for feature in LabFeature::ALL {
            let rows = GROUPS
                .iter()
                .flat_map(|(_, _, labs)| labs.iter())
                .filter(|(listed, _, _)| *listed == feature)
                .count();
            assert_eq!(rows, 1, "{}", feature.key());
        }
        assert_eq!(slug(LabFeature::FocusBorder), "focus-border");
        assert_eq!(
            slug(LabFeature::DimInactiveDisplays),
            "dim-inactive-displays"
        );
        assert_eq!(slug(LabFeature::FocusFollowsMouse), "focus-follows-mouse");
        assert_eq!(slug(LabFeature::WindowOverlay), "window-overlay");
        assert_eq!(slug(LabFeature::CommandTab), "command-tab");

        // Dynamic modifier copy follows Control-Option instead of hard-coding Option.
        let ctrl_opt = Modifiers {
            control: true,
            option: true,
            shift: false,
            command: false,
        };
        assert!(window_overlay_copy(ctrl_opt).contains("⌃⌥⇧"));
        // Scratchpad chords stay fixed at Option+\ / Option+Shift+\ under any base modifier.
        assert!(scratchpad_copy(ctrl_opt).contains("⌥⇧\\"));
        assert!(scratchpad_copy(ctrl_opt).contains("⌥\\"));

        // No group title reuses a top-level Settings pane name.
        for (_, title, _) in GROUPS {
            assert!(
                !crate::Pane::ALL.iter().any(|pane| pane.title() == title),
                "Labs group {title:?} must not reuse a pane name"
            );
        }
    }
}
