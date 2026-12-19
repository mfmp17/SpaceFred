//! Every transition of the `⌘Tab` session, and the edge cases AltTab's test suite pins down:
//! quick taps, holds, lost and early `⌘` releases, auto-repeat, the same press reported twice,
//! and cancels.

use super::*;
use crate::SlotId;

fn workspace(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap()
}

fn tile(on: u8, slot: u64) -> Choice {
    Choice {
        workspace: workspace(on),
        target: SwitchWindowTarget::Slot(SlotId(slot)),
        bundle: Some(format!("app.{slot}")),
        window: u32::try_from(slot).unwrap(),
    }
}

/// `tile` belonging to `bundle`.
fn of(bundle: &str, choice: Choice) -> Choice {
    Choice {
        bundle: Some(bundle.into()),
        ..choice
    }
}

/// Windows most recent first: 10 (focused, on 1), 20 (on 2), 30 (on 1), 40 (on 3). Workspace 4
/// is empty.
fn choices() -> Choices {
    Choices {
        windows: vec![tile(1, 10), tile(2, 20), tile(1, 30), tile(3, 40)],
        active: Some(0),
        workspaces: vec![workspace(1), workspace(2), workspace(3), workspace(4)],
        current: Some(workspace(1)),
        shown: vec![workspace(1), workspace(2)],
    }
}

fn switch(on: u8, slot: u64) -> Option<SwitcherCommand> {
    Some(SwitcherCommand::Switch {
        workspace: workspace(on),
        target: Some(SwitchWindowTarget::Slot(SlotId(slot))),
    })
}

