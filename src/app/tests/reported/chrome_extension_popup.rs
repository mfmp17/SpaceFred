//! #485: Chromium browser extension pop-out windows (such as Bitwarden's prompt window in
//! Google Chrome or Brave) expose enabled fullscreen and zoom buttons and a settable size, so
//! title-bar buttons alone classify them as primary windows and split the main browser tile.
//! Spaceman distinguishes them structurally via `AXTitleUIElement` (present on Chromium
//! `TYPE_POPUP` / `TYPE_APP_POPUP` windows, absent on `NSWindowTitleHidden` tabbed browser and
//! PWA windows, with undocked `devtools://` windows excluded) so extension popups float at their
//! native size by default, normal browser windows and extension tabs continue to tile cleanly,
//! explicit `action = "tile"` rules can still override, and no window title or `AXDocument` URL
//! leaks into state, debug, or serialized observations.

use std::sync::Arc;

use super::super::*;
use crate::macos::classify::{
    DialogHint, TitleBar, TitleButton, WindowSubrole, is_chromium_popup, is_dialog,
};

const CHROME: &str = "com.google.Chrome";
const BRAVE: &str = "com.brave.Browser";
const BITWARDEN_TITLE: &str = "Extension: (Bitwarden Password Manager) - Bitwarden — Google Chrome";
const BITWARDEN_DOC: &str =
    "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html?uilocation=popout";

/// Builds an [`ObservedWindow`] classified through [`is_dialog`] and [`is_chromium_popup`],
/// matching [`crate::macos::observe_window`] for a Chromium `AXStandardWindow` with enabled
/// close, fullscreen, and zoom buttons and settable `AXSize`.
fn chromium_window(
    bundle_id: &str,
    id: crate::PhysicalWindowId,
    frame: crate::Rect,
    title_ui_element: bool,
    title: Option<&str>,
    document: Option<&str>,
) -> crate::ObservedWindow {
    let bar = TitleBar {
        fullscreen: TitleButton::Enabled,
        zoom: TitleButton::Enabled,
        close: TitleButton::Enabled,
    };
    let hint = DialogHint {
        browser_popup: is_chromium_popup(bundle_id, title_ui_element, document),
        ..DialogHint::default()
    };
    let dialog = is_dialog(false, WindowSubrole::Standard, false, bar, hint);
    crate::ObservedWindow {
        id,
        frame,
        resizable: !dialog,
        title: title.map(Arc::from),
        document: document.map(Arc::from),
    }
}

fn app_observation(
    bundle_id: &str,
    app: &AppInstanceId,
    focused: Option<&crate::PhysicalWindowId>,
    windows: Vec<crate::ObservedWindow>,
) -> crate::NativeObservation {
    crate::NativeObservation {
        cycle: 0,
        mouse_down: false,
        applications: vec![crate::AppObservation::Complete {
            app: crate::ObservedApplication {
                id: app.clone(),
                bundle_id: bundle_id.into(),
            },
            focused: focused.cloned(),
            windows,
        }],
    }
}

