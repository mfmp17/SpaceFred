//! Non-activating click-through Ghost Slots overlay (`Spaceman Ghost Slots 1..8`).
//!
//! While a workspace `launch` rule or batch arrangement has a `PendingLaunch` in flight, Spaceman
//! reserves each arriving app's tile in the layout tree and draws a calm, recessed slot directly
//! over the desktop where that window will land. Every pointer event passes straight through
//! (`OverlayInput::None` at `GHOST_OVERLAY_LEVEL`, strictly below normal and floating app windows), and zero window titles or `AXDocument`
//! paths ever enter the model or view.
//!
//! | What changes                    | What moves                                    | Spring (duration / bounce) |
//! | ------------------------------- | --------------------------------------------- | -------------------------- |
//! | A ghost slot appears            | fades in and settles from `.985` scale        | `.14 / 0`                  |
//! | Its window arrives or expires   | fades out cleanly                             | `.11 / 0`                  |
//! | A sibling arrives and reflows   | remaining ghost slots glide to their new rect | `.20 / 0`                  |
//! | Waiting on launch               | status dot breathes softly                    | `2.4 s` opacity loop       |
//!
//! Under Reduce Motion nothing scales, glides across frames, or pulses: slots cross-fade in place.

mod backdrop;
mod card;
pub mod look;
mod stage;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use rune::{
    Cx, DisplayTarget, El, KeyPolicy, NativeDisplayId, OverlayHandle, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, Tx, el,
};
use spaceman::{
    Rect, WorkspaceId,
    app::{UiAgentSnapshot, UiGhostDisplay, UiGhostSlot},
    macos::GHOST_OVERLAY_LEVEL,
};

#[allow(unused_imports)]
pub use card::{app_icon_el, ghost_display_el, ghost_slot_el};
pub use look::{ENTER, EXIT, HUE, Palette, RADIUS, REST_SCALE, TRAVEL};
pub(crate) use stage::{GhostPreview, multi_scene, single_scene, stage};

use crate::{
    apps,
    hud::Icons,
    overlay::{self, DISPLAY_CHECK, GHOST_PANEL_NAMES, PanelAction, REVEAL_FADE},
};

/// What a reserved ghost slot is waiting on. Title-free by construction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GhostStatus {
    /// Standard slot status: `"Launching…"`.
    #[default]
    Launching,
    /// Single-app workspace `launch` slot (`[[workspaces]] launch = "<bundle_id>"`).
    LaunchingWorkspace,
    /// Relaunch / arrangement slot waiting for the app's initial window.
    #[allow(dead_code)]
    Waiting,
}

impl GhostStatus {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Launching | Self::LaunchingWorkspace => "Launching…",
            Self::Waiting => "Waiting for window…",
        }
    }

    pub(super) const fn is_hero_launch(self) -> bool {
        matches!(self, Self::LaunchingWorkspace)
    }
}

/// One title-free ghost slot reserved in a display's layout while an app launch is in flight.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GhostSlot {
    /// Stable slot key so remaining ghost slots glide smoothly when a sibling window lands.
    pub key: u64,
    /// Target application bundle identifier (never a window title or document path).
    pub bundle_id: String,
    /// Reserved frame in global screen coordinates.
    pub frame: Rect,
    /// Current launch status shown beneath the app display name.
    pub status: GhostStatus,
}

impl From<UiGhostSlot> for GhostSlot {
    fn from(slot: UiGhostSlot) -> Self {
        Self {
            key: slot.key,
            bundle_id: slot.bundle_id,
            frame: slot.frame,
            status: if slot.single {
                GhostStatus::LaunchingWorkspace
            } else {
                GhostStatus::Launching
            },
        }
    }
}

impl From<UiGhostDisplay> for GhostDisplay {
    fn from(display: UiGhostDisplay) -> Self {
        Self {
            display_id: display.display_id,
            screen: display.screen,
            workspace: display.workspace,
            slots: display.slots.into_iter().map(GhostSlot::from).collect(),
        }
    }
}

/// Active ghost slots on a single display, paired with the display's global bounds.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GhostDisplay {
    pub display_id: String,
    pub screen: Rect,
    pub workspace: Option<WorkspaceId>,
    pub slots: Vec<GhostSlot>,
}

/// Responsive layout tier for a ghost slot so narrow or short tiles scale down cleanly without
/// awkward wrapping or clipped subtitles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotTier {
    /// Full-desk or large primary slot (`>= 720 × 480`).
    Hero,
    /// Standard tiled half or quarter slot (`>= 210 × 175`).
    Regular,
    /// Narrow or short tile (`>= 112 × 96`): smaller icon + app name, subtitle & hint hidden.
    Compact,
    /// Very narrow strip or tiny tile (`< 112` wide or `< 96` tall): icon only, no text.
    Micro,
}