fn ms(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

/// A session opened by holding `⌘` past [`HOLD_TO_OPEN`].
fn opened(start: Instant) -> Switcher {
    let mut switcher = Switcher::default();
    switcher.press(start, false, true, choices);
    assert!(switcher.tick(ms(start, 130), true).changed);
    assert!(switcher.is_open());
    switcher
}

fn selected_slot(switcher: &Switcher) -> Option<u64> {
    match switcher.selected()? {
        (_, Some(SwitchWindowTarget::Slot(slot))) => Some(slot.0),
        _ => None,
    }
}

#[test]
fn a_quick_tap_switches_to_the_previous_window_without_ever_showing() {
    let start = Instant::now();
    let mut switcher = Switcher::default();
    let pressed = switcher.press(start, false, true, choices);
    assert_eq!(pressed, Outcome::default(), "armed, nothing shown");
    assert!(switcher.is_active() && !switcher.is_open());
    // Released 60 ms later, before the hold opens it.
    assert_eq!(switcher.tick(ms(start, 25), true), Outcome::default());
    let released = switcher.command_up();
    assert_eq!(released.command, switch(2, 20));
    assert!(!released.changed, "it never showed, so nothing to hide");
    assert!(!switcher.is_active());
}

#[test]
fn a_quick_backward_tap_goes_to_the_oldest_window() {
    let mut switcher = Switcher::default();
    switcher.press(Instant::now(), true, true, choices);
    assert_eq!(switcher.command_up().command, switch(3, 40));
}

#[test]
fn holding_past_the_threshold_opens_and_letting_go_commits() {
    let start = Instant::now();
    let mut switcher = Switcher::default();
    switcher.press(start, false, true, choices);
    assert_eq!(switcher.tick(ms(start, 119), true), Outcome::default());
    assert!(!switcher.is_open());
    assert_eq!(switcher.tick(ms(start, 120), true), Outcome::changed());
    assert!(switcher.is_open());
    assert_eq!(selected_slot(&switcher), Some(20));
    let released = switcher.command_up();
    assert_eq!(released.command, switch(2, 20));
    assert!(released.changed, "the switcher hides");
}

#[test]
fn a_second_tab_before_the_threshold_opens_and_steps() {
    let start = Instant::now();
    let mut switcher = Switcher::default();
    switcher.press(start, false, true, choices);
    let second = switcher.press(ms(start, 40), false, true, choices);
    assert_eq!(second, Outcome::changed());
    assert!(switcher.is_open());
    assert_eq!(selected_slot(&switcher), Some(30));
}

#[test]
fn tab_and_shift_tab_wrap_through_every_window() {
    let start = Instant::now();
    let mut switcher = opened(start);
    let mut seen = vec![selected_slot(&switcher).unwrap()];
    for _ in 0..4 {
        switcher.key(ms(start, 200), SwitcherKey::Tab { backward: false });
        seen.push(selected_slot(&switcher).unwrap());
    }
    assert_eq!(seen, vec![20, 30, 40, 10, 20]);
    switcher.key(ms(start, 300), SwitcherKey::Tab { backward: true });
    switcher.key(ms(start, 330), SwitcherKey::Tab { backward: true });
    assert_eq!(selected_slot(&switcher), Some(40));
}

#[test]
fn auto_repeated_tabs_from_the_tap_keep_stepping_while_open() {
    let start = Instant::now();
    let mut switcher = opened(start);
    // The tap reports every repeat of a held Tab as its own press.
    for at in [200, 233, 266] {
        assert!(
            switcher
                .key(ms(start, at), SwitcherKey::Tab { backward: false })
                .changed
        );
    }
    assert_eq!(selected_slot(&switcher), Some(10));
}

#[test]
fn keys_do_nothing_until_the_switcher_shows() {
    let start = Instant::now();
    let mut switcher = Switcher::default();
    assert_eq!(switcher.key(start, SwitcherKey::Escape), Outcome::default());
    switcher.press(start, false, true, choices);
    // Armed: the scoped tap is off, so a stray key report changes nothing.
    assert_eq!(
        switcher.key(ms(start, 10), SwitcherKey::Tab { backward: false }),
        Outcome::default()
    );
    assert_eq!(selected_slot(&switcher), Some(20));
}

#[test]
fn carbon_s_report_of_the_tap_s_own_tab_is_dropped() {
    let start = Instant::now();
    let mut switcher = opened(start);
    switcher.key(ms(start, 200), SwitcherKey::Tab { backward: false });
    assert_eq!(selected_slot(&switcher), Some(30));
    // The same press, seen again through Carbon: no second step.
    assert_eq!(
        switcher.press(ms(start, 205), false, true, choices),
        Outcome::default()
    );
    assert_eq!(selected_slot(&switcher), Some(30));
    // Under Secure Input the tap hears nothing and Carbon's presses step on their own.
    assert!(switcher.press(ms(start, 400), false, true, choices).changed);
    assert!(switcher.press(ms(start, 500), false, true, choices).changed);
    assert_eq!(selected_slot(&switcher), Some(10));
}

#[test]
fn a_command_release_heard_before_the_press_is_a_quick_tap() {
    // Out-of-order delivery: the key tap's ⌘ up is handled before Carbon's ⌘Tab.
    let mut switcher = Switcher::default();
    assert_eq!(
        switcher.command_up(),
        Outcome::default(),
        "nothing to end yet"
    );
    let pressed = switcher.press(Instant::now(), false, false, choices);
    assert_eq!(pressed.command, switch(2, 20));
    assert!(!pressed.changed);
    assert!(
        !switcher.is_active(),
        "no session left waiting for a release"
    );
}

#[test]
fn a_lost_command_release_is_caught_by_the_tick_s_reading() {
    let start = Instant::now();
    let mut armed = Switcher::default();
    armed.press(start, false, true, choices);
    assert_eq!(armed.tick(ms(start, 50), false).command, switch(2, 20));
    assert!(!armed.is_active());

    let mut open = opened(start);
    open.key(ms(start, 200), SwitcherKey::Tab { backward: false });
    let caught = open.tick(ms(start, 1_000), false);
    assert_eq!(caught.command, switch(1, 30));
    assert!(caught.changed);
}

#[test]
fn escape_and_holds_cancel_without_switching() {
    let start = Instant::now();
    let mut switcher = opened(start);
    let escaped = switcher.key(ms(start, 200), SwitcherKey::Escape);
    assert_eq!(escaped, Outcome::changed());
    assert!(!switcher.is_active());
    assert_eq!(switcher.command_up(), Outcome::default());

    // Settings starts recording a shortcut, or a tap times out, mid-session.
    let mut armed = Switcher::default();
    armed.press(start, false, true, choices);
    assert_eq!(armed.cancel(), Outcome::default(), "never shown");
    assert!(!armed.is_active());
    let mut open = opened(start);
    assert_eq!(open.cancel(), Outcome::changed());
    assert_eq!(open.tick(ms(start, 500), false), Outcome::default());
}

#[test]
fn d_keeps_only_the_current_workspace_and_toggles_back() {
    let start = Instant::now();
    let mut switcher = opened(start);
    assert_eq!(selected_slot(&switcher), Some(20));
    switcher.key(ms(start, 200), SwitcherKey::ThisDesk);
    assert!(switcher.current_only());
    // Window 20 is on workspace 2: the selection moves to workspace 1's other window.
    assert_eq!(selected_slot(&switcher), Some(30));
    switcher.key(ms(start, 230), SwitcherKey::Tab { backward: false });
    assert_eq!(selected_slot(&switcher), Some(10));
    switcher.key(ms(start, 260), SwitcherKey::Tab { backward: false });
    assert_eq!(selected_slot(&switcher), Some(30));
    switcher.key(ms(start, 290), SwitcherKey::ThisDesk);
    assert!(!switcher.current_only());
    assert_eq!(
        selected_slot(&switcher),
        Some(30),
        "kept when still on show"
    );
}

#[test]
fn left_and_right_walk_workspaces_including_empty_ones() {
    let start = Instant::now();
    let mut switcher = opened(start);
    assert_eq!(switcher.selected().unwrap().0, workspace(2));
    switcher.key(ms(start, 200), SwitcherKey::Right);
    assert_eq!(selected_slot(&switcher), Some(40));
    switcher.key(ms(start, 230), SwitcherKey::Right);
    assert_eq!(
        switcher.selection(),
        Some(Selection::Workspace(workspace(4)))
    );
    // Committing an empty workspace switches to it with no window to focus.
    let mut empty = opened(start);
    empty.key(ms(start, 200), SwitcherKey::Left);
    assert_eq!(selected_slot(&empty), Some(10), "workspace 1's most recent");
    empty.key(ms(start, 230), SwitcherKey::Left);
    assert_eq!(
        empty.selection(),
        Some(Selection::Workspace(workspace(4))),
        "wraps"
    );
    assert_eq!(
        empty.command_up().command,
        Some(SwitcherCommand::Switch {
            workspace: workspace(4),
            target: None
        })
    );
}

#[test]
fn down_enters_the_desk_tray_then_steps_one_workspace_and_up_goes_back() {
    let start = Instant::now();
    let mut switcher = opened(start);
    assert_eq!(switcher.zone(), Zone::Apps);
    assert_eq!(
        switcher.key(ms(start, 190), SwitcherKey::Up),
        Outcome::default(),
        "nothing above the apps"
    );
    switcher.key(ms(start, 200), SwitcherKey::Left);
    assert_eq!(
        switcher.zone(),
        Zone::Desks,
        "arrows across desks wake the tray"
    );
    assert_eq!(selected_slot(&switcher), Some(10));
    switcher.key(ms(start, 230), SwitcherKey::Down);
    assert_eq!(selected_slot(&switcher), Some(30));
    switcher.key(ms(start, 260), SwitcherKey::Down);
    assert_eq!(selected_slot(&switcher), Some(10));
    assert!(switcher.key(ms(start, 290), SwitcherKey::Up).changed);
    assert_eq!(switcher.zone(), Zone::Apps);
    assert_eq!(selected_slot(&switcher), Some(10), "the selection stays");
    switcher.key(ms(start, 320), SwitcherKey::Down);
    assert_eq!(switcher.zone(), Zone::Desks);
    assert_eq!(
        selected_slot(&switcher),
        Some(10),
        "the first ↓ only enters"
    );
    switcher.key(ms(start, 350), SwitcherKey::Tab { backward: false });
    assert_eq!(switcher.zone(), Zone::Apps, "Tab is the app row's");
}

#[test]
fn digits_jump_to_a_listed_workspace_only() {
    let start = Instant::now();
    let mut switcher = opened(start);
    assert!(
        switcher
            .key(ms(start, 200), SwitcherKey::Workspace(3))
            .changed
    );
    assert_eq!(selected_slot(&switcher), Some(40));
    assert_eq!(
        switcher.key(ms(start, 230), SwitcherKey::Workspace(9)),
        Outcome::default()
    );
    assert_eq!(selected_slot(&switcher), Some(40));
    assert_eq!(switcher.command_up().command, switch(3, 40));
}

#[test]
fn m_brings_the_window_to_the_current_workspace() {
    let start = Instant::now();
    let mut switcher = opened(start);
    let brought = switcher.key(ms(start, 200), SwitcherKey::Bring);
    assert_eq!(
        brought.command,
        Some(SwitcherCommand::Bring {
            workspace: workspace(2),
            target: SwitchWindowTarget::Slot(SlotId(20)),
            to: workspace(1),
        })
    );
    assert!(brought.changed && !switcher.is_active());

    // A window already on the current workspace is only focused.
    let mut here = opened(start);
    here.key(ms(start, 200), SwitcherKey::Tab { backward: false });
    assert_eq!(
        here.key(ms(start, 230), SwitcherKey::Bring).command,
        switch(1, 30)
    );
}

#[test]
fn q_and_shift_h_act_on_the_selected_app_and_stay_open() {
    let start = Instant::now();
    let mut switcher = opened(start);
    assert_eq!(
        switcher.key(ms(start, 200), SwitcherKey::Quit).command,
        Some(SwitcherCommand::Quit("app.20".into()))
    );
    assert_eq!(
        switcher.key(ms(start, 230), SwitcherKey::Hide).command,
        Some(SwitcherCommand::Hide("app.20".into()))
    );
    assert!(switcher.is_open());
}

#[test]
fn a_newer_snapshot_keeps_the_same_window_selected() {
    let start = Instant::now();
    let mut switcher = opened(start);
    switcher.key(ms(start, 200), SwitcherKey::Tab { backward: false });
    assert_eq!(selected_slot(&switcher), Some(30));
    let mut newer = choices();
    newer.windows.insert(0, tile(2, 50));
    newer.active = Some(1);
    assert!(switcher.refresh(newer).changed);
    // The session keeps its order: the new window joins at the end, and nothing shifts.
    assert_eq!(switcher.selection(), Some(Selection::Window(2)));
    assert_eq!(selected_slot(&switcher), Some(30));
    assert_eq!(switcher.choices().windows[4].window, 50);
    assert_eq!(switcher.choices().active, Some(0));
    // A selected window that closed hands the selection to the most recent other one.
    let mut gone = choices();
    gone.windows.remove(2);
    switcher.refresh(gone);
    assert_eq!(selected_slot(&switcher), Some(20));
}

#[test]
fn nothing_to_switch_to_commits_nothing() {
    let start = Instant::now();
    let mut lone = Switcher::default();
    let one = || Choices {
        windows: vec![tile(1, 10)],
        active: Some(0),
        workspaces: vec![workspace(1)],
        current: Some(workspace(1)),
        shown: vec![workspace(1)],
    };
    lone.press(start, false, true, one);
    assert_eq!(lone.command_up().command, None);
    let mut empty = Switcher::default();
    assert_eq!(
        empty.press(start, false, false, Choices::default).command,
        None
    );
    // A focused window on a hidden workspace is not "active": a quick tap goes back to it.
    let mut hidden = Switcher::default();
    let offscreen = || Choices {
        active: None,
        ..choices()
    };
    hidden.press(start, false, true, offscreen);
    assert_eq!(hidden.command_up().command, switch(1, 10));
}

#[test]
fn hovering_moves_selection_and_clicking_commits_immediately() {
    let start = Instant::now();
    // Closed or armed sessions ignore hover and click.
    let mut closed = Switcher::default();
    assert_eq!(
        closed.hover(workspace(3), Some(SwitchWindowTarget::Slot(SlotId(40)))),
        Outcome::default()
    );
    assert_eq!(
        closed.click(workspace(3), Some(SwitchWindowTarget::Slot(SlotId(40)))),
        Outcome::default()
    );

    let mut switcher = opened(start);
    assert_eq!(selected_slot(&switcher), Some(20));
    let hovered = switcher.hover(workspace(3), Some(SwitchWindowTarget::Slot(SlotId(40))));
    assert!(hovered.changed && hovered.command.is_none());
    assert_eq!(selected_slot(&switcher), Some(40));
    // Re-hovering the same target is a no-op.
    assert_eq!(
        switcher.hover(workspace(3), Some(SwitchWindowTarget::Slot(SlotId(40)))),
        Outcome::default()
    );
    // Hovering an empty workspace selects it.
    assert!(switcher.hover(workspace(4), None).changed);
    assert_eq!(switcher.selected(), Some((workspace(4), None)));
    // Clicking a target closes the switcher and commits immediately.
    let clicked = switcher.click(workspace(1), Some(SwitchWindowTarget::Slot(SlotId(30))));
    assert!(clicked.changed);
    assert_eq!(clicked.command, switch(1, 30));
    assert!(!switcher.is_active());
}

/// Terminal has two windows (10 focused on 1, 30 on 1) and a third (50 on 3); Mail has 20 on 2.
fn grouped() -> Choices {
    Choices {
        windows: vec![
            of("terminal", tile(1, 10)),
            of("mail", tile(2, 20)),
            of("terminal", tile(1, 30)),
            tile(3, 40),
            of("terminal", tile(3, 50)),
        ],
        ..choices()
    }
}

fn opened_with(start: Instant, choices: fn() -> Choices) -> Switcher {
    let mut switcher = Switcher::default();
    switcher.press(start, false, true, choices);
    switcher.tick(ms(start, 130), true);
    switcher
}

#[test]
fn apps_group_windows_by_bundle_in_order_of_their_most_recent_window() {
    let switcher = opened_with(Instant::now(), grouped);
    let apps = switcher.apps();
    let bundles: Vec<_> = apps.iter().map(|app| app.bundle.as_deref()).collect();
    assert_eq!(
        bundles,
        vec![Some("terminal"), Some("mail"), Some("app.40")]
    );
    assert_eq!(apps[0].windows, vec![0, 2, 4], "most recent first");
}

#[test]
fn tab_steps_apps_and_grave_steps_the_selected_app_s_windows() {
    let start = Instant::now();
    let mut switcher = opened_with(start, grouped);
    assert_eq!(
        selected_slot(&switcher),
        Some(20),
        "the previous window: Mail"
    );
    switcher.key(ms(start, 200), SwitcherKey::Tab { backward: false });
    assert_eq!(
        selected_slot(&switcher),
        Some(40),
        "the next app, not Terminal's 30"
    );
    switcher.key(ms(start, 230), SwitcherKey::Tab { backward: false });
    assert_eq!(
        selected_slot(&switcher),
        Some(10),
        "wraps to Terminal's most recent"
    );
    switcher.key(ms(start, 260), SwitcherKey::Grave { backward: false });
    assert_eq!(selected_slot(&switcher), Some(30));
    switcher.key(ms(start, 290), SwitcherKey::Grave { backward: false });
    assert_eq!(selected_slot(&switcher), Some(50));
    switcher.key(ms(start, 320), SwitcherKey::Grave { backward: true });
    assert_eq!(selected_slot(&switcher), Some(30));
    switcher.key(ms(start, 350), SwitcherKey::Tab { backward: true });
    assert_eq!(selected_slot(&switcher), Some(40), "back past Terminal");
}

#[test]
fn a_quick_tap_ping_pongs_between_two_windows_of_one_app() {
    let two = || Choices {
        windows: vec![of("terminal", tile(1, 10)), of("terminal", tile(1, 30))],
        active: Some(0),
        workspaces: vec![workspace(1)],
        current: Some(workspace(1)),
        shown: vec![workspace(1)],
    };
    let mut switcher = Switcher::default();
    switcher.press(Instant::now(), false, false, two);
    assert_eq!(switcher.command_up(), Outcome::default());
    let mut tapped = Switcher::default();
    assert_eq!(
        tapped.press(Instant::now(), false, false, two).command,
        switch(1, 30)
    );
}

#[test]
fn f_floats_or_tiles_the_selection_in_place_and_stays_open() {
    let start = Instant::now();
    let mut switcher = opened(start);
    let floated = switcher.key(ms(start, 200), SwitcherKey::Float);
    assert_eq!(
        floated.command,
        Some(SwitcherCommand::Place {
            workspace: workspace(2),
            target: SwitchWindowTarget::Slot(SlotId(20)),
            to: workspace(2),
            float: Some(true),
        })
    );
    assert!(switcher.is_open());
    // The worker floats it: its target becomes the window, and the selection follows it.
    let mut after = choices();
    after.windows[1].target = SwitchWindowTarget::Window(20);
    assert!(switcher.refresh(after).changed);
    assert_eq!(
        switcher.selected(),
        Some((workspace(2), Some(SwitchWindowTarget::Window(20))))
    );
    assert_eq!(
        switcher.key(ms(start, 260), SwitcherKey::Float).command,
        Some(SwitcherCommand::Place {
            workspace: workspace(2),
            target: SwitchWindowTarget::Window(20),
            to: workspace(2),
            float: Some(false),
        }),
        "a float tiles again"
    );
    // Workspace 3 is not on screen: its windows cannot float from here.
    switcher.key(ms(start, 280), SwitcherKey::Tab { backward: false });
    switcher.key(ms(start, 290), SwitcherKey::Tab { backward: false });
    assert_eq!(selected_slot(&switcher), Some(40));
    assert_eq!(
        switcher.key(ms(start, 320), SwitcherKey::Float).command,
        None
    );
}

#[test]
fn a_drop_moves_a_window_keeps_the_switcher_open_and_follows_it() {
    let start = Instant::now();
    let mut closed = Switcher::default();
    let target = SwitchWindowTarget::Slot(SlotId(40));
    assert_eq!(
        closed.place(workspace(3), target, workspace(4), Some(false)),
        Outcome::default()
    );
    let mut switcher = opened(start);
    let dropped = switcher.place(workspace(3), target, workspace(4), Some(false));
    assert_eq!(
        dropped.command,
        Some(SwitcherCommand::Place {
            workspace: workspace(3),
            target,
            to: workspace(4),
            float: Some(false),
        })
    );
    assert!(dropped.changed && switcher.is_open());
    assert_eq!(
        selected_slot(&switcher),
        Some(40),
        "the dropped window is selected"
    );
    // Moved, it is a new slot on workspace 4 and the most recent window: the row keeps its
    // order and the selection stays on it.
    let mut after = choices();
    let mut moved = after.windows.remove(3);
    moved.workspace = workspace(4);
    moved.target = SwitchWindowTarget::Slot(SlotId(41));
    after.windows.insert(0, moved);
    after.active = Some(0);
    switcher.refresh(after);
    assert_eq!(switcher.choices().windows[3].window, 40);
    assert_eq!(
        switcher.selected(),
        Some((workspace(4), Some(SwitchWindowTarget::Slot(SlotId(41)))))
    );
    assert_eq!(switcher.zone(), Zone::Desks);
}
