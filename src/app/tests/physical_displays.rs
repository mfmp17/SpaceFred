use super::*;

/// A landscape main display with a portrait one of the same model to its left, which macOS
/// lists second.
fn portrait_left() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![
        macos::DisplayOutput {
            id: "main-id".into(),
            name: "DELL U2720Q (1)".into(),
            frame: crate::Rect {
                width: 1000,
                height: 800,
                ..crate::Rect::default()
            },
            is_main: true,
        },
        macos::DisplayOutput {
            id: "left-id".into(),
            name: "DELL U2720Q (2)".into(),
            frame: crate::Rect {
                x: -800,
                width: 800,
                height: 1000,
                ..crate::Rect::default()
            },
            is_main: false,
        },
    ])
    .unwrap()
}

fn shown(status: &CycleStatus) -> Vec<(String, bool, Option<String>)> {
    status
        .layouts
        .iter()
        .map(|layout| {
            (
                layout.workspace.clone(),
                layout.portrait,
                layout.display.clone(),
            )
        })
        .collect()
}

#[test]
fn menu_bar_follows_the_physical_order_and_shape() {
    let runtime = runtime(FakeBackend::default());
    let status = runtime.status(0, &portrait_left());
    assert_eq!(
        shown(&status),
        [
            ("6".into(), true, Some("DELL U2720Q (left)".into())),
            ("1".into(), false, Some("DELL U2720Q (right)".into())),
        ]
    );
    let names: Vec<_> = status.menu.iter().map(|d| d.display.as_str()).collect();
    assert_eq!(names, ["DELL U2720Q (left)", "DELL U2720Q (right)"]);
}

#[test]
fn a_compact_menu_bar_icon_shows_only_the_focused_display() {
    let source = "version = 1\n[settings]\nmenu_bar_icon = \"compact\"\n";
    let mut runtime = runtime_with_config(FakeBackend::default(), Config::parse(source).unwrap());
    assert_eq!(
        shown(&runtime.status(0, &portrait_left())),
        [("6".into(), true, Some("DELL U2720Q (left)".into()))]
    );
    runtime.record_focused_workspace(WorkspaceId::ONE);
    let status = runtime.status(0, &portrait_left());
    assert_eq!(
        shown(&status),
        [("1".into(), false, Some("DELL U2720Q (right)".into()))]
    );
    // The menu still lists every display.
    assert_eq!(status.menu.len(), 2);
}