impl SlotTier {
    #[must_use]
    pub fn classify(width: f32, height: f32) -> Self {
        if width >= 720.0 && height >= 480.0 {
            Self::Hero
        } else if width >= 210.0 && height >= 175.0 {
            Self::Regular
        } else if width >= 112.0 && height >= 96.0 {
            Self::Compact
        } else {
            Self::Micro
        }
    }

    #[must_use]
    pub fn icon_size(self, width: f32, height: f32) -> f32 {
        match self {
            Self::Hero => 64.0,
            Self::Regular => {
                if width.min(height) >= 330.0 {
                    48.0
                } else {
                    40.0
                }
            }
            Self::Compact => 28.0,
            Self::Micro => (width.min(height) * 0.44).clamp(16.0, 24.0),
        }
    }

    #[must_use]
    pub const fn shows_title(self) -> bool {
        !matches!(self, Self::Micro)
    }

    #[must_use]
    pub const fn shows_status(self) -> bool {
        matches!(self, Self::Hero | Self::Regular)
    }
}

/// Converts a global `GhostSlot` frame on `screen` into display-local `(x, y, width, height)`.
#[must_use]
pub const fn local_rect(slot: &GhostSlot, screen: Rect) -> (f32, f32, f32, f32) {
    overlay::local_rect(slot.frame, screen)
}

/// Human-friendly fallback app name when an app bundle is not installed on the current machine.
#[must_use]
pub fn friendly_fallback_name(bundle_id: &str) -> String {
    match bundle_id {
        "com.apple.Notes" => "Notes".to_owned(),
        "com.brave.Browser" => "Brave".to_owned(),
        "com.tinyspeck.slackmacgap" => "Slack".to_owned(),
        "com.mitchellh.ghostty" => "Ghostty".to_owned(),
        "com.apple.MobileSMS" => "Messages".to_owned(),
        "com.apple.Safari" => "Safari".to_owned(),
        "com.apple.Terminal" => "Terminal".to_owned(),
        "com.apple.mail" => "Mail".to_owned(),
        "com.apple.iCal" => "Calendar".to_owned(),
        "com.apple.finder" => "Finder".to_owned(),
        _ => apps::fallback_name(bundle_id),
    }
}

/// Resolves an app's display name from `names` (keeping concise canonical names where macOS
/// appends `" Browser"`), falling back to [`friendly_fallback_name`].
#[must_use]
pub fn display_name_for(bundle_id: &str, names: &HashMap<String, String>) -> String {
    match names.get(bundle_id).map(String::as_str) {
        Some("Brave Browser") => "Brave".to_owned(),
        Some(found) if !found.is_empty() && found != apps::fallback_name(bundle_id) => {
            found.to_owned()
        }
        _ => friendly_fallback_name(bundle_id),
    }
}

#[derive(Default)]
struct PanelState {
    display: Option<u32>,
    content: Option<GhostDisplay>,
    icons: Icons,
    names: HashMap<String, String>,
    visible: bool,
    reduce_motion: bool,
    topology_poll: Option<Arc<dyn Fn() + Send + Sync>>,
    watch_topology: bool,
}

impl PanelState {
    fn apply(
        &mut self,
        next: Option<(GhostDisplay, u32, Icons, HashMap<String, String>)>,
        connected_ids: &[u32],
        reduce_motion: bool,
        watch_topology: bool,
    ) -> PanelAction {
        self.watch_topology = watch_topology;
        match next {
            Some((content, display, icons, names)) if !content.slots.is_empty() => {
                let retarget = self.display != Some(display);
                let was_visible = self.visible;
                if was_visible
                    && !retarget
                    && self.content.as_ref() == Some(&content)
                    && self.reduce_motion == reduce_motion
                {
                    return PanelAction::Noop;
                }
                self.display = Some(display);
                self.content = Some(content);
                self.icons = icons;
                self.names = names;
                self.visible = true;
                self.reduce_motion = reduce_motion;
                let instant = !was_visible || retarget || reduce_motion;
                if was_visible {
                    PanelAction::Update {
                        display,
                        retarget,
                        instant,
                    }
                } else {
                    PanelAction::Show {
                        display,
                        retarget,
                        instant,
                    }
                }
            }
            _ => {
                if !self.visible {
                    return PanelAction::Noop;
                }
                let disconnected = self.display.is_some_and(|id| !connected_ids.contains(&id));
                self.visible = false;
                self.display = None;
                self.reduce_motion = reduce_motion;
                if disconnected {
                    self.content = None;
                }
                PanelAction::Hide {
                    instant: reduce_motion || disconnected,
                }
            }
        }
    }
}

