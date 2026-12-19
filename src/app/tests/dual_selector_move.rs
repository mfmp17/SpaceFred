//! #202: moving a workspace there and back shows the display's previous
//! workspace even when two selectors (a UUID and `secondary`) name it.
use super::*;

fn nine_returns(nine: &str) -> bool {
    let ws = |n| WorkspaceId::new(n).unwrap();
    let displays = three_outputs().displays().to_vec();
    let without_secondary =
        macos::DisplayOutputs::new(vec![displays[0].clone(), displays[2].clone()]).unwrap();
    let config = Config::parse(&format!(
        "version = 1\n[[workspaces]]\nworkspace = 9\nmonitor = '{nine}'"
    ))
    .unwrap();
    let windows = [
        (1, window(10), 50),
        (6, window(60), 1050),
        (9, window(90), 2050),
    ];
    let focused = windows[0].1.clone();
    let mut backend = FakeBackend {
        focused: Some(focused.clone()),
        frontmost: Some(focused.app),
        ..FakeBackend::default()
    };
    for (_, w, x) in &windows {
        backend.frames.insert(w.clone(), frame(*x));
    }
    let mut rt = runtime_with_config(backend, config);
    for (n, w, _) in &windows {
        bind(&mut rt, ws(*n), w);
    }
    let cancelled = AtomicBool::new(false);
    for outputs in [three_outputs(), without_secondary.clone()] {
        for n in [6, 9, 1] {
            rt.switch(ws(n), outputs.clone(), &cancelled).unwrap();
        }
    }
    assert!(rt.is_visible(ws(9), &without_secondary));
    for _ in 0..2 {
        rt.move_workspace_to_display(DisplayTarget::Next, without_secondary.clone(), &cancelled)
            .unwrap();
    }
    assert!(rt.is_visible(ws(1), &without_secondary));
    rt.is_visible(ws(9), &without_secondary)
}

#[test]
fn previous_workspace_returns_when_assigned_by_uuid() {
    assert!(nine_returns("third-id"));
}

