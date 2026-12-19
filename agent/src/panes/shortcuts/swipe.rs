//! Workspace trackpad swipe rows in Settings › Shortcuts: the 3-choice `Workspace swipe`
//! picker (`Off` · `3 fingers` · `4 fingers`) and, while enabled, the 3-step `Swipe distance`
//! picker (`Short` · `Normal` · `Long`).

use rune::{El, Tx};
use rune_kit::SegmentedControl;
use spaceman::{
    app::UiAction,
    swipe::{Fingers, SwipeThreshold},
};

use crate::{
    Ui,
    controls::{self, Paint},
    rules::Doc,
};

/// Preset swipe distances offered in Settings › Shortcuts.
pub(super) const SWIPE_PRESETS: [(&str, SwipeThreshold); 3] = [
    ("Short", SwipeThreshold::SHORT),
    ("Normal", SwipeThreshold::NORMAL),
    ("Long", SwipeThreshold::LONG),
];

/// Selected preset index (`0..3`), or `None` when `config.toml` sets another percentage in `3..=40`.
pub(super) fn swipe_preset_index(threshold: SwipeThreshold) -> Option<usize> {
    SWIPE_PRESETS
        .iter()
        .position(|(_, candidate)| *candidate == threshold)
}

/// Subtitle for the `Swipe distance` row: names the preset's percentage or the custom TOML value.
pub(super) fn swipe_distance_description(threshold: SwipeThreshold) -> String {
    let percent = threshold.percent();
    if swipe_preset_index(threshold).is_some() {
        format!("{percent}% of trackpad width")
    } else {
        format!("Custom: {percent}% of trackpad width (config.toml)")
    }
}

pub(super) fn set_swipe_threshold(ui: &mut Ui, threshold: SwipeThreshold) {
    ui.edit(|doc| doc.set_trackpad_swipe_threshold(threshold));
    if ui.error.is_none() {
        ui.send_action(UiAction::SetSwipeThreshold(threshold));
    }
}

/// The three choices for the `Workspace swipe` segmented control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SwipeMode {
    Off,
    Three,
    Four,
}

pub(super) const SWIPE_MODES: [(&str, SwipeMode, &str); 3] = [
    ("Off", SwipeMode::Off, "Swipes stay with macOS"),
    (
        "3 fingers",
        SwipeMode::Three,
        "Swipe left or right to switch workspaces",
    ),
    (
        "4 fingers",
        SwipeMode::Four,
        "Swipe left or right; 3-finger gestures stay with macOS",
    ),
];

impl SwipeMode {
    pub(super) fn of(doc: &Doc) -> Self {
        if !doc.trackpad_swipe() {
            Self::Off
        } else {
            match doc.trackpad_swipe_fingers() {
                Fingers::Three => Self::Three,
                Fingers::Four => Self::Four,
            }
        }
    }

    pub(super) fn index(self) -> usize {
        SWIPE_MODES
            .iter()
            .position(|(_, candidate, _)| *candidate == self)
            .unwrap_or(1)
    }
}

pub(super) fn set_swipe_mode(ui: &mut Ui, mode: SwipeMode) {
    ui.edit(|doc| match mode {
        SwipeMode::Off => {
            doc.set_trackpad_swipe(false);
            doc.clear_legacy_four_finger_swipe();
        }
        SwipeMode::Three => {
            doc.set_trackpad_swipe(true);
            doc.set_trackpad_swipe_fingers(Fingers::Three);
        }
        SwipeMode::Four => {
            doc.set_trackpad_swipe(true);
            doc.set_trackpad_swipe_fingers(Fingers::Four);
        }
    });
    if ui.error.is_none() {
        let action = match mode {
            SwipeMode::Off => None,
            SwipeMode::Three => Some(Fingers::Three),
            SwipeMode::Four => Some(Fingers::Four),
        };
        ui.send_action(UiAction::SetSwipeMode(action));
    }
}

pub(super) fn rows(ui: &Ui, p: Paint) -> Vec<El> {
    let mode = SwipeMode::of(&ui.doc);
    let mut out = vec![swipe_row(p, mode)];
    if mode != SwipeMode::Off {
        out.push(swipe_distance_row(ui, p));
    }
    out
}

/// The workspace swipe's row: `Off` · `3 fingers` · `4 fingers`.
fn swipe_row(p: Paint, mode: SwipeMode) -> El {
    let selected = mode.index();
    let labels = SWIPE_MODES.map(|(label, _, _)| label);
    let picker = SegmentedControl::new(&labels, Some(selected))
        .label("Workspace swipe")
        .fit()
        .on_pick(|ui: &mut Ui, index: usize, _: &mut Tx| {
            if let Some((_, picked, _)) = SWIPE_MODES.get(index) {
                set_swipe_mode(ui, *picked);
            }
        })
        .build(p.k)
        .key("swipe-mode-picker");
    controls::setting_row(
        p,
        "swipe-row",
        "Workspace swipe",
        Some((SWIPE_MODES[selected].2.to_owned(), p.muted())),
        picker,
    )
}

fn swipe_distance_row(ui: &Ui, p: Paint) -> El {
    let threshold = ui.doc.trackpad_swipe_threshold();
    let selected = swipe_preset_index(threshold);
    let labels = SWIPE_PRESETS.map(|(label, _)| label);
    let picker = SegmentedControl::new(&labels, selected)
        .label("Swipe distance")
        .fit()
        .on_pick(|ui: &mut Ui, index: usize, _: &mut Tx| {
            if let Some((_, preset)) = SWIPE_PRESETS.get(index) {
                set_swipe_threshold(ui, *preset);
            }
        })
        .build(p.k)
        .key("swipe-distance-picker");
    controls::setting_row(
        p,
        "swipe-distance-row",
        "Swipe distance",
        Some((swipe_distance_description(threshold), p.muted())),
        picker,
    )
}
