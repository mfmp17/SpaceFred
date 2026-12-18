//! Workspace rows in the status menu: a section per display, a check on each display's visible
//! workspace, the icons of the apps on it (or a muted "Empty" hint when empty), and its shortcut
//! (Control+number, or Option+letter). Choosing a row switches to it.

use objc2::{AnyThread, MainThreadMarker, rc::Retained, runtime::AnyObject, sel};
use objc2_app_kit::{
    NSAttachmentAttributeName, NSColor, NSControlStateValueOn, NSEventModifierFlags, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSMenuItem, NSRunningApplication,
    NSTextAttachment,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSMutableAttributedString, NSPoint, NSRect, NSSize, NSString,
};

use super::Target;
use crate::WorkspaceId;

/// Workspaces shown for one display, in the order the menu lists them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DisplayWorkspaces {
    pub(crate) display: String,
    /// Whether numbered workspace rows in this section bind their Option key equivalents.
    /// Always `true` with shared numbered workspaces; under `per_display_workspaces`, only
    /// the focused display's section binds them.
    pub(crate) bind_number_shortcuts: bool,
    pub(crate) workspaces: Vec<MenuWorkspace>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MenuWorkspace {
    pub(crate) workspace: WorkspaceId,
    pub(crate) current: bool,
    /// Process IDs of the apps with windows on the workspace, in tile order, without repeats.
    pub(crate) apps: Vec<i32>,
}

const ICON_SIZE: f64 = 16.0;
const MAX_ICONS: usize = 6;

/// Menu items for `displays`, ending in a separator; empty when there is nothing to list.
pub(super) fn items(
    displays: &[DisplayWorkspaces],
    target: &Target,
    marker: MainThreadMarker,
) -> Vec<Retained<NSMenuItem>> {
    let mut items = Vec::new();
    let headed = displays.len() > 1;
    for display in displays {
        if headed {
            items.push(NSMenuItem::sectionHeaderWithTitle(
                &NSString::from_str(&display.display),
                marker,
            ));
        }
        items.extend(display.workspaces.iter().map(|workspace| {
            let key = row_key_equivalent(workspace.workspace, display.bind_number_shortcuts);
            item(workspace, &key, target, marker)
        }));
    }
    if !items.is_empty() {
        items.push(NSMenuItem::separatorItem(marker));
    }
    items
}

/// Option key equivalent for a menu row: numbered workspaces bind only when their display section
/// owns the number shortcuts, while global named workspaces (`A`–`Z`) always keep theirs.
fn row_key_equivalent(workspace: WorkspaceId, bind_number_shortcuts: bool) -> String {
    if workspace.number().is_some() && !bind_number_shortcuts {
        String::new()
    } else {
        key_equivalent(workspace)
    }
}

fn item(
    workspace: &MenuWorkspace,
    key: &str,
    target: &Target,
    marker: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let label = workspace.workspace.to_string();
    let item = super::action_item(&label, target, sel!(switchWorkspace:), key, marker);
    if !key.is_empty() {
        // Numbered spaces use Control; named workspaces stay on Option.
        let modifiers = if workspace.workspace.number().is_some() {
            NSEventModifierFlags::Control
        } else {
            NSEventModifierFlags::Option
        };
        item.setKeyEquivalentModifierMask(modifiers);
    }
    item.setTag(isize::try_from(workspace.workspace.index()).unwrap_or_default());
    if workspace.current {
        item.setState(NSControlStateValueOn);
    }
    let apps = workspace
        .apps
        .iter()
        .filter_map(|pid| NSRunningApplication::runningApplicationWithProcessIdentifier(*pid))
        .collect::<Vec<_>>();
    let icons = apps
        .iter()
        .filter_map(|app| app.icon())
        .take(MAX_ICONS)
        .collect::<Vec<_>>();
    match row_title_kind(apps.len(), icons.len()) {
        RowTitleKind::Empty => item.setAttributedTitle(Some(&title_empty(&label))),
        RowTitleKind::Icons => item.setAttributedTitle(Some(&title_with_icons(&label, &icons))),
        RowTitleKind::Plain => {}
    }
    let names = apps
        .iter()
        .filter_map(|app| app.localizedName().map(|name| name.to_string()))
        .collect::<Vec<_>>();
    if !names.is_empty() {
        item.setToolTip(Some(&NSString::from_str(&names.join(", "))));
    }
    item
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RowTitleKind {
    Empty,
    Icons,
    Plain,
}

/// Chooses the row's attributed title from the *live* apps still running on the workspace,
/// falling back to `Empty` when every PID in `workspace.apps` has already exited.
const fn row_title_kind(live_apps: usize, icon_count: usize) -> RowTitleKind {
    if live_apps == 0 {
        RowTitleKind::Empty
    } else if icon_count > 0 {
        RowTitleKind::Icons
    } else {
        RowTitleKind::Plain
    }
}

/// The key that switches to `workspace`: Control plus this key for a number, Option plus
/// this key for a named workspace.
pub(crate) fn key_equivalent(workspace: WorkspaceId) -> String {
    match (workspace.number(), workspace.letter()) {
        (Some(number), _) => (number % 10).to_string(),
        (None, Some(letter)) => letter.to_ascii_lowercase().to_string(),
        (None, None) => String::new(),
    }
}

/// The character AppKit draws a text attachment in place of (`NSAttachmentCharacter`).
const OBJECT_REPLACEMENT: &str = "\u{fffc}";

/// `label` in the menu font followed by a muted "Empty" hint aligned with app icon columns.
fn title_empty(label: &str) -> Retained<NSAttributedString> {
    let font = NSFont::menuFontOfSize(0.0);
    let muted = NSColor::secondaryLabelColor();
    // SAFETY: `NSFontAttributeName` and `NSForegroundColorAttributeName` are immutable AppKit constants.
    let (font_key, color_key) = unsafe { (NSFontAttributeName, NSForegroundColorAttributeName) };
    let label_attributes =
        NSDictionary::<NSString, AnyObject>::from_slices(&[font_key], &[font.as_ref()]);
    let empty_attributes = NSDictionary::<NSString, AnyObject>::from_slices(
        &[font_key, color_key],
        &[font.as_ref(), muted.as_ref()],
    );
    // SAFETY: the dictionaries map `NSFontAttributeName` to an `NSFont` and
    // `NSForegroundColorAttributeName` to an `NSColor`, as AppKit expects.
    let title = unsafe {
        NSMutableAttributedString::initWithString_attributes(
            NSMutableAttributedString::alloc(),
            &NSString::from_str(&format!("{label}   ")),
            Some(&label_attributes),
        )
    };
    // SAFETY: as above.
    let empty = unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str("Empty"),
            Some(&empty_attributes),
        )
    };
    title.appendAttributedString(&empty);
    title.into_super()
}