#[test]
fn control_previous_workspace_returns_when_assigned_as_secondary() {
    assert!(nine_returns("secondary"));
}
#[test]
fn disabling_per_display_workspaces_preserves_and_promotes_named_workspaces() {
    let outs = three_outputs();
    let ext = outs.displays()[1].id.clone();
    let third = outs.displays()[2].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let named_b = WorkspaceId::named('B').unwrap();
    let on_cfg = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let off_cfg = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), on_cfg);
    rt.sync_display_pools(&outs);
    // Show A on ext, while third stays on its numbered pool workspace.
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    rt.workspaces.switch_on(&ext, named_a, Some(pool1_ws3));

    rt.replace_config(off_cfg);
    rt.sync_display_pools(&outs);

    let visible = rt.visible_workspaces(&outs);
    assert_eq!(
        visible
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(named_a),
        "ext showing A must keep A when per_display_workspaces turns off"
    );
    assert_eq!(
        visible
            .iter()
            .find(|r| r.display_id == third)
            .map(|r| r.workspace),
        Some(named_b),
        "third showing a disabled pool must promote its named workspace B instead of disappearing"
    );
    assert!(
        rt.workspaces
            .previous_for(&DisplaySelector::Preferred(ext.clone()))
            .is_none_or(|ws| ws.pool().is_none()),
        "disable_pool must clear disabled pool workspaces from previous history"
    );
    assert!(
        rt.workspaces
            .previous_for(&DisplaySelector::Secondary)
            .is_none_or(|ws| ws.pool().is_none()),
        "disable_pool must clear disabled pool workspaces from Secondary previous history"
    );

    // Turning per_display_workspaces off AND deleting an unused named workspace in one reload
    // must disable that named workspace instead of promoting/resurrecting it, and must not leave
    // an orphaned previous entry on the removed pool lane keeping a deleted workspace alive.
    let on_with_z = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'Z'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'main'\n"
    ))
    .unwrap();
    let mut rt2 = runtime_with_config(FakeBackend::default(), on_with_z);
    rt2.sync_display_pools(&outs);
    let named_z = WorkspaceId::named('Z').unwrap();
    let pool1_ws2 = WorkspaceId::for_pool(1, 2).unwrap();
    // Record A strictly in Preferred(ext)'s previous history (not active on any lane).
    rt2.workspaces.switch_on(&ext, pool1_ws2, Some(named_a));
    rt2.replace_config(Config::default());
    rt2.sync_display_pools(&outs);
    assert!(!rt2.workspaces.is_enabled(named_z));
    assert!(!rt2.workspaces.is_enabled(named_a));
    assert_eq!(
        rt2.workspaces
            .previous_for(&DisplaySelector::Preferred(ext.clone())),
        None
    );

    // Bug 1a + 1b: keeping B on ext while deleting A (which was in Preferred(ext)'s previous)
    // must clear previous[Preferred(ext)] and disable A; deleting Z (which was in Preferred(ext)'s
    // previous and assigned to ext) must also disable Z after reassignment.
    let on_ab = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'main'\n"
    ))
    .unwrap();
    let off_b_only = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let mut rt3 = runtime_with_config(FakeBackend::default(), on_ab);
    rt3.sync_display_pools(&outs);
    rt3.workspaces.switch_on(&ext, pool1_ws2, Some(named_a));
    rt3.replace_config(off_b_only);
    rt3.sync_display_pools(&outs);
    assert!(!rt3.workspaces.is_enabled(named_a));
    assert_eq!(
        rt3.workspaces
            .previous_for(&DisplaySelector::Preferred(ext.clone())),
        None
    );

    let on_z_only = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'Z'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let mut rt4 = runtime_with_config(FakeBackend::default(), on_z_only);
    rt4.sync_display_pools(&outs);
    rt4.workspaces.switch_on(&ext, pool1_ws2, Some(named_z));
    rt4.replace_config(Config::default());
    rt4.sync_display_pools(&outs);
    assert!(!rt4.workspaces.is_enabled(named_z));

    // Unvisited named workspace on monitor='secondary' must not be fabricated into lanes[Secondary]
    // across restart or hijack Secondary away from workspace 6 when per_display_workspaces turns off.
    let on_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let off_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let mut rt5 = runtime_with_config(FakeBackend::default(), on_sec_a.clone());
    rt5.sync_display_pools(&outs);
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    rt5.workspaces.switch_on(&ext, pool1_ws3, None);
    let saved = rt5.workspaces.state();
    let mut restarted5 = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        on_sec_a.clone(),
        Some(saved),
    );
    assert_eq!(
        restarted5
            .workspaces
            .active_for(&DisplaySelector::Secondary),
        None
    );
    restarted5.sync_display_pools(&outs);
    assert_eq!(
        restarted5
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(pool1_ws3)
    );
    restarted5.replace_config(off_sec_a.clone());
    restarted5.sync_display_pools(&outs);
    assert_eq!(
        restarted5
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::SIX)
    );
}

#[test]
fn per_display_secondary_named_workspace_transitions_cleanly_live_and_offline() {
    let outs = three_outputs();
    let ext = outs.displays()[1].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    let on_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let off_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();

    // Visited-then-left monitor='secondary' named workspace + Main on SIX when turning per_display off
    // (both live and across offline restart): Main lands on ONE (no duplicate SIX) and ext lands on SIX.
    let mut rt6 = runtime_with_config(FakeBackend::default(), on_sec_a.clone());
    rt6.sync_display_pools(&outs);
    rt6.workspaces
        .switch_on(&outs.main().id, WorkspaceId::SIX, None);
    rt6.workspaces.switch_on(&ext, named_a, None);
    rt6.workspaces.switch_on(&ext, pool1_ws3, Some(named_a));
    let saved_vis = rt6.workspaces.state();

    // Offline restart with per_display_workspaces = false (both with saved display_pools and after unplug):
    let mut offline = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        off_sec_a.clone(),
        Some(saved_vis),
    );
    offline.sync_display_pools(&outs);
    let vis_off = offline.visible_workspaces(&outs);
    assert_eq!(
        vis_off
            .iter()
            .find(|r| r.display_id == outs.main().id)
            .map(|r| r.workspace),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        vis_off
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::SIX)
    );

    let main_only = macos::DisplayOutputs::new(vec![outs.main().clone()]).unwrap();
    let mut rt6_unplug = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        on_sec_a.clone(),
        Some(rt6.workspaces.state()),
    );
    rt6_unplug.sync_display_pools(&main_only);
    let saved_empty_pools = rt6_unplug.workspaces.state();
    let mut offline_empty = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        off_sec_a.clone(),
        Some(saved_empty_pools),
    );
    offline_empty.sync_display_pools(&outs);
    assert_eq!(
        offline_empty
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::SIX)
    );

    // Live toggle-off:
    rt6.replace_config(off_sec_a);
    rt6.sync_display_pools(&outs);
    let vis6 = rt6.visible_workspaces(&outs);
    assert_eq!(
        vis6.iter()
            .find(|r| r.display_id == outs.main().id)
            .map(|r| r.workspace),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(
        vis6.iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::SIX)
    );
}