struct SharedGhostPanels {
    panels: Vec<OverlayHandle<PanelState>>,
    assigned: Vec<Option<u32>>,
    desired: Vec<GhostDisplay>,
    suppressed: bool,
    catalog: apps::Catalog,
    last_connected: HashMap<String, u32>,
}

/// Main-thread driver managing a pool of non-activating click-through Ghost Slot panels across
/// connected displays, ready to receive active `PendingLaunch` reservations from `UiBridge`.
#[derive(Clone)]
pub struct GhostOverlayDriver {
    shared: Arc<Mutex<SharedGhostPanels>>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn install<S: 'static>(
    app: &mut rune::App<S>,
    shared_apps: apps::SharedCatalog,
) -> GhostOverlayDriver {
    let panels: Vec<OverlayHandle<PanelState>> = GHOST_PANEL_NAMES
        .iter()
        .enumerate()
        .map(|(index, &name)| {
            let mut spec = OverlaySpec::new(name, (800.0, 600.0), panel_view)
                .options(OverlayOptions {
                    placement: Some(OverlayPlacement::FullScreen),
                    input: OverlayInput::None,
                    keys: KeyPolicy::None,
                    prewarm: false,
                    ..Default::default()
                })
                .macos_level(GHOST_OVERLAY_LEVEL as isize)
                .animate_reveal()
                .release_gpu_when_hidden();
            if index == 0 {
                spec = spec.poll(topology_poll);
            }
            app.overlay(spec, PanelState::default())
        })
        .collect();
    let assigned = vec![None; panels.len()];
    let first = panels.first().cloned();
    let driver = GhostOverlayDriver {
        shared: Arc::new(Mutex::new(SharedGhostPanels {
            panels,
            assigned,
            desired: Vec::new(),
            suppressed: false,
            catalog: apps::Catalog::with_shared(shared_apps),
            last_connected: HashMap::new(),
        })),
    };
    if let Some(first) = first {
        let poll_driver = driver.clone();
        first.update(move |state, _| {
            state.topology_poll = Some(Arc::new(move || poll_driver.recheck_topology()));
        });
    }
    driver
}

/// Forwards bridge Ghost Slot news and suppression state (`switcher_open`, paused, untrusted)
/// to `driver`, skipping work when nothing changed.
pub fn sync_live(
    driver: Option<&GhostOverlayDriver>,
    news: Option<Vec<UiGhostDisplay>>,
    switcher_open: bool,
    agent: Option<&UiAgentSnapshot>,
) {
    let Some(driver) = driver else {
        return;
    };
    let suppressed = switcher_open
        || agent.is_some_and(|snapshot| !snapshot.automatic || !snapshot.accessibility);
    driver.apply(
        news.map(|list| list.into_iter().map(GhostDisplay::from).collect()),
        suppressed,
    );
}

impl GhostOverlayDriver {
    /// Applies the active ghost-slot reservations and suppression state on the main thread.
    pub fn apply(&self, next: Option<Vec<GhostDisplay>>, suppressed: bool) {
        {
            let Ok(shared) = self.shared.lock() else {
                return;
            };
            if next.is_none() && shared.suppressed == suppressed {
                return;
            }
        }
        let connected = overlay::display_ids();
        let reduce_motion = overlay::reduce_motion();
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        if let Some(displays) = next {
            shared.desired = displays;
        }
        shared.suppressed = suppressed;
        shared.last_connected.clone_from(&connected);
        self.reconcile_locked(&mut shared, &connected, reduce_motion);
    }

    fn recheck_topology(&self) {
        let connected = overlay::display_ids();
        let reduce_motion = overlay::reduce_motion();
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        if shared.last_connected == connected {
            return;
        }
        shared.last_connected.clone_from(&connected);
        self.reconcile_locked(&mut shared, &connected, reduce_motion);
    }

