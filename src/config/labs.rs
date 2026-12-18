//! `[labs]`: experimental features, each behind its own switch and off by default.

use serde::{Deserialize, Serialize};

/// Single source of truth for active `[labs]` switches: generates `RawLabs`, `LabsConfig`,
/// `LabsDoc`, `LabFeature`, `LabFeature::ALL`, `LabFeature::key`, `LabFeature::parse`, and
/// `From<RawLabs> for LabsConfig`.
macro_rules! define_labs {
    (
        active: [
            $(
                $(#[$doc:meta])*
                $variant:ident => $field:ident ($key:literal)
            ),+ $(,)?
        ],
        retired: [
            $(
                $(#[$retired_doc:meta])*
                $retired_vis:vis $retired_field:ident
            ),* $(,)?
        ]
    ) => {
        /// The `[labs]` table as parsed from `config.toml`, accepting both active and retired Lab
        /// keys under `deny_unknown_fields` so existing configs continue to load cleanly.
        #[derive(Default, Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        pub(crate) struct RawLabs {
            $(
                #[serde(default)]
                pub(crate) $field: bool,
            )+
            $(
                $(#[$retired_doc])*
                #[serde(default)]
                $retired_vis $retired_field: bool,
            )*
        }

        impl From<RawLabs> for LabsConfig {
            fn from(raw: RawLabs) -> Self {
                Self {
                    $( $field: raw.$field, )+
                }
            }
        }

        /// The `[labs]` table: experimental features, each behind its own switch and off by default.
        /// With every switch off Spaceman behaves exactly as if Labs did not exist.
        ///
        /// Deserializes through [`RawLabs`] so retired keys in existing `config.toml` files load
        /// cleanly without affecting equality or serialization.
        #[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
        #[serde(from = "RawLabs")]
        pub struct LabsConfig {
            $(
                $(#[$doc])*
                pub $field: bool,
            )+
        }

        impl LabsConfig {
            /// Builds a [`LabsConfig`] by asking `enabled` for each [`LabFeature`].
            #[must_use]
            pub fn from_fn(mut enabled: impl FnMut(LabFeature) -> bool) -> Self {
                Self {
                    $( $field: enabled(LabFeature::$variant), )+
                }
            }

            /// Whether `feature`'s switch is on.
            #[must_use]
            pub const fn enabled(self, feature: LabFeature) -> bool {
                match feature {
                    $( LabFeature::$variant => self.$field, )+
                }
            }
        }

        /// Sparse `[labs]` representation for config round-tripping and CLI edits: preserves
        /// explicit active and retired keys while omitting unset fields on serialize.
        #[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct LabsDoc {
            $(
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $field: Option<bool>,
            )+
            $(
                $(#[$retired_doc])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $retired_field: Option<bool>,
            )*
        }

        impl LabsDoc {
            /// Whether every active and retired key is unset.
            #[must_use]
            pub const fn is_empty(&self) -> bool {
                true $( && self.$field.is_none() )+ $( && self.$retired_field.is_none() )*
            }

            /// Only the active Lab switches set in the file, for `config show`.
            #[must_use]
            pub fn active(self) -> Option<Self> {
                let active = Self {
                    $( $field: self.$field, )+
                    ..Self::default()
                };
                (!active.is_empty()).then_some(active)
            }

            /// The switch as the file asks for it: off while unset.
            #[must_use]
            pub const fn enabled(&self, feature: LabFeature) -> bool {
                match self.slot(feature) {
                    Some(value) => value,
                    None => false,
                }
            }

            /// Whether the file sets the switch at all.
            #[must_use]
            pub const fn is_set(&self, feature: LabFeature) -> bool {
                self.slot(feature).is_some()
            }

            /// Sets the switch; off removes the key, and the table with it once empty.
            pub const fn set(&mut self, feature: LabFeature, on: bool) {
                *self.slot_mut(feature) = if on { Some(true) } else { None };
            }

            const fn slot(&self, feature: LabFeature) -> Option<bool> {
                match feature {
                    $( LabFeature::$variant => self.$field, )+
                }
            }

            const fn slot_mut(&mut self, feature: LabFeature) -> &mut Option<bool> {
                match feature {
                    $( LabFeature::$variant => &mut self.$field, )+
                }
            }
        }

        /// Every `[labs]` switch, one per experimental feature.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum LabFeature {
            $(
                $(#[$doc])*
                $variant,
            )+
        }

        impl LabFeature {
            /// Every switch, in the order `[labs]` lists them.
            pub const ALL: [Self; 0 $(+ { let _ = stringify!($variant); 1usize })+] = [
                $( Self::$variant, )+
            ];

            /// The `[labs]` key that turns this feature on.
            #[must_use]
            pub const fn key(self) -> &'static str {
                match self {
                    $( Self::$variant => $key, )+
                }
            }

            /// Parses a `[labs]` key such as `activity`.
            #[must_use]
            pub fn parse(key: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|feature| feature.key() == key)
            }
        }
    };
}

define_labs! {
    active: [
        /// The i3/sway-style Scratchpad ([`crate::scratchpad`]) and its `⌥\` / `⌥⇧\` shortcuts.
        Scratchpad => scratchpad ("scratchpad"),
        /// Settings › Activity: the live arrangement log, doctor diagnostics, and process vitals.
        Activity => activity ("activity"),
        /// A tile the pointer rests on takes focus, without a click.
        FocusFollowsMouse => focus_follows_mouse ("focus_follows_mouse"),
        /// Holding the shortcuts' base modifier and Shift (`⌥⇧` by default) shows a card on the
        /// window under the pointer to send it to a workspace, float, pin or swap it.
        WindowOverlay => window_overlay ("window_overlay"),
        /// `⌘Tab` and `⌘⇧Tab` open Spaceman's Desk Switcher across workspaces instead of the Dock's
        /// app switcher, under a watchdog that gives native `⌘Tab` back if Spaceman dies.
        CommandTab => command_tab ("command_tab"),
        /// Trackpad workspace swipes glide the Workspace HUD's marker across workspaces while
        /// fingers stay down and commit one workspace switch on release (#831).
        SwipeScrub => swipe_scrub ("swipe_scrub"),
        /// Highlight ring around the focused window (#886).
        FocusBorder => focus_border ("focus_border"),
        /// Subtle dark wash over inactive displays when multiple displays are connected (#886).
        DimInactiveDisplays => dim_inactive_displays ("dim_inactive_displays"),
    ],
    retired: [
        portrait_edge_rows,
        physical_displays,
        recent_focus,
        swipe_switch,
        empty_workspace_focus,
        float_follows_display,
        workspace_steps,
        /// Legacy fallback for `settings.trackpad_swipe_fingers = 4` when that setting is unset.
        pub(crate) four_finger_swipe,
        single_window_height,
        route_all_windows,
        menu_bar_icon_style,
    ]
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_fn_sets_every_lab_feature_independently() {
        assert_eq!(LabsConfig::from_fn(|_| false), LabsConfig::default());
        for target in LabFeature::ALL {
            let labs = LabsConfig::from_fn(|feature| feature == target);
            for feature in LabFeature::ALL {
                assert_eq!(
                    labs.enabled(feature),
                    feature == target,
                    "target={target:?}, checked={feature:?}"
                );
            }
        }
    }

    #[test]
    fn window_overlay_round_trips_through_toml() {
        let labs: LabsConfig = toml::from_str("window_overlay = true").unwrap();
        assert!(labs.window_overlay);
        assert!(labs.enabled(LabFeature::WindowOverlay));
        assert_eq!(LabsConfig::from_fn(|_| false), LabsConfig::default());
        let written = toml::to_string(&labs).unwrap();
        assert!(written.contains("window_overlay = true"), "{written}");
        assert_eq!(toml::from_str::<LabsConfig>(&written).unwrap(), labs);
        assert_eq!(
            LabFeature::parse("window_overlay"),
            Some(LabFeature::WindowOverlay)
        );
    }

    #[test]
    fn command_tab_is_off_by_default_and_round_trips() {
        assert!(!LabsConfig::default().command_tab);
        let labs: LabsConfig = toml::from_str("command_tab = true").unwrap();
        assert!(labs.enabled(LabFeature::CommandTab));
        let written = toml::to_string(&labs).unwrap();
        assert!(written.contains("command_tab = true"), "{written}");
        assert_eq!(
            LabFeature::parse("command_tab"),
            Some(LabFeature::CommandTab)
        );
    }

    #[test]
    fn swipe_scrub_is_off_by_default_and_round_trips() {
        assert!(!LabsConfig::default().swipe_scrub);
        let labs: LabsConfig = toml::from_str("swipe_scrub = true").unwrap();
        assert!(labs.enabled(LabFeature::SwipeScrub));
        let written = toml::to_string(&labs).unwrap();
        assert!(written.contains("swipe_scrub = true"), "{written}");
        assert_eq!(
            LabFeature::parse("swipe_scrub"),
            Some(LabFeature::SwipeScrub)
        );
    }

    #[test]
    fn retired_labs_deserialize_to_default_and_round_trip_cleanly() {
        assert_eq!(
            toml::from_str::<LabsConfig>("physical_displays = true\n").unwrap(),
            LabsConfig::default()
        );
        let legacy = "
portrait_edge_rows = true
physical_displays = true
recent_focus = true
swipe_switch = true
empty_workspace_focus = true
float_follows_display = true
workspace_steps = true
four_finger_swipe = true
single_window_height = true
route_all_windows = true
menu_bar_icon_style = true
activity = true
";
        let raw: RawLabs = toml::from_str(legacy).unwrap();
        assert!(raw.four_finger_swipe);
        let labs: LabsConfig = toml::from_str(legacy).unwrap();
        assert!(labs.activity);
        assert_eq!(
            labs,
            LabsConfig {
                activity: true,
                ..LabsConfig::default()
            }
        );
        let written = toml::to_string(&labs).unwrap();
        assert!(written.contains("activity = true"), "{written}");
        assert_eq!(toml::from_str::<LabsConfig>(&written).unwrap(), labs);
        for retired in [
            "portrait_edge_rows",
            "physical_displays",
            "recent_focus",
            "swipe_switch",
            "empty_workspace_focus",
            "float_follows_display",
            "workspace_steps",
            "four_finger_swipe",
            "single_window_height",
            "route_all_windows",
            "menu_bar_icon_style",
        ] {
            assert!(!written.contains(retired), "{retired} in {written}");
            assert_eq!(LabFeature::parse(retired), None);
        }
    }
}