#[test]
fn per_display_custom_monitor_overrides_and_removed_lanes_transition_cleanly() {
    let outs = three_outputs();
    let third = outs.displays()[2].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let on_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();

    // Custom monitor overrides (7 -> main, 9 + B -> third):
    // - Live toggle-off keeps 7 on Main and gives third workspace 9 (not unvisited B).
    // - Offline false -> true restart boots third onto pool2_ws1 (not unvisited B).
    let custom_on = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 7\nmonitor = 'main'\n\n[[workspaces]]\nworkspace = 9\nmonitor = '{third}'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let custom_off = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 7\nmonitor = 'main'\n\n[[workspaces]]\nworkspace = 9\nmonitor = '{third}'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let mut rt7 = runtime_with_config(FakeBackend::default(), custom_on.clone());
    rt7.sync_display_pools(&outs);
    rt7.workspaces
        .switch_on(&outs.main().id, WorkspaceId::new(7).unwrap(), None);
    rt7.replace_config(custom_off.clone());
    rt7.sync_display_pools(&outs);
    let vis7 = rt7.visible_workspaces(&outs);
    assert_eq!(
        vis7.iter()
            .find(|r| r.display_id == outs.main().id)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(7).unwrap())
    );
    assert_eq!(
        vis7.iter()
            .find(|r| r.display_id == third)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(9).unwrap())
    );

    // Seed front for third while showing 9, then restart offline with per_display_workspaces = true:
    rt7.workspaces
        .switch_on(&third, WorkspaceId::new(9).unwrap(), None);
    let saved_nine = rt7.workspaces.state();
    let mut restarted_on = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        custom_on.clone(),
        Some(saved_nine),
    );
    restarted_on.sync_display_pools(&outs);
    let vis_on = restarted_on.visible_workspaces(&outs);
    assert_eq!(
        vis_on
            .iter()
            .find(|r| r.display_id == third)
            .and_then(|r| r.workspace.pool()),
        Some(2),
        "offline false -> true restart must boot third onto its numbered pool, not unvisited B"
    );

    // Bug 1: Main showing named A (monitor = 'main'), then offline restart with per_display = true
    // and A moved to 'secondary': Main must stay visible on WorkspaceId::ONE (never deleted).
    let a_main_cfg =
        Config::parse("version = 1\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'main'\n").unwrap();
    let mut rt_main = runtime_with_config(FakeBackend::default(), a_main_cfg);
    rt_main
        .workspaces
        .switch_on(&outs.main().id, named_a, Some(WorkspaceId::ONE));
    let saved_main_a = rt_main.workspaces.state();
    let mut restarted_main = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        on_sec_a.clone(),
        Some(saved_main_a),
    );
    restarted_main.sync_display_pools(&outs);
    assert_eq!(
        restarted_main
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == outs.main().id)
            .map(|r| r.workspace),
        Some(WorkspaceId::ONE)
    );

    // Bug 3: custom_on -> custom_off while third is disconnected (two_outputs), both live and offline,
    // plus direct configure_workspaces: third must get 9 (not unvisited B) when connected.
    let two_outs =
        macos::DisplayOutputs::new(vec![outs.displays()[0].clone(), outs.displays()[1].clone()])
            .unwrap();
    let mut rt_unplugged = runtime_with_config(FakeBackend::default(), custom_on.clone());
    rt_unplugged.sync_display_pools(&two_outs);
    let saved_unplugged = rt_unplugged.workspaces.state();
    rt_unplugged.replace_config(custom_off.clone());
    rt_unplugged.sync_display_pools(&outs);
    assert_eq!(
        rt_unplugged
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == third)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(9).unwrap())
    );
    let mut offline_unplugged = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        custom_off.clone(),
        Some(saved_unplugged),
    );
    offline_unplugged.sync_display_pools(&outs);
    assert_eq!(
        offline_unplugged
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == third)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(9).unwrap())
    );

    // Undocked single-display (main_only) boot in per_display_workspaces = true must not seed
    // unvisited B into state.active or clobber 9 on offline per_display = false restart.
    let main_only = macos::DisplayOutputs::new(vec![outs.main().clone()]).unwrap();
    let mut rt_undocked = runtime_with_config(FakeBackend::default(), custom_on);
    rt_undocked.sync_display_pools(&main_only);
    let saved_undocked = rt_undocked.workspaces.state();
    let mut offline_undocked = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        custom_off,
        Some(saved_undocked),
    );
    offline_undocked.sync_display_pools(&outs);
    assert_eq!(
        offline_undocked
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == third)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(9).unwrap())
    );
}

