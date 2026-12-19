//! Regression tests for #785 and #825: remembering and restoring a relaunched
//! window's tiled layout position, split weight/size, route-rule cooperation,
//! and floating window size + position.

use crate::{
    Axis, Direction,
    window_memory::{RememberedWindow, WindowMemory},
};

use super::*;

const ASIDE: &str = "com.example.Aside";
const SLACK: &str = "com.example.Slack";
const ZED: &str = "com.example.Zed";
const REX: &str = "com.example.Rex";
const ZEN: &str = "com.example.Zen";

fn app_window(pid: i32, launched_at: u64, window_id: u32) -> crate::PhysicalWindowId {
    crate::PhysicalWindowId {
        app: AppInstanceId { pid, launched_at },
        window_id,
    }
}

fn ultrawide_outputs() -> macos::DisplayOutputs {
    macos::DisplayOutputs::new(vec![macos::DisplayOutput {
        id: "ultrawide-id".into(),
        name: "Ultrawide".into(),
        frame: rect(0, 0, 5120, 1440),
        is_main: true,
    }])
    .unwrap()
}

fn multi_app_observation(
    apps: &[(&str, &crate::PhysicalWindowId)],
    frames: &HashMap<crate::PhysicalWindowId, crate::Rect>,
    focused: Option<&crate::PhysicalWindowId>,
) -> crate::NativeObservation {
    let applications = apps
        .iter()
        .map(|&(bundle_id, win)| {
            let win_frame = frames.get(win).copied().unwrap_or(frame(50));
            crate::AppObservation::Complete {
                app: crate::ObservedApplication {
                    id: win.app.clone(),
                    bundle_id: bundle_id.into(),
                },
                focused: (focused == Some(win)).then(|| win.clone()),
                windows: vec![crate::ObservedWindow {
                    id: win.clone(),
                    frame: win_frame,
                    resizable: true,
                    document: None,
                    title: None,
                }],
            }
        })
        .collect();
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications,
    }
}