    fn reconcile_locked(
        &self,
        shared: &mut SharedGhostPanels,
        connected: &HashMap<String, u32>,
        reduce_motion: bool,
    ) {
        let mut by_native: HashMap<u32, GhostDisplay> = HashMap::new();
        let mut wanted: Vec<u32> = Vec::new();
        let active_desired = if shared.suppressed {
            &[][..]
        } else {
            shared.desired.as_slice()
        };
        for display in active_desired {
            if display.slots.is_empty() {
                continue;
            }
            if let Some(&native) = connected.get(&display.display_id)
                && !by_native.contains_key(&native)
            {
                wanted.push(native);
                by_native.insert(native, display.clone());
            }
        }
        let watch_topology = !wanted.is_empty();
        let connected_ids: Vec<u32> = connected.values().copied().collect();
        let next_assigned = overlay::assign_panels(&shared.assigned, &wanted);
        shared.assigned.clone_from(&next_assigned);

        for (index, (handle, target)) in shared
            .panels
            .clone()
            .into_iter()
            .zip(next_assigned)
            .enumerate()
        {
            let payload = target.and_then(|native| {
                let content = by_native.remove(&native)?;
                let bundles: Vec<String> =
                    content.slots.iter().map(|s| s.bundle_id.clone()).collect();
                let (icons, names) = shared.catalog.large_icons_and_names(bundles.iter());
                Some((content, native, icons, names))
            });
            let panel = handle.clone();
            let panel_connected = connected_ids.clone();
            let watch = index == 0 && watch_topology;
            handle.update_if(move |state, tx| {
                let was_watching = state.watch_topology;
                let action = state.apply(payload, &panel_connected, reduce_motion, watch);
                if watch && (!was_watching || action != PanelAction::Noop) {
                    tx.wake_after(DISPLAY_CHECK);
                }
                match action {
                    PanelAction::Noop => false,
                    PanelAction::Show {
                        display,
                        retarget,
                        instant,
                    } => {
                        if retarget {
                            panel.set_display(DisplayTarget::Native(NativeDisplayId::MacOS(
                                display,
                            )));
                        }
                        if instant {
                            tx.instant();
                        }
                        if reduce_motion {
                            panel.show();
                        } else {
                            panel.fade_in(REVEAL_FADE);
                        }
                        true
                    }
                    PanelAction::Update {
                        display,
                        retarget,
                        instant,
                    } => {
                        if retarget {
                            panel.set_display(DisplayTarget::Native(NativeDisplayId::MacOS(
                                display,
                            )));
                        }
                        if instant {
                            tx.instant();
                        }
                        true
                    }
                    PanelAction::Hide { instant } => {
                        if instant {
                            tx.instant();
                            panel.hide();
                        } else {
                            panel.fade_out(look::LEAVE_FADE);
                        }
                        false
                    }
                }
            });
        }
    }
}

fn topology_poll(state: &mut PanelState, _clock: f64, tx: &mut Tx) -> bool {
    if !state.watch_topology {
        return false;
    }
    if let Some(check) = state.topology_poll.clone() {
        check();
    }
    if state.watch_topology {
        tx.wake_after(DISPLAY_CHECK);
    }
    false
}