#[test]
fn removing_preferred_lane_before_enabling_per_display_does_not_leak_front_to_named_workspace() {
    let outs = three_outputs();
    let third = outs.displays()[2].id.clone();

    // Bug 4: removing 9 -> third in per_display = false (after third showed 9) and then enabling
    // per_display = true with B -> third (live and offline) must boot third onto pool2, not unvisited B.
    let nine_only = Config::parse(&format!(
        "version = 1\n[[workspaces]]\nworkspace = 9\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let b_on_per_disp = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{third}'\n"
    ))
    .unwrap();
    let mut rt_orph = runtime_with_config(FakeBackend::default(), nine_only);
    rt_orph
        .workspaces
        .switch_on(&third, WorkspaceId::new(9).unwrap(), None);
    rt_orph.replace_config(Config::default());
    let saved_after_remove = rt_orph.workspaces.state();
    rt_orph.replace_config(b_on_per_disp.clone());
    rt_orph.sync_display_pools(&outs);
    assert_eq!(
        rt_orph
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == third)
            .and_then(|r| r.workspace.pool()),
        Some(2)
    );
    let mut offline_orph = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        b_on_per_disp,
        Some(saved_after_remove),
    );
    offline_orph.sync_display_pools(&outs);
    assert_eq!(
        offline_orph
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == third)
            .and_then(|r| r.workspace.pool()),
        Some(2)
    );
}
#[test]
fn per_display_reassign_and_move_workspace_fall_back_to_pool_not_unvisited_named() {
    let outs = outputs();
    let ext = outs.displays()[1].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    let visible_on_ext = |rt: &WorkspaceRuntime<FakeBackend>| {
        rt.visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace)
    };

    // 1. Live replace_config moving shown named A off Preferred(ext) while unvisited B shares Preferred(ext):
    //    ext must return to its pool workspace (pool1_ws3), not unvisited B.
    let cfg_ab_uuid = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let cfg_a_main_b_uuid = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'main'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let mut rt = runtime_with_config(FakeBackend::default(), cfg_ab_uuid);
    rt.sync_display_pools(&outs);
    rt.workspaces.switch_on(&ext, pool1_ws3, None);
    rt.workspaces.switch_on(&ext, named_a, Some(pool1_ws3));
    assert_eq!(visible_on_ext(&rt), Some(named_a));
    rt.replace_config(cfg_a_main_b_uuid);
    rt.sync_display_pools(&outs);
    assert_eq!(visible_on_ext(&rt), Some(pool1_ws3));

    // 2. Same when A and unvisited B are on monitor = 'secondary': moving A to 'main' removes Secondary
    //    rather than fabricating Secondary -> B, so ext reveals pool1_ws3.
    let cfg_ab_sec = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let cfg_a_main_b_sec = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'main'\n\n[[workspaces]]\nworkspace = 'B'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let mut rt_sec = runtime_with_config(FakeBackend::default(), cfg_ab_sec.clone());
    rt_sec.sync_display_pools(&outs);
    rt_sec.workspaces.switch_on(&ext, pool1_ws3, None);
    rt_sec.workspaces.switch_on(&ext, named_a, Some(pool1_ws3));
    rt_sec.replace_config(cfg_a_main_b_sec);
    rt_sec.sync_display_pools(&outs);
    assert_eq!(
        rt_sec.workspaces.active_for(&DisplaySelector::Secondary),
        None
    );
    assert_eq!(visible_on_ext(&rt_sec), Some(pool1_ws3));

    // 3. After restart with A (monitor = 'secondary') shown on ext and pool 1 at pool1_ws3 (plus unvisited B),
    //    moving A off ext via move_workspace_to_display must reveal pool1_ws3 (not B or pool1_ws1).
    let mut pre_restart = runtime_with_config(FakeBackend::default(), cfg_ab_sec.clone());
    pre_restart.sync_display_pools(&outs);
    pre_restart.workspaces.switch_on(&ext, pool1_ws3, None);
    pre_restart
        .workspaces
        .switch_on(&ext, named_a, Some(pool1_ws3));
    let saved = pre_restart.workspaces.state();

    let a_win = window(401);
    let mut backend = FakeBackend {
        focused: Some(a_win.clone()),
        frontmost: Some(a_win.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(a_win.clone(), frame(1050));
    let mut restarted = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        backend,
        HashMap::new(),
        cfg_ab_sec,
        Some(saved),
    );
    restarted.sync_display_pools(&outs);
    bind(&mut restarted, named_a, &a_win);
    assert_eq!(visible_on_ext(&restarted), Some(named_a));

    restarted
        .move_workspace_to_display(DisplayTarget::Next, outs.clone(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(visible_on_ext(&restarted), Some(pool1_ws3));
}

#[test]
fn move_workspace_prefers_own_selector_over_unplugged_or_cold_preferred_lanes() {
    let outs = outputs();
    let ext = outs.displays()[1].id.clone();

    // 1. Unplugged monitor workspace must not hijack Main when moving workspace 1 off Main.
    let cfg_unplugged =
        Config::parse("version = 1\n[[workspaces]]\nworkspace = 9\nmonitor = 'unplugged-id'\n")
            .unwrap();
    let w1 = window(501);
    let mut backend1 = FakeBackend {
        focused: Some(w1.clone()),
        frontmost: Some(w1.app.clone()),
        ..FakeBackend::default()
    };
    backend1.frames.insert(w1.clone(), frame(50));
    let mut rt1 = runtime_with_config(backend1, cfg_unplugged);
    bind(&mut rt1, WorkspaceId::ONE, &w1);
    rt1.move_workspace_to_display(DisplayTarget::Next, outs.clone(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        rt1.visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == outs.main().id)
            .map(|r| r.workspace),
        Some(WorkspaceId::TWO)
    );

    // 2. Cold-boot-seeded Preferred(<ext>) named workspace must not hijack Secondary when moving 6 off Secondary.
    let cfg_cold_pref = Config::parse(&format!(
        "version = 1\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n"
    ))
    .unwrap();
    let w6 = window(502);
    let mut backend2 = FakeBackend {
        focused: Some(w6.clone()),
        frontmost: Some(w6.app.clone()),
        ..FakeBackend::default()
    };
    backend2.frames.insert(w6.clone(), frame(1050));
    let mut rt2 = runtime_with_config(backend2, cfg_cold_pref);
    bind(&mut rt2, WorkspaceId::SIX, &w6);
    rt2.move_workspace_to_display(DisplayTarget::Next, outs.clone(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        rt2.visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::new(7).unwrap())
    );
}

#[test]
fn unplugging_only_fronted_display_prunes_abandoned_secondary_named_lane() {
    let outs = outputs();
    let ext = outs.displays()[1].id.clone();
    let main_only = macos::DisplayOutputs::new(vec![outs.main().clone()]).unwrap();
    let named_a = WorkspaceId::named('A').unwrap();
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();
    let on_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();
    let off_sec_a = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = false\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'secondary'\n",
    )
    .unwrap();

    // Never switch on Main: only ext has a front. Visit A on Secondary, return to pool1_ws3, then unplug ext.
    let mut rt = runtime_with_config(FakeBackend::default(), on_sec_a);
    rt.sync_display_pools(&outs);
    rt.workspaces.switch_on(&ext, named_a, None);
    rt.workspaces.switch_on(&ext, pool1_ws3, Some(named_a));
    rt.sync_display_pools(&main_only);
    assert_eq!(rt.workspaces.active_for(&DisplaySelector::Secondary), None);

    // Offline restart with per_display_workspaces = false lands ext on WorkspaceId::SIX (not A).
    let saved = rt.workspaces.state();
    let mut offline = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        off_sec_a,
        Some(saved),
    );
    offline.sync_display_pools(&outs);
    assert_eq!(
        offline
            .visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(WorkspaceId::SIX)
    );

    // Live deletion of A while undocked disables A cleanly.
    rt.replace_config(
        Config::parse("version = 1\n[settings]\nper_display_workspaces = true\n").unwrap(),
    );
    assert!(!rt.workspaces.is_enabled(named_a));
}