/// `label` in the menu font followed by `icons`, centred on its cap height.
fn title_with_icons(label: &str, icons: &[Retained<NSImage>]) -> Retained<NSAttributedString> {
    let font = NSFont::menuFontOfSize(0.0);
    // SAFETY: `NSFontAttributeName` is an immutable AppKit constant.
    let key = unsafe { NSFontAttributeName };
    let attributes = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[font.as_ref()]);
    // SAFETY: the dictionary maps `NSFontAttributeName` to an `NSFont`, as AppKit expects.
    let title = unsafe {
        NSMutableAttributedString::initWithString_attributes(
            NSMutableAttributedString::alloc(),
            &NSString::from_str(&format!("{label}   ")),
            Some(&attributes),
        )
    };
    let y = (font.capHeight() - ICON_SIZE) / 2.0;
    for (index, icon) in icons.iter().enumerate() {
        if index > 0 {
            // SAFETY: as above.
            let gap = unsafe {
                NSAttributedString::initWithString_attributes(
                    NSAttributedString::alloc(),
                    &NSString::from_str("\u{2009}"),
                    Some(&attributes),
                )
            };
            title.appendAttributedString(&gap);
        }
        let attachment = NSTextAttachment::new();
        attachment.setImage(Some(icon));
        attachment.setBounds(NSRect::new(
            NSPoint::new(0.0, y),
            NSSize::new(ICON_SIZE, ICON_SIZE),
        ));
        // Built by hand: `+attributedStringWithAttachment:attributes:` only exists on macOS 15+,
        // and the app supports macOS 14. An attachment is the object-replacement character
        // carrying `NSAttachmentAttributeName`, here alongside the menu font.
        // SAFETY: `NSAttachmentAttributeName` is an immutable AppKit constant.
        let attachment_key = unsafe { NSAttachmentAttributeName };
        let icon_attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[key, attachment_key],
            &[font.as_ref(), attachment.as_ref()],
        );
        // SAFETY: the dictionary maps `NSFontAttributeName` to an `NSFont` and
        // `NSAttachmentAttributeName` to an `NSTextAttachment`, as AppKit expects.
        let icon = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(OBJECT_REPLACEMENT),
                Some(&icon_attributes),
            )
        };
        title.appendAttributedString(&icon);
    }
    title.into_super()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_title_matches_icon_spacing_with_muted_hint() {
        let title = title_empty("2");
        assert_eq!(title.string().to_string(), "2   Empty");
    }

    #[test]
    fn key_equivalents_match_the_global_shortcuts() {
        assert_eq!(key_equivalent(WorkspaceId::ONE), "1");
        assert_eq!(key_equivalent(WorkspaceId::new(10).unwrap()), "0");
        assert_eq!(key_equivalent(WorkspaceId::named('D').unwrap()), "d");
    }

    #[test]
    fn row_key_equivalents_gate_numbers_on_section_flag_and_keep_named() {
        let ten = WorkspaceId::new(10).unwrap();
        let sec_one = WorkspaceId::for_pool(1, 1).unwrap();
        let named = WorkspaceId::named('D').unwrap();
        assert_eq!(row_key_equivalent(WorkspaceId::ONE, true), "1");
        assert_eq!(row_key_equivalent(ten, true), "0");
        assert_eq!(row_key_equivalent(sec_one, true), "1");
        assert_eq!(row_key_equivalent(named, true), "d");

        assert_eq!(row_key_equivalent(WorkspaceId::ONE, false), "");
        assert_eq!(row_key_equivalent(ten, false), "");
        assert_eq!(row_key_equivalent(sec_one, false), "");
        assert_eq!(row_key_equivalent(named, false), "d");
    }

    #[test]
    fn exited_app_pids_fall_back_to_empty_while_live_iconless_apps_stay_plain() {
        assert_eq!(row_title_kind(0, 0), RowTitleKind::Empty);
        assert_eq!(row_title_kind(2, 1), RowTitleKind::Icons);
        assert_eq!(row_title_kind(1, 0), RowTitleKind::Plain);
    }
}
