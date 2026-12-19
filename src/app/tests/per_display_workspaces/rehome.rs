use super::*;

#[test]
fn rehome_pool_preserves_monocle_on_empty_main_target_and_keeps_occupied_split() {
    let main_w1 = window(10);
    let sec_w1 = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 2,
            launched_at: 1,
        },
        window_id: 20,
    };
    let sec_w2a = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 3,
            launched_at: 1,
        },
        window_id: 30,
    };
    let sec_w2b = crate::PhysicalWindowId {
        app: AppInstanceId {
            pid: 4,
            launched_at: 1,
        },
        window_id: 40,
    };
    let mut backend = FakeBackend {
        focused: Some(main_w1.clone()),
        frontmost: Some(main_w1.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(main_w1.clone(), frame(50));
    backend.frames.insert(sec_w1.clone(), frame(1050));
    backend.frames.insert(sec_w2a.clone(), frame(1100));
    backend.frames.insert(sec_w2b.clone(), frame(1150));

    let mut rt = runtime_with_config(backend, per_display_config(""));
    rt.note_outputs(&outputs());
    // Main ws(1) is occupied (Split); Main ws(2) is empty.
    bind(&mut rt, ws(1), &main_w1);
    bind(&mut rt, sec_ws(1), &sec_w1);
    bind(&mut rt, sec_ws(2), &sec_w2a);
    bind(&mut rt, sec_ws(2), &sec_w2b);
    rt.workspaces.remember_focus(ws(1), &main_w1);
    rt.workspaces.remember_focus(sec_ws(1), &sec_w1);
    rt.workspaces.remember_focus(sec_ws(2), &sec_w2b);
    rt.workspaces
        .set_deck(sec_ws(1), crate::workspace::DeckMode::Monocle);
    rt.workspaces
        .set_deck(sec_ws(2), crate::workspace::DeckMode::Monocle);

    // Unplug Secondary so pool 1 rehomes into Main's 1..=10.
    let main_only = macos::DisplayOutputs::new(vec![outputs().main().clone()]).unwrap();
    rt.sync_display_pools(&main_only);

    assert_eq!(rt.workspaces.workspace_of(&sec_w2b), Some(ws(2)));
    assert!(
        rt.workspaces.deck(ws(2)).is_monocle(),
        "empty Main destination must inherit Monocle from rehomed workspace"
    );
    assert_eq!(
        rt.workspaces.preferred_focus(ws(2)),
        Some(sec_w2b),
        "empty Main destination must inherit active-tile intent"
    );
    assert_eq!(rt.workspaces.workspace_of(&main_w1), Some(ws(1)));
    assert_eq!(rt.workspaces.workspace_of(&sec_w1), Some(ws(1)));
    assert!(
        !rt.workspaces.deck(ws(1)).is_monocle(),
        "occupied Split Main destination must keep Split mode"
    );
    assert_eq!(
        rt.workspaces.preferred_focus(ws(1)),
        Some(main_w1),
        "occupied Main destination must keep its active-tile intent"
    );
}

#[test]
fn set_per_display_false_and_restore_pools_preserve_monocle_and_active_tile_intent() {
    let sec_a = window(71);
    let sec_b = window(72);
    let mut rt = runtime_with_config(FakeBackend::default(), per_display_config(""));
    rt.note_outputs(&outputs());
    bind(&mut rt, sec_ws(3), &sec_a);
    bind(&mut rt, sec_ws(3), &sec_b);
    rt.workspaces.remember_focus(sec_ws(3), &sec_b);
    rt.workspaces
        .set_deck(sec_ws(3), crate::workspace::DeckMode::Monocle);

    // Save while per_display is true so we can also test restore_display_pools with per_display=false.
    let saved = rt.workspaces.state();

    // Direct set_per_display_with(false, ...) path.
    rt.workspaces
        .set_per_display_with(false, crate::workspace::Workspaces::default_assignment);
    assert!(rt.workspaces.deck(ws(3)).is_monocle());
    assert_eq!(rt.workspaces.preferred_focus(ws(3)), Some(sec_b.clone()));

    // Offline restart with per_display disabled merges saved pool with Monocle + last_focused.
    let mut restored = crate::workspace::Workspaces::default();
    restored.restore(saved);
    assert!(restored.deck(ws(3)).is_monocle());
    assert_eq!(restored.preferred_focus(ws(3)), Some(sec_b));
}