#[test]
fn bitwarden_extension_popup_floats_by_default_leaving_main_browser_tiled() {
    let main_win = window(10);
    let popup_win = window(11);
    let main_initial = frame(40);
    let popup_frame = crate::Rect {
        x: 420,
        y: 120,
        width: 480,
        height: 570,
    };
    let cancelled = AtomicBool::new(false);

    // Step 1: One normal Chrome window tiled alone on Workspace 1.
    let main_obs = chromium_window(
        CHROME,
        main_win.clone(),
        main_initial,
        false,
        Some("Login — Example - Google Chrome"),
        Some("https://example.com/login"),
    );
    assert!(
        main_obs.resizable,
        "normal Chrome window must classify as primary"
    );
    let mut runtime = runtime(FakeBackend {
        frames: [(main_win.clone(), main_initial)].into(),
        focused: Some(main_win.clone()),
        frontmost: Some(main_win.app.clone()),
        running_apps: Some([main_win.app.clone()].into()),
        observation: Some(app_observation(
            CHROME,
            &main_win.app,
            Some(&main_win),
            vec![main_obs],
        )),
        ..FakeBackend::default()
    });
    runtime.cycle(outputs(), &cancelled).unwrap();

    let full_screen = outputs().main().frame;
    assert_eq!(
        runtime.workspaces.workspace_of(&main_win),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.backend.frames[&main_win], full_screen);

    // Step 2: Bitwarden triggers its 480x570 extension popup window in Chrome.
    runtime.backend.calls.clear();
    runtime
        .backend
        .frames
        .insert(popup_win.clone(), popup_frame);
    runtime.backend.focused = Some(popup_win.clone());
    let main_tiled_obs = chromium_window(
        CHROME,
        main_win.clone(),
        full_screen,
        false,
        Some("Login — Example - Google Chrome"),
        Some("https://example.com/login"),
    );
    let popup_obs = chromium_window(
        CHROME,
        popup_win.clone(),
        popup_frame,
        true,
        Some(BITWARDEN_TITLE),
        Some(BITWARDEN_DOC),
    );
    assert!(
        !popup_obs.resizable,
        "Chrome extension popup must classify as a dialog/popup"
    );
    let snapshot = app_observation(
        CHROME,
        &main_win.app,
        Some(&popup_win),
        vec![main_tiled_obs.clone(), popup_obs.clone()],
    );
    runtime.backend.observation = Some(snapshot.clone());
    runtime.cycle(outputs(), &cancelled).unwrap();

    // Main Chrome window remains tiled at full display height; popup floats untouched at 480x570.
    assert_eq!(
        runtime.workspaces.workspace_of(&main_win),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.workspaces.floating_workspace_of(&main_win), None);
    assert_eq!(
        runtime.backend.frames[&main_win], full_screen,
        "main Chrome window must not be split when extension popup opens"
    );
    assert_eq!(runtime.workspaces.workspace_of(&popup_win), None);
    assert_eq!(
        runtime.workspaces.floating_workspace_of(&popup_win),
        Some(WorkspaceId::ONE)
    );
    assert_eq!(runtime.backend.frames[&popup_win], popup_frame);
    assert!(
        !runtime
            .backend
            .calls
            .iter()
            .any(|call| matches!(call, BackendCall::Apply(win, _) if win == &popup_win)),
        "popup window must never receive tiled frame writes"
    );

    // Step 3: Switching workspaces parks and restores both windows cleanly, keeping popup size.
    runtime
        .switch(WorkspaceId::TWO, outputs(), &cancelled)
        .unwrap();
    assert!(runtime.parked.contains_key(&main_win));
    assert!(runtime.parked.contains_key(&popup_win));

    // Privacy check: neither title nor `chrome-extension://` document leaks into debug,
    // serialized observations, workspace state, or parked-window recovery metadata.
    for artifact in [
        format!("{popup_obs:?}"),
        format!("{snapshot:?}"),
        serde_json::to_string(&popup_obs).unwrap(),
        serde_json::to_string(&snapshot).unwrap(),
        serde_json::to_string(&runtime.backend.workspace_state).unwrap(),
        serde_json::to_string(&runtime.backend.persisted.iter().collect::<Vec<_>>()).unwrap(),
        format!("{:?}", runtime.backend.persisted),
    ] {
        assert!(
            !artifact.contains("Bitwarden"),
            "leaked title in {artifact}"
        );
        assert!(
            !artifact.contains("nngceckbapebfimnlniiiahkandclblb"),
            "leaked extension document in {artifact}"
        );
        assert!(
            !artifact.contains("chrome-extension://"),
            "leaked URL scheme in {artifact}"
        );
    }

    runtime
        .switch(WorkspaceId::ONE, outputs(), &cancelled)
        .unwrap();
    assert!(!runtime.parked.contains_key(&popup_win));
    assert_eq!(runtime.backend.frames[&popup_win], popup_frame);
    assert_eq!(runtime.backend.frames[&main_win], full_screen);

    // Step 4: Popup closes ~8 seconds later; float retires cleanly with zero layout churn.
    runtime.backend.advance(Duration::from_secs(8));
    runtime.backend.frames.remove(&popup_win);
    runtime.backend.focused = Some(main_win.clone());
    runtime.backend.observation = Some(app_observation(
        CHROME,
        &main_win.app,
        Some(&main_win),
        vec![main_tiled_obs],
    ));
    runtime.cycle(outputs(), &cancelled).unwrap();
    assert_eq!(runtime.workspaces.floating_workspace_of(&popup_win), None);
    assert_eq!(runtime.backend.frames[&main_win], full_screen);
}