fn panel_view(state: &PanelState, cx: &mut Cx<PanelState>) -> El {
    if state.reduce_motion {
        cx.reduced_motion(true);
    }
    let hair = 1.0 / cx.env().scale;
    let pal = Palette::new(cx.system_dark());
    let content = state.content.as_ref().map(|display| {
        ghost_display_el(
            display,
            &state.icons,
            &state.names,
            hair,
            pal,
            state.reduce_motion,
        )
    });
    el().key("ghost-slots-overlay")
        .w_full()
        .h_full()
        .a11y_hidden()
        .children(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn slot(key: u64, bundle_id: &str, frame: Rect) -> GhostSlot {
        GhostSlot {
            key,
            bundle_id: bundle_id.to_owned(),
            frame,
            status: GhostStatus::Launching,
        }
    }

    #[test]
    fn local_rect_translates_negative_and_positive_display_origins() {
        let portrait_left = rect(-1440, -320, 1440, 2560);
        let tile = slot(7, "com.apple.Notes", rect(-720, -280, 700, 1200));
        assert_eq!(
            local_rect(&tile, portrait_left),
            (720.0, 40.0, 700.0, 1200.0)
        );
    }

    #[test]
    fn slot_tier_scales_down_and_hides_subtitle_on_compact_and_micro_tiles() {
        assert_eq!(SlotTier::classify(1256.0, 748.0), SlotTier::Hero);
        assert!(SlotTier::Hero.shows_title() && SlotTier::Hero.shows_status());

        assert_eq!(SlotTier::classify(307.0, 369.0), SlotTier::Regular);
        assert!(SlotTier::Regular.shows_title() && SlotTier::Regular.shows_status());

        let compact = SlotTier::classify(160.0, 360.0);
        assert_eq!(compact, SlotTier::Compact);
        assert_eq!(compact.icon_size(160.0, 360.0), 28.0);
        assert!(compact.shows_title() && !compact.shows_status());

        let micro = SlotTier::classify(92.0, 140.0);
        assert_eq!(micro, SlotTier::Micro);
        assert!(!micro.shows_title() && !micro.shows_status());
        assert!(micro.icon_size(92.0, 140.0) <= 24.0);
    }

    #[test]
    fn ui_ghost_display_converts_single_and_multi_slot_statuses_cleanly() {
        let converted = GhostDisplay::from(UiGhostDisplay {
            display_id: "main".to_owned(),
            screen: rect(0, 0, 1280, 800),
            workspace: Some(WorkspaceId::TWO),
            slots: vec![
                UiGhostSlot {
                    key: 1,
                    bundle_id: "com.tinyspeck.slackmacgap".to_owned(),
                    frame: rect(0, 0, 1280, 800),
                    single: true,
                },
                UiGhostSlot {
                    key: 2,
                    bundle_id: "com.apple.Notes".to_owned(),
                    frame: rect(640, 0, 640, 800),
                    single: false,
                },
            ],
        });
        assert_eq!(converted.slots[0].status, GhostStatus::LaunchingWorkspace);
        assert_eq!(converted.slots[1].status, GhostStatus::Launching);
    }

    #[test]
    fn display_names_are_clean_and_title_free() {
        let mut names = HashMap::new();
        names.insert("com.brave.Browser".to_owned(), "Brave Browser".to_owned());
        assert_eq!(display_name_for("com.brave.Browser", &names), "Brave");
        assert_eq!(
            display_name_for("com.tinyspeck.slackmacgap", &names),
            "Slack"
        );
        assert_eq!(display_name_for("com.apple.MobileSMS", &names), "Messages");
    }

    #[test]
    fn panel_state_springs_same_display_reflow_and_snaps_across_displays_or_reduce_motion() {
        let screen_a = rect(0, 0, 1280, 800);
        let screen_b = rect(1280, 0, 1280, 800);
        let two_slots = GhostDisplay {
            display_id: "a".to_owned(),
            screen: screen_a,
            workspace: Some(WorkspaceId::THREE),
            slots: vec![
                slot(1, "com.apple.Notes", rect(644, 40, 624, 369)),
                slot(2, "com.tinyspeck.slackmacgap", rect(644, 419, 624, 369)),
            ],
        };
        let reflowed_one_slot = GhostDisplay {
            slots: vec![slot(
                2,
                "com.tinyspeck.slackmacgap",
                rect(644, 40, 624, 748),
            )],
            ..two_slots.clone()
        };
        let other_screen = GhostDisplay {
            display_id: "b".to_owned(),
            screen: screen_b,
            workspace: Some(WorkspaceId::TWO),
            slots: vec![slot(
                9,
                "com.tinyspeck.slackmacgap",
                rect(1292, 40, 1256, 748),
            )],
        };

        let connected = [1, 2];
        let mut state = PanelState::default();
        assert_eq!(
            state.apply(None, &connected, false, false),
            PanelAction::Noop
        );
        assert_eq!(
            state.apply(
                Some((two_slots.clone(), 1, Icons::new(), HashMap::new())),
                &connected,
                false,
                true
            ),
            PanelAction::Show {
                display: 1,
                retarget: true,
                instant: true
            }
        );
        assert_eq!(
            state.apply(
                Some((two_slots, 1, Icons::new(), HashMap::new())),
                &connected,
                false,
                true
            ),
            PanelAction::Noop
        );
        assert_eq!(
            state.apply(
                Some((reflowed_one_slot.clone(), 1, Icons::new(), HashMap::new())),
                &connected,
                false,
                true
            ),
            PanelAction::Update {
                display: 1,
                retarget: false,
                instant: false
            }
        );
        assert_eq!(
            state.apply(
                Some((reflowed_one_slot, 1, Icons::new(), HashMap::new())),
                &connected,
                true,
                true
            ),
            PanelAction::Update {
                display: 1,
                retarget: false,
                instant: true
            }
        );
        assert_eq!(
            state.apply(
                Some((other_screen.clone(), 2, Icons::new(), HashMap::new())),
                &connected,
                false,
                true
            ),
            PanelAction::Update {
                display: 2,
                retarget: true,
                instant: true
            }
        );
        assert_eq!(
            state.apply(None, &connected, false, false),
            PanelAction::Hide { instant: false }
        );
        assert!(state.content.is_some());

        let _ = state.apply(
            Some((other_screen, 2, Icons::new(), HashMap::new())),
            &connected,
            false,
            true,
        );
        assert_eq!(
            state.apply(None, &[1], false, false),
            PanelAction::Hide { instant: true }
        );
        assert!(state.content.is_none());
    }
}