fn sync_and_settle(
    rt: &mut WorkspaceRuntime<FakeBackend>,
    apps: &[(&str, &crate::PhysicalWindowId)],
    focused: &crate::PhysicalWindowId,
    displays: &macos::DisplayOutputs,
) {
    let cancelled = AtomicBool::new(false);
    rt.backend.focused = Some(focused.clone());
    rt.backend.running_apps = Some(apps.iter().map(|(_, w)| w.app.clone()).collect());
    for _ in 0..2 {
        rt.backend.observation = Some(multi_app_observation(
            apps,
            &rt.backend.frames,
            Some(focused),
        ));
        rt.cycle(displays.clone(), &cancelled).unwrap();
    }
    rt.backend.advance(crate::app::memory::MEMORY_SETTLE);
    rt.backend.observation = Some(multi_app_observation(
        apps,
        &rt.backend.frames,
        Some(focused),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();
}

/// #825: a main window resized to 70% width next to a 30% sidebar returns at
/// 70/30 when closed and reopened within the relaunch window, rather than
/// resetting to 50/50.
#[test]
fn main_window_and_sidebar_restore_70_30_split_ratio_after_relaunch() {
    let main_v1 = app_window(10, 1, 100);
    let sidebar_v1 = app_window(20, 1, 200);
    let displays = outputs(); // 1000x800 main display
    let cancelled = AtomicBool::new(false);

    let mut rt = runtime(FakeBackend {
        frames: HashMap::from([
            (main_v1.clone(), rect(0, 0, 500, 800)),
            (sidebar_v1.clone(), rect(500, 0, 500, 800)),
        ]),
        focused: Some(main_v1.clone()),
        ..FakeBackend::default()
    });
    rt.restore_window_memory(WindowMemory::default());
    rt.memory.started_at = Some(rt.backend.now() - crate::app::memory::RECALL_WINDOW);

    let pair_v1 = [
        ("com.example.Main", &main_v1),
        ("com.example.Sidebar", &sidebar_v1),
    ];
    rt.backend.observation = Some(multi_app_observation(
        &pair_v1,
        &rt.backend.frames,
        Some(&main_v1),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // User resizes Main to 70% (700 px) and Sidebar to 30% (300 px).
    rt.resize_focused_to(Axis::Horizontal, 700, displays.clone(), &cancelled)
        .unwrap();
    assert_eq!(rt.backend.frames[&main_v1], rect(0, 0, 700, 800));
    assert_eq!(rt.backend.frames[&sidebar_v1], rect(700, 0, 300, 800));

    sync_and_settle(&mut rt, &pair_v1, &main_v1, &displays);
    rt.memory.memory.validate().unwrap();

    // Main quits; Sidebar temporarily fills the display.
    rt.backend.frames.remove(&main_v1);
    rt.backend.focused = Some(sidebar_v1.clone());
    rt.backend.running_apps = Some(HashSet::from([sidebar_v1.app.clone()]));
    rt.backend.observation = Some(multi_app_observation(
        &[("com.example.Sidebar", &sidebar_v1)],
        &rt.backend.frames,
        Some(&sidebar_v1),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.backend.frames[&sidebar_v1], rect(0, 0, 1000, 800));

    // Main relaunches within 30 s at a small default frame: restores on the left at 700/300!
    rt.backend.advance(Duration::from_secs(5));
    let main_v2 = app_window(11, 2, 101);
    rt.backend
        .frames
        .insert(main_v2.clone(), rect(120, 80, 480, 360));
    rt.backend.focused = Some(main_v2.clone());
    rt.backend.running_apps = Some(HashSet::from([main_v2.app.clone(), sidebar_v1.app.clone()]));
    let pair_v2 = [
        ("com.example.Main", &main_v2),
        ("com.example.Sidebar", &sidebar_v1),
    ];
    rt.backend.observation = Some(multi_app_observation(
        &pair_v2,
        &rt.backend.frames,
        Some(&main_v2),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    assert_eq!(rt.backend.frames[&main_v2], rect(0, 0, 700, 800));
    assert_eq!(rt.backend.frames[&sidebar_v1], rect(700, 0, 300, 800));

    // Settle again, then quit & relaunch Sidebar (30% right): restores on the right at 700/300!
    sync_and_settle(&mut rt, &pair_v2, &main_v2, &displays);
    rt.backend.frames.remove(&sidebar_v1);
    rt.backend.running_apps = Some(HashSet::from([main_v2.app.clone()]));
    rt.backend.observation = Some(multi_app_observation(
        &[("com.example.Main", &main_v2)],
        &rt.backend.frames,
        Some(&main_v2),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.backend.frames[&main_v2], rect(0, 0, 1000, 800));

    rt.backend.advance(Duration::from_secs(4));
    let sidebar_v2 = app_window(21, 2, 201);
    rt.backend
        .frames
        .insert(sidebar_v2.clone(), rect(80, 60, 420, 320));
    rt.backend.running_apps = Some(HashSet::from([main_v2.app.clone(), sidebar_v2.app.clone()]));
    let pair_v3 = [
        ("com.example.Main", &main_v2),
        ("com.example.Sidebar", &sidebar_v2),
    ];
    rt.backend.observation = Some(multi_app_observation(
        &pair_v3,
        &rt.backend.frames,
        Some(&sidebar_v2),
    ));
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rt.backend.frames[&main_v2], rect(0, 0, 700, 800));
    assert_eq!(rt.backend.frames[&sidebar_v2], rect(700, 0, 300, 800));
}

fn build_five_app_ultrawide() -> (
    WorkspaceRuntime<FakeBackend>,
    [crate::PhysicalWindowId; 5],
    HashMap<&'static str, crate::Rect>,
) {
    let config = Config::parse(&format!(
        "version = 1
         [settings]
layout = 'dwindle'
         [[rules]]
bundle_id = '{ASIDE}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{SLACK}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{ZED}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{REX}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{ZEN}'
action = 'route'
workspace = 1"
    ))
    .unwrap();
    let displays = ultrawide_outputs();
    let cancelled = AtomicBool::new(false);

    let aside = app_window(10, 1, 100);
    let slack = app_window(20, 1, 200);
    let zed = app_window(30, 1, 300);
    let rex = app_window(40, 1, 400);
    let zen = app_window(50, 1, 500);
    let bundles = [ASIDE, SLACK, ZED, REX, ZEN];
    let wins = [
        aside.clone(),
        slack.clone(),
        zed.clone(),
        rex.clone(),
        zen.clone(),
    ];

    let mut rt = runtime_with_config(FakeBackend::default(), config);
    rt.restore_window_memory(WindowMemory::default());
    rt.memory.started_at = Some(rt.backend.now() - crate::app::memory::RECALL_WINDOW);

    // Open Aside, Zed, Rex, Zen as columns, then stack Slack under Aside and resize.
    let mut open_apps: Vec<(&str, &crate::PhysicalWindowId)> = Vec::new();
    for idx in [0usize, 2, 3, 4, 1] {
        rt.backend
            .frames
            .insert(wins[idx].clone(), rect(100, 100, 800, 600));
        open_apps.push((bundles[idx], &wins[idx]));
        rt.backend.focused = Some(wins[idx].clone());
        rt.backend.running_apps = Some(open_apps.iter().map(|(_, w)| w.app.clone()).collect());
        rt.backend.observation = Some(multi_app_observation(
            &open_apps,
            &rt.backend.frames,
            Some(&wins[idx]),
        ));
        rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    // Arrange exact 5-app tree: [Split(V, [Aside, Slack]), Zed, Rex, Zen] on 5120x1440.
    {
        let settings = rt.layout_settings(rect(0, 0, 5120, 1440));
        let engine = rt.workspaces.engine_mut(WorkspaceId::ONE);
        assert!(engine.move_window_relative(&zed, &aside, Direction::Right));
        assert!(engine.move_window_relative(&rex, &zed, Direction::Right));
        assert!(engine.move_window_relative(&zen, &rex, Direction::Right));
        assert!(engine.move_window_relative(&slack, &aside, Direction::Down));
        let mins = HashMap::new();
        // Equal 4 columns start at [1280, 1280, 1280, 1280]; moving the first seam to 1024
        // yields [1024, 1536, 1280, 1280] (20%, 30%, 25%, 25%), and moving Aside's bottom
        // seam to 576 yields [576, 864] (40%, 60%).
        assert!(engine.resize_window(&aside, rect(0, 0, 1024, 720), &settings, &mins));
        assert!(engine.resize_window(&aside, rect(0, 0, 1024, 576), &settings, &mins));
    }

    let all_pairs = [
        (ASIDE, &wins[0]),
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (REX, &wins[3]),
        (ZEN, &wins[4]),
    ];
    sync_and_settle(&mut rt, &all_pairs, &aside, &displays);
    rt.memory.memory.validate().unwrap();

    // Privacy invariant: single-window apps never persist titles or AXDocument paths.
    let serialized = serde_json::to_string(&rt.memory.memory).unwrap();
    assert!(!serialized.contains("title"), "{serialized}");
    assert!(!serialized.contains("document"), "{serialized}");

    let expected = HashMap::from([
        (ASIDE, rt.backend.frames[&wins[0]]),
        (SLACK, rt.backend.frames[&wins[1]]),
        (ZED, rt.backend.frames[&wins[2]]),
        (REX, rt.backend.frames[&wins[3]]),
        (ZEN, rt.backend.frames[&wins[4]]),
    ]);
    assert!(expected[ASIDE].approximately_equals(rect(0, 0, 1024, 576), 2));
    assert!(expected[SLACK].approximately_equals(rect(0, 576, 1024, 864), 2));
    assert!(expected[ZED].approximately_equals(rect(1024, 0, 1536, 1440), 2));
    assert!(expected[REX].approximately_equals(rect(2560, 0, 1280, 1440), 2));
    assert!(expected[ZEN].approximately_equals(rect(3840, 0, 1280, 1440), 2));

    (rt, wins, expected)
}

/// #785: in a 5-app 32:9 nested Dwindle layout where every app has a bundle-level
/// `route` rule to workspace 1, an app that quits and relaunches within 30 s
/// returns to its exact column or nested vertical stack and split weight (both
/// when workspace 1 is visible and when workspace 1 is hidden).
#[test]
fn routed_apps_in_five_app_nested_dwindle_return_to_exact_tile_and_weight_on_relaunch() {
    let (mut rt, mut wins, expected) = build_five_app_ultrawide();
    let displays = ultrawide_outputs();
    let cancelled = AtomicBool::new(false);

    // 1. Rex quits while Aside has focus; Rex relaunches within 30 s on visible workspace 1.
    let rex_old = wins[3].clone();
    rt.backend.frames.remove(&rex_old);
    let four_without_rex = [
        (ASIDE, &wins[0]),
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (ZEN, &wins[4]),
    ];
    rt.backend.focused = Some(wins[0].clone());
    rt.backend.running_apps = Some(
        four_without_rex
            .iter()
            .map(|(_, w)| w.app.clone())
            .collect(),
    );
    rt.backend.observation = Some(multi_app_observation(
        &four_without_rex,
        &rt.backend.frames,
        Some(&wins[0]),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.backend.advance(Duration::from_secs(5));
    let rex_new = app_window(41, 2, 401);
    wins[3] = rex_new.clone();
    rt.backend
        .frames
        .insert(rex_new.clone(), rect(200, 120, 900, 650));
    let all_five = [
        (ASIDE, &wins[0]),
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (REX, &wins[3]),
        (ZEN, &wins[4]),
    ];
    rt.backend.running_apps = Some(all_five.iter().map(|(_, w)| w.app.clone()).collect());
    rt.backend.observation = Some(multi_app_observation(
        &all_five,
        &rt.backend.frames,
        Some(&wins[0]),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    for (bundle, win) in &all_five {
        assert!(
            rt.backend.frames[*win].approximately_equals(expected[bundle], 2),
            "after Rex relaunch: {bundle} got {:?}, expected {:?}",
            rt.backend.frames[*win],
            expected[bundle]
        );
    }

    // 2. Settle, then Aside (nested top-left vertical stack) quits while Zen has focus, and relaunches.
    sync_and_settle(&mut rt, &all_five, &wins[4], &displays);
    let aside_old = wins[0].clone();
    rt.backend.frames.remove(&aside_old);
    let four_without_aside = [
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (REX, &wins[3]),
        (ZEN, &wins[4]),
    ];
    rt.backend.focused = Some(wins[4].clone());
    rt.backend.running_apps = Some(
        four_without_aside
            .iter()
            .map(|(_, w)| w.app.clone())
            .collect(),
    );
    rt.backend.observation = Some(multi_app_observation(
        &four_without_aside,
        &rt.backend.frames,
        Some(&wins[4]),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.backend.advance(Duration::from_secs(4));
    let aside_new = app_window(11, 2, 101);
    wins[0] = aside_new.clone();
    rt.backend
        .frames
        .insert(aside_new.clone(), rect(400, 200, 800, 600));
    let all_five = [
        (ASIDE, &wins[0]),
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (REX, &wins[3]),
        (ZEN, &wins[4]),
    ];
    rt.backend.running_apps = Some(all_five.iter().map(|(_, w)| w.app.clone()).collect());
    rt.backend.observation = Some(multi_app_observation(
        &all_five,
        &rt.backend.frames,
        Some(&wins[4]),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    for (bundle, win) in &all_five {
        assert!(
            rt.backend.frames[*win].approximately_equals(expected[bundle], 2),
            "after Aside relaunch: {bundle} got {:?}, expected {:?}",
            rt.backend.frames[*win],
            expected[bundle]
        );
    }

    // 3. Switch to workspace 2 so workspace 1 is hidden; Rex quits and relaunches onto hidden workspace 1.
    sync_and_settle(&mut rt, &all_five, &wins[0], &displays);
    rt.switch(WorkspaceId::TWO, displays.clone(), &cancelled)
        .unwrap();
    let rex_v2 = wins[3].clone();
    rt.backend.frames.remove(&rex_v2);
    let remaining_running: HashSet<_> = [0usize, 1, 2, 4]
        .into_iter()
        .map(|i| wins[i].app.clone())
        .collect();
    rt.backend.running_apps = Some(remaining_running.clone());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.backend.advance(Duration::from_secs(3));
    let rex_v3 = app_window(42, 3, 402);
    wins[3] = rex_v3.clone();
    rt.backend
        .frames
        .insert(rex_v3.clone(), rect(300, 150, 900, 700));
    let mut running_with_rex = remaining_running;
    running_with_rex.insert(rex_v3.app.clone());
    rt.backend.running_apps = Some(running_with_rex);
    rt.backend.observation = Some(observation_for(REX, &rex_v3, rect(300, 150, 900, 700)));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.workspaces.workspace_of(&rex_v3), Some(WorkspaceId::ONE));
    assert!(rt.parked.contains_key(&rex_v3));

    // Switch back to workspace 1: all 5 tiles reveal in their exact positions and weights!
    rt.switch(WorkspaceId::ONE, displays.clone(), &cancelled)
        .unwrap();
    let all_five = [
        (ASIDE, &wins[0]),
        (SLACK, &wins[1]),
        (ZED, &wins[2]),
        (REX, &wins[3]),
        (ZEN, &wins[4]),
    ];
    rt.backend.observation = Some(multi_app_observation(
        &all_five,
        &rt.backend.frames,
        Some(&wins[0]),
    ));
    rt.cycle(displays, &cancelled).unwrap();
    for (bundle, win) in &all_five {
        assert!(
            rt.backend.frames[*win].approximately_equals(expected[bundle], 2),
            "after hidden Rex relaunch: {bundle} got {:?}, expected {:?}",
            rt.backend.frames[*win],
            expected[bundle]
        );
    }
}

/// #785: after a reboot, apps recalled onto workspace 1 in scrambled launch order
/// rebuild the remembered nested layout and weights; and when all remembered
/// neighbors are gone, a returning app falls back to splitting the focused tile.
#[test]
fn startup_recall_rebuilds_five_app_layout_in_scrambled_order_and_falls_back_when_neighbors_gone() {
    let (settled_rt, _, expected) = build_five_app_ultrawide();
    let saved_json = serde_json::to_string(&settled_rt.memory.memory).unwrap();
    let reloaded_memory: WindowMemory = serde_json::from_str(&saved_json).unwrap();
    reloaded_memory.validate().unwrap();

    let config = Config::parse(&format!(
        "version = 1
         [settings]
layout = 'dwindle'
         [[rules]]
bundle_id = '{ASIDE}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{SLACK}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{ZED}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{REX}'
action = 'route'
workspace = 1
         [[rules]]
bundle_id = '{ZEN}'
action = 'route'
workspace = 1"
    ))
    .unwrap();
    let displays = ultrawide_outputs();
    let cancelled = AtomicBool::new(false);

    // Fresh reboot runtime with saved WindowMemory; apps launch in scrambled order:
    // Zen -> Slack -> Rex -> Aside -> Zed.
    let mut reboot_rt = runtime_with_config(FakeBackend::default(), config.clone());
    reboot_rt.restore_window_memory(reloaded_memory.clone());

    let aside = app_window(110, 10, 1100);
    let slack = app_window(120, 10, 1200);
    let zed = app_window(130, 10, 1300);
    let rex = app_window(140, 10, 1400);
    let zen = app_window(150, 10, 1500);
    let scrambled = [
        (ZEN, &zen),
        (SLACK, &slack),
        (REX, &rex),
        (ASIDE, &aside),
        (ZED, &zed),
    ];
    let mut launched: Vec<(&str, &crate::PhysicalWindowId)> = Vec::new();
    for (bundle, win) in scrambled {
        reboot_rt
            .backend
            .frames
            .insert(win.clone(), rect(300, 100, 800, 600));
        launched.push((bundle, win));
        reboot_rt.backend.focused = Some(win.clone());
        reboot_rt.backend.running_apps =
            Some(launched.iter().map(|(_, w)| w.app.clone()).collect());
        reboot_rt.backend.observation = Some(multi_app_observation(
            &launched,
            &reboot_rt.backend.frames,
            Some(win),
        ));
        reboot_rt.cycle(displays.clone(), &cancelled).unwrap();
    }

    for &(bundle, win) in &launched {
        assert!(
            reboot_rt.backend.frames[win].approximately_equals(expected[bundle], 2),
            "reboot {bundle}: got {:?}, expected {:?}",
            reboot_rt.backend.frames[win],
            expected[bundle]
        );
    }

    // Fallback check: on a workspace with only unrelated windows Browser (focused, left)
    // and Mail (right), Rex's remembered neighbors are all gone -> splits focused Browser!
    let browser = app_window(210, 20, 2100);
    let mail = app_window(220, 20, 2200);
    let rex_lone = app_window(240, 20, 2400);
    let mut fallback_rt = runtime_with_config(
        FakeBackend {
            frames: HashMap::from([
                (browser.clone(), rect(0, 0, 2560, 1440)),
                (mail.clone(), rect(2560, 0, 2560, 1440)),
            ]),
            focused: Some(browser.clone()),
            ..FakeBackend::default()
        },
        config,
    );
    fallback_rt.restore_window_memory(reloaded_memory);
    let unrelated = [
        ("com.example.Browser", &browser),
        ("com.example.Mail", &mail),
    ];
    fallback_rt.backend.running_apps = Some(unrelated.iter().map(|(_, w)| w.app.clone()).collect());
    fallback_rt.backend.observation = Some(multi_app_observation(
        &unrelated,
        &fallback_rt.backend.frames,
        Some(&browser),
    ));
    fallback_rt.cycle(displays.clone(), &cancelled).unwrap();

    fallback_rt
        .backend
        .frames
        .insert(rex_lone.clone(), rect(200, 200, 800, 600));
    let with_rex = [
        ("com.example.Browser", &browser),
        ("com.example.Mail", &mail),
        (REX, &rex_lone),
    ];
    fallback_rt.backend.running_apps = Some(with_rex.iter().map(|(_, w)| w.app.clone()).collect());
    fallback_rt.backend.observation = Some(multi_app_observation(
        &with_rex,
        &fallback_rt.backend.frames,
        Some(&browser),
    ));
    fallback_rt.cycle(displays, &cancelled).unwrap();

    // Browser (2560x1440) split along its longer Horizontal side into 1280 + 1280; Mail stays 2560!
    assert_eq!(fallback_rt.backend.frames[&browser], rect(0, 0, 1280, 1440));
    assert_eq!(
        fallback_rt.backend.frames[&rex_lone],
        rect(1280, 0, 1280, 1440)
    );
    assert_eq!(fallback_rt.backend.frames[&mail], rect(2560, 0, 2560, 1440));
}

/// #785 & #825: floating windows restore both their remembered position and size
/// (clamped cleanly onto their workspace's display when oversized or off-edge).
#[test]
fn recalled_floating_window_restores_both_size_and_position_and_clamps_to_display() {
    let displays = outputs(); // main: (0, 0, 1000, 800)
    let cancelled = AtomicBool::new(false);
    let float_v1 = app_window(10, 1, 100);
    let custom_float = rect(180, 120, 740, 560);

    let mut rt = runtime(FakeBackend {
        frames: HashMap::from([(float_v1.clone(), rect(100, 100, 500, 400))]),
        focused: Some(float_v1.clone()),
        observation: Some(observation_for(
            "com.example.Notes",
            &float_v1,
            rect(100, 100, 500, 400),
        )),
        ..FakeBackend::default()
    });
    rt.restore_window_memory(WindowMemory::default());
    rt.memory.started_at = Some(rt.backend.now() - crate::app::memory::RECALL_WINDOW);
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.toggle_float(displays.clone(), &cancelled).unwrap();
    rt.backend.frames.insert(float_v1.clone(), custom_float);
    sync_and_settle(
        &mut rt,
        &[("com.example.Notes", &float_v1)],
        &float_v1,
        &displays,
    );

    // Quit and relaunch with a smaller initial frame (40, 40, 420, 310) on visible workspace 1.
    rt.backend.frames.remove(&float_v1);
    rt.backend.running_apps = Some(HashSet::new());
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.backend.advance(Duration::from_secs(3));
    let float_v2 = app_window(11, 2, 101);
    let small_reopen = rect(40, 40, 420, 310);
    rt.backend.frames.insert(float_v2.clone(), small_reopen);
    rt.backend.running_apps = Some(HashSet::from([float_v2.app.clone()]));
    rt.backend.observation = Some(observation_for(
        "com.example.Notes",
        &float_v2,
        small_reopen,
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();

    assert_eq!(
        rt.workspaces.floating_workspace_of(&float_v2),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(rt.backend.frames[&float_v2], custom_float);

    // Oversized remembered float (recorded on a larger external display) clamps inside 1000x800.
    let mut oversized_mem = WindowMemory::default();
    assert!(oversized_mem.record(
        "com.example.GiantFloat",
        vec![RememberedWindow {
            workspace: WorkspaceId::ONE,
            frame: rect(700, 500, 1600, 1200),
            floating: true,
            tile: None,
            document: None,
            title: None,
        }],
        1,
    ));
    let giant = app_window(30, 1, 300);
    let mut clamp_rt = runtime(FakeBackend {
        frames: HashMap::from([(giant.clone(), small_reopen)]),
        observation: Some(observation_for(
            "com.example.GiantFloat",
            &giant,
            small_reopen,
        )),
        ..FakeBackend::default()
    });
    clamp_rt.restore_window_memory(oversized_mem);
    clamp_rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(clamp_rt.backend.frames[&giant], rect(0, 0, 1000, 800));
}

#[test]
fn fixed_size_startup_splash_does_not_steal_tiled_recall_or_route() {
    let displays = outputs(); // main: 1000x800
    let cancelled = AtomicBool::new(false);
    let ws2 = WorkspaceId::TWO;

    // Settle a 70/30 [Editor, Sidebar] layout on workspace 2, routed there by bundle rule.
    let config = Config::parse(
        "version = 1
         [[rules]]
bundle_id = 'com.example.Editor'
action = 'route'
workspace = 2
         [[rules]]
bundle_id = 'com.example.Sidebar'
action = 'route'
workspace = 2",
    )
    .unwrap();
    let editor_v1 = app_window(10, 1, 100);
    let sidebar = app_window(20, 1, 200);
    let mut rt = runtime_with_config(FakeBackend::default(), config);
    rt.restore_window_memory(WindowMemory::default());
    rt.memory.started_at = Some(rt.backend.now() - crate::app::memory::RECALL_WINDOW);
    rt.switch(ws2, displays.clone(), &cancelled).unwrap();

    rt.backend
        .frames
        .insert(editor_v1.clone(), rect(0, 0, 500, 800));
    rt.backend
        .frames
        .insert(sidebar.clone(), rect(500, 0, 500, 800));
    let pair = [
        ("com.example.Editor", &editor_v1),
        ("com.example.Sidebar", &sidebar),
    ];
    rt.backend.focused = Some(editor_v1.clone());
    rt.backend.observation = Some(multi_app_observation(
        &pair,
        &rt.backend.frames,
        Some(&editor_v1),
    ));
    rt.cycle(displays.clone(), &cancelled).unwrap();
    rt.resize_focused_to(Axis::Horizontal, 700, displays.clone(), &cancelled)
        .unwrap();
    sync_and_settle(&mut rt, &pair, &editor_v1, &displays);

    // Switch to workspace 1; Editor quits and relaunches opening a fixed-size splash (400)
    // first, followed by its resizable main window (401).
    rt.switch(WorkspaceId::ONE, displays.clone(), &cancelled)
        .unwrap();
    rt.backend.frames.remove(&editor_v1);
    rt.backend.running_apps = Some(HashSet::from([sidebar.app.clone()]));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: Vec::new(),
    });
    rt.cycle(displays.clone(), &cancelled).unwrap();

    rt.backend.advance(Duration::from_secs(3));
    let splash = app_window(11, 2, 400);
    let editor_v2 = app_window(11, 2, 401);
    let splash_frame = rect(300, 250, 320, 200);
    let main_frame = rect(100, 80, 600, 500);
    rt.backend.frames.insert(splash.clone(), splash_frame);
    rt.backend.frames.insert(editor_v2.clone(), main_frame);
    rt.backend.running_apps = Some(HashSet::from([sidebar.app.clone(), editor_v2.app.clone()]));
    rt.backend.observation = Some(crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: editor_v2.app.clone(),
                bundle_id: "com.example.Editor".into(),
            },
            focused: Some(editor_v2.clone()),
            windows: vec![
                crate::ObservedWindow {
                    id: splash.clone(),
                    frame: splash_frame,
                    resizable: false,
                    document: None,
                    title: None,
                },
                crate::ObservedWindow {
                    id: editor_v2.clone(),
                    frame: main_frame,
                    resizable: true,
                    document: None,
                    title: None,
                },
            ],
        }],
    });
    rt.cycle(displays.clone(), &cancelled).unwrap();

    // Splash floated (routed to ws2 as first window), while editor_v2 STILL routed to ws2
    // as first tiled window AND claimed the tiled 70/30 memory entry!
    assert_eq!(rt.workspaces.floating_workspace_of(&splash), Some(ws2));
    assert_eq!(rt.workspaces.workspace_of(&editor_v2), Some(ws2));

    rt.switch(ws2, displays.clone(), &cancelled).unwrap();
    assert_eq!(rt.backend.frames[&editor_v2], rect(0, 0, 700, 800));
    assert_eq!(rt.backend.frames[&sidebar], rect(700, 0, 300, 800));
}

#[test]
fn newly_rule_floated_window_keeps_its_launch_size_instead_of_saved_tiled_frame() {
    let displays = outputs(); // main: (0, 0, 1000, 800)
    let cancelled = AtomicBool::new(false);
    let ws3 = WorkspaceId::new(3).unwrap();

    // Saved memory was tiled (floating: false) at fullscreen (0, 0, 1000, 800) on workspace 3.
    let mut mem = WindowMemory::default();
    assert!(mem.record(
        "com.example.App",
        vec![RememberedWindow {
            workspace: ws3,
            frame: rect(0, 0, 1000, 800),
            floating: false,
            tile: None,
            document: None,
            title: None,
        }],
        1,
    ));

    // User added a float rule before relaunching; reopened window opens at (120, 90, 480, 360).
    let config = Config::parse(
        "version = 1
[[rules]]
bundle_id = 'com.example.App'
action = 'float'",
    )
    .unwrap();
    let reopened = app_window(10, 1, 100);
    let launch_frame = rect(120, 90, 480, 360);
    let mut rt = runtime_with_config(
        FakeBackend {
            frames: HashMap::from([(reopened.clone(), launch_frame)]),
            observation: Some(observation_for("com.example.App", &reopened, launch_frame)),
            ..FakeBackend::default()
        },
        config,
    );
    rt.restore_window_memory(mem);
    rt.cycle(displays.clone(), &cancelled).unwrap();

    assert_eq!(rt.workspaces.floating_workspace_of(&reopened), Some(ws3));
    assert!(rt.parked.contains_key(&reopened));

    rt.switch(ws3, displays, &cancelled).unwrap();
    assert_eq!(rt.backend.frames[&reopened], launch_frame);
}

#[test]
fn non_resizable_float_preserves_its_fixed_dimensions_when_clamped_onto_display() {
    let displays = outputs(); // main: (0, 0, 1000, 800)
    let cancelled = AtomicBool::new(false);

    // Saved at (820, 650, 500, 420); reopens fixed-size at (50, 50, 340, 260).
    // Clamped onto 1000x800 keeping 340x260 -> x = min(820, 1000 - 340) = 660, y = min(650, 800 - 260) = 540.
    let mut mem = WindowMemory::default();
    assert!(mem.record(
        "com.example.Dialog",
        vec![RememberedWindow {
            workspace: WorkspaceId::ONE,
            frame: rect(820, 650, 500, 420),
            floating: true,
            tile: None,
            document: None,
            title: None,
        }],
        1,
    ));
    let dialog = app_window(10, 1, 100);
    let fixed_open = rect(50, 50, 340, 260);
    let mut obs = observation_for("com.example.Dialog", &dialog, fixed_open);
    if let crate::AppObservation::Complete { windows, .. } = &mut obs.applications[0] {
        windows[0].resizable = false;
    }
    let mut rt = runtime(FakeBackend {
        frames: HashMap::from([(dialog.clone(), fixed_open)]),
        observation: Some(obs),
        ..FakeBackend::default()
    });
    rt.restore_window_memory(mem);
    rt.cycle(displays, &cancelled).unwrap();

    assert_eq!(rt.backend.frames[&dialog], rect(660, 540, 340, 260));
    assert!(!rt.float_frames.contains_key(&dialog));
}

#[test]
fn overlong_neighbor_bundle_id_is_ignored_so_window_memory_stays_valid() {
    let displays = outputs();
    let valid = app_window(10, 1, 100);
    let overlong_win = app_window(20, 1, 200);
    let overlong_bundle = format!("com.example.{}", "x".repeat(260));

    let mut rt = runtime(FakeBackend {
        frames: HashMap::from([
            (valid.clone(), rect(0, 0, 500, 800)),
            (overlong_win.clone(), rect(500, 0, 500, 800)),
        ]),
        focused: Some(valid.clone()),
        ..FakeBackend::default()
    });
    rt.restore_window_memory(WindowMemory::default());
    let apps = [
        ("com.example.Valid", &valid),
        (overlong_bundle.as_str(), &overlong_win),
    ];
    sync_and_settle(&mut rt, &apps, &valid, &displays);

    rt.memory.memory.validate().unwrap();
    assert!(rt.memory.memory.get(&overlong_bundle).is_none());
    let entry = &rt.memory.memory.get("com.example.Valid").unwrap().windows[0];
    assert!(entry.tile.is_none());
}
