//! The menu's Secure Input lines: while some app holds Secure Event Input long enough to pause
//! the shortcuts, which app macOS names, and a way to the Base modifier, since ⌃ and ⌘ chords
//! keep working through it.

use objc2::{MainThreadMarker, rc::Retained, sel};
use objc2_app_kit::NSMenuItem;
use objc2_foundation::NSString;

use super::{CONTROLLER, Target, action_item, plain_item};
use crate::{
    app::Action,
    deep_link::{DeepLinkPane, OpenTarget},
};

/// The status line (disabled) and the Settings › Shortcuts item, both hidden.
pub(super) fn items(target: &Target, marker: MainThreadMarker) -> [Retained<NSMenuItem>; 2] {
    let line = plain_item("", marker);
    line.setEnabled(false);
    let change = action_item(
        "Change Shortcut Modifier…",
        target,
        sel!(openShortcuts:),
        "",
        marker,
    );
    for item in [&line, &change] {
        item.setHidden(true);
    }
    [line, change]
}

pub(super) fn open_shortcuts() -> Action {
    Action::OpenTarget(OpenTarget {
        pane: Some(DeepLinkPane::Shortcuts),
        highlight_lab: None,
        highlight_feature: None,
        diagnostic: None,
    })
}

/// Shows `line` (`Shortcuts paused by 1Password (Secure Input)`) with the way to change the
/// modifier, or hides both for `None`.
pub fn set_secure_input(line: Option<&str>) {
    CONTROLLER.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let [status, change] = &controller.secure_input;
        if let Some(line) = line {
            status.setTitle(&NSString::from_str(line));
        }
        status.setHidden(line.is_none());
        change.setHidden(line.is_none());
        let tip = line.map(NSString::from_str);
        controller.button.setToolTip(tip.as_deref());
    });
}