#[test]
fn normal_chrome_and_brave_windows_and_extension_tabs_still_tile_cleanly() {
    let cancelled = AtomicBool::new(false);

    for bundle_id in [CHROME, BRAVE] {
        let first = window(20);
        let second = window(21);
        let devtools = window(22);

        // Even when the second normal browser window's active tab is an extension page
        // (`chrome-extension://...`), `title_ui_element` is false on `TYPE_NORMAL` windows,
        // and undocked DevTools (`devtools://`) is excluded, so all three tile cleanly.
        let obs_first = chromium_window(
            bundle_id,
            first.clone(),
            frame(40),
            false,
            Some("Docs"),
            Some("https://example.com/docs"),
        );
        let obs_second = chromium_window(
            bundle_id,
            second.clone(),
            frame(520),
            false,
            Some("Bitwarden Vault Tab"),
            Some(BITWARDEN_DOC),
        );
        let obs_devtools = chromium_window(
            bundle_id,
            devtools.clone(),
            frame(760),
            true,
            Some("DevTools - example.com/docs"),
            Some("devtools://devtools/bundled/devtools_app.html"),
        );
        let mut runtime = runtime(FakeBackend {
            frames: [
                (first.clone(), frame(40)),
                (second.clone(), frame(520)),
                (devtools.clone(), frame(760)),
            ]
            .into(),
            focused: Some(devtools.clone()),
            frontmost: Some(first.app.clone()),
            observation: Some(app_observation(
                bundle_id,
                &first.app,
                Some(&devtools),
                vec![obs_first, obs_second, obs_devtools],
            )),
            ..FakeBackend::default()
        });
        runtime.cycle(outputs(), &cancelled).unwrap();

        for tiled_win in [&first, &second, &devtools] {
            assert_eq!(
                runtime.workspaces.workspace_of(tiled_win),
                Some(WorkspaceId::ONE),
                "{bundle_id} window {tiled_win:?} must tile"
            );
            assert_eq!(runtime.workspaces.floating_workspace_of(tiled_win), None);
        }
    }
}

#[test]
fn explicit_tile_rule_overrides_default_popup_float() {
    let cancelled = AtomicBool::new(false);
    let main_win = window(30);
    let popup_win = window(31);
    let popup_frame = crate::Rect {
        x: 420,
        y: 120,
        width: 480,
        height: 570,
    };

    for rule_toml in [
        "version = 1\n[[rules]]\nbundle_id = 'com.google.Chrome'\ntitle_contains = 'Bitwarden'\naction = 'tile'\n",
        "version = 1\n[[rules]]\nbundle_id = 'com.google.Chrome'\naction = 'tile'\n",
    ] {
        let obs_main = chromium_window(
            CHROME,
            main_win.clone(),
            frame(40),
            false,
            Some("Main - Google Chrome"),
            Some("https://example.com"),
        );
        let obs_popup = chromium_window(
            CHROME,
            popup_win.clone(),
            popup_frame,
            true,
            Some(BITWARDEN_TITLE),
            Some(BITWARDEN_DOC),
        );
        assert!(!obs_popup.resizable);

        let mut runtime = runtime_with_config(
            FakeBackend {
                frames: [
                    (main_win.clone(), frame(40)),
                    (popup_win.clone(), popup_frame),
                ]
                .into(),
                focused: Some(popup_win.clone()),
                frontmost: Some(popup_win.app.clone()),
                observation: Some(app_observation(
                    CHROME,
                    &main_win.app,
                    Some(&popup_win),
                    vec![obs_main, obs_popup],
                )),
                ..FakeBackend::default()
            },
            Config::parse(rule_toml).unwrap(),
        );
        runtime.cycle(outputs(), &cancelled).unwrap();

        assert_eq!(
            runtime.workspaces.workspace_of(&main_win),
            Some(WorkspaceId::ONE)
        );
        assert_eq!(
            runtime.workspaces.workspace_of(&popup_win),
            Some(WorkspaceId::ONE),
            "explicit action = 'tile' rule must override popup float ({rule_toml})"
        );
        assert_eq!(runtime.workspaces.floating_workspace_of(&popup_win), None);
        assert!(
            runtime
                .backend
                .calls
                .iter()
                .any(|call| matches!(call, BackendCall::Apply(win, _) if win == &popup_win)),
            "explicitly tiled popup must receive tile placement"
        );

        // Toggle Float still floats it by hand when requested.
        runtime.toggle_float(outputs(), &cancelled).unwrap();
        assert_eq!(runtime.workspaces.workspace_of(&popup_win), None);
        assert_eq!(
            runtime.workspaces.floating_workspace_of(&popup_win),
            Some(WorkspaceId::ONE)
        );
    }
}