#[test]
fn move_named_workspace_to_secondary_and_switch_to_secondary_named_preserve_target_and_pool() {
    let outs = outputs();
    let ext = outs.displays()[1].id.clone();
    let named_a = WorkspaceId::named('A').unwrap();
    let named_d = WorkspaceId::named('D').unwrap();
    let pool1_ws3 = WorkspaceId::for_pool(1, 3).unwrap();

    // 1. Moving named workspace A from unplugged-uuid (shown on Main) to ext (Secondary)
    //    must not self-prune the newly staged Secondary -> A target lane.
    let cfg_unplugged = Config::parse(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = 'unplugged-uuid'\n",
    )
    .unwrap();
    let win_a = window(601);
    let mut backend = FakeBackend {
        focused: Some(win_a.clone()),
        frontmost: Some(win_a.app.clone()),
        ..FakeBackend::default()
    };
    backend.frames.insert(win_a.clone(), frame(50));
    let mut rt = runtime_with_config(backend, cfg_unplugged);
    rt.sync_display_pools(&outs);
    bind(&mut rt, named_a, &win_a);
    rt.workspaces
        .switch_on(&outs.main().id, named_a, Some(WorkspaceId::ONE));
    rt.move_workspace_to_display(DisplayTarget::Next, outs.clone(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        rt.visible_workspaces(&outs)
            .iter()
            .find(|r| r.display_id == ext)
            .map(|r| r.workspace),
        Some(named_a)
    );

    // 2. Switching pool1_ws3 -> A (Preferred(ext)) -> D (Secondary) prunes unfronted Preferred(ext) -> A
    //    back to pool1_ws3 so restart preserves pool1_ws3 instead of demoting to pool1_ws1.
    let cfg_ad = Config::parse(&format!(
        "version = 1\n[settings]\nper_display_workspaces = true\n\n[[workspaces]]\nworkspace = 'A'\nmonitor = '{ext}'\n\n[[workspaces]]\nworkspace = 'D'\nmonitor = 'secondary'\n"
    ))
    .unwrap();
    let mut rt2 = runtime_with_config(FakeBackend::default(), cfg_ad.clone());
    rt2.sync_display_pools(&outs);
    rt2.workspaces.switch_on(&ext, pool1_ws3, None);
    rt2.workspaces.switch_on(&ext, named_a, Some(pool1_ws3));
    rt2.workspaces.switch_on(&ext, named_d, Some(named_a));
    assert_eq!(
        rt2.workspaces
            .active_for(&DisplaySelector::Preferred(ext.clone())),
        Some(pool1_ws3)
    );
    let saved = rt2.workspaces.state();
    let restarted = WorkspaceRuntime::with_backend_config_state(
        ManagementScope::Both,
        FakeBackend::default(),
        HashMap::new(),
        cfg_ad,
        Some(saved),
    );
    assert_eq!(
        restarted
            .workspaces
            .active_for(&DisplaySelector::Preferred(ext)),
        Some(pool1_ws3)
    );
}
