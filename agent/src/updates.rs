//! The update controls. The sidebar's foot shows the version and what the updater is doing, on
//! every pane; General's Updates section holds the release channel, and a row for an update
//! only while there is something to act on.

use rune::{El, Tx, el, row, text};
use rune_kit::SegmentedControl;
use spaceman::{
    app::{UPDATE_FAILED_PREFIX, UPDATE_REOPEN_PREFIX, UiUpdateStatus},
    config::UpdateChannel,
};

use crate::{
    Pane, Ui,
    controls::{self, ButtonKind, Paint},
};

const CHANNELS: [(&str, UpdateChannel); 2] = [
    ("Stable", UpdateChannel::Stable),
    ("Dev", UpdateChannel::Dev),
];

/// A channel's name as the picker shows it.
fn channel_label(channel: &str) -> &str {
    CHANNELS
        .iter()
        .find(|(_, value)| value.as_str() == channel)
        .map_or(channel, |(label, _)| label)
}

fn status(ui: &Ui) -> UiUpdateStatus {
    ui.agent
        .as_ref()
        .map_or(UiUpdateStatus::Unavailable, |agent| agent.update.clone())
}

fn install_failure(ui: &Ui) -> Option<&str> {
    ui.agent
        .as_ref()
        .and_then(|agent| agent.last_error.as_deref())
        .filter(|error| error.starts_with(UPDATE_FAILED_PREFIX))
}

fn reopen_notice(ui: &Ui) -> Option<&str> {
    ui.agent
        .as_ref()
        .and_then(|agent| agent.last_error.as_deref())
        .filter(|error| error.starts_with(UPDATE_REOPEN_PREFIX))
}

/// An update that wants something from the user: what it is, and what happens next.
#[derive(Debug, PartialEq, Eq)]
struct Notice {
    title: String,
    detail: String,
}

/// The update to act on, if there is one. Checking, downloading and "up to date" need nothing
/// from the user, and the sidebar's foot already says them. A source build says why it never
/// installs an Anomaly release.
fn notice(status: &UiUpdateStatus, install_error: Option<&str>) -> Option<Notice> {
    let (title, detail) = match status {
        UiUpdateStatus::Ready { version } => (
            format!("SpaceFred {version} is ready"),
            "Windows are restored before it restarts".to_owned(),
        ),
        UiUpdateStatus::Switch { channel, version } => (
            format!("SpaceFred {version} is on {}", channel_label(channel)),
            "Switching installs it".to_owned(),
        ),
        UiUpdateStatus::Download { version } => (
            format!("SpaceFred {version} is out"),
            "This copy can't replace itself. Download it, or move SpaceFred to Applications \
             to update in place."
                .to_owned(),
        ),
        UiUpdateStatus::SourceBuild => (
            "Built from source".to_owned(),
            "SpaceFred does not install Anomaly's Spaceman releases.".to_owned(),
        ),
        UiUpdateStatus::NeedsReopen { version } => (
            format!("SpaceFred {version} is installed"),
            install_error
                .unwrap_or("Quit and reopen SpaceFred to finish updating")
                .to_owned(),
        ),
        UiUpdateStatus::Failed => match install_error {
            Some(error) => ("The update didn't install".to_owned(), error.to_owned()),
            None => (
                "Couldn't check for updates".to_owned(),
                "It tries again soon".to_owned(),
            ),
        },
        UiUpdateStatus::Idle
        | UiUpdateStatus::Checking
        | UiUpdateStatus::UpToDate
        | UiUpdateStatus::Downloading
        | UiUpdateStatus::Installing
        | UiUpdateStatus::Unavailable => return None,
    };
    Some(Notice { title, detail })
}

fn sidebar_label(update: &UiUpdateStatus, install_error: Option<&str>) -> &'static str {
    match update {
        UiUpdateStatus::Checking => "Checking for updates…",
        UiUpdateStatus::UpToDate => "SpaceFred is up to date",
        UiUpdateStatus::Downloading => "Downloading update…",
        UiUpdateStatus::Switch { .. } => "Channel switch ready",
        UiUpdateStatus::Download { .. } => "Update available",
        UiUpdateStatus::Installing => "Restarting…",
        UiUpdateStatus::NeedsReopen { .. } => "Quit and reopen SpaceFred",
        UiUpdateStatus::Failed if install_error.is_some() => "Update install failed",
        UiUpdateStatus::Failed => "Update check failed",
        UiUpdateStatus::SourceBuild => "Built from source",
        UiUpdateStatus::Unavailable => "Updates unavailable",
        UiUpdateStatus::Idle | UiUpdateStatus::Ready { .. } => "Check for updates",
    }
}

/// What the sidebar's foot does when pressed. An update that needs a decision takes the user
/// to General, where its explanation and button are; checking again from another pane would only
/// reproduce the same state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarPress {
    Install,
    Download,
    ReviewSwitch,
    ShowDetails,
    Check,
}

/// The foot's action for `update`, or `None` while the updater is busy on its own.
fn sidebar_press(update: &UiUpdateStatus, install_error: Option<&str>) -> Option<SidebarPress> {
    match update {
        UiUpdateStatus::Ready { .. } => Some(SidebarPress::Install),
        UiUpdateStatus::Download { .. } => Some(SidebarPress::Download),
        UiUpdateStatus::Switch { .. } => Some(SidebarPress::ReviewSwitch),
        UiUpdateStatus::NeedsReopen { .. } => Some(SidebarPress::ShowDetails),
        UiUpdateStatus::Failed if install_error.is_some() => Some(SidebarPress::ShowDetails),
        _ if update.can_check() => Some(SidebarPress::Check),
        _ => None,
    }
}

impl SidebarPress {
    fn run(self, ui: &mut Ui) {
        match self {
            Self::Install => ui.install_update(),
            Self::Download => {
                // Start it at once, with the explanation General shows beside the button.
                ui.select_pane(Pane::General);
                ui.download_update();
            }
            // Both land on the confirmation or the install error in General's Updates section.
            Self::ReviewSwitch | Self::ShowDetails => ui.select_pane(Pane::General),
            Self::Check => ui.check_for_updates(),
        }
    }
}

fn press_button(p: Paint, key: &str, label: &str, kind: ButtonKind, press: SidebarPress) -> El {
    controls::button(p, key, label, kind, move |ui: &mut Ui, _: &mut Tx| {
        press.run(ui);
    })
}

fn install_button(p: Paint, key: &str, kind: ButtonKind) -> El {
    press_button(p, key, "Install & restart", kind, SidebarPress::Install)
}

/// An update that wants a decision: a status dot and the button that opens it.
fn update_row(p: Paint, key: &str, button: El) -> El {
    row()
        .key(key)
        .mt(8.0)
        .pl(8.0)
        .gap(8.0)
        .center_y()
        .child(controls::status_dot(p.accent()))
        .child(button)
}

/// Under the version: the update to act on, or a manual check and what the updater is doing.
pub fn sidebar(ui: &Ui, p: Paint) -> El {
    let c = &p.k.c;
    let update = status(ui);
    let press = sidebar_press(&update, install_failure(ui));
    match press {
        Some(SidebarPress::Install) => update_row(
            p,
            "update-ready",
            press_button(
                p,
                "install-update",
                "Install & restart",
                ButtonKind::Secondary,
                SidebarPress::Install,
            ),
        ),
        Some(SidebarPress::Download) => update_row(
            p,
            "update-download",
            press_button(
                p,
                "download-update",
                "Download update",
                ButtonKind::Secondary,
                SidebarPress::Download,
            ),
        ),
        Some(SidebarPress::ReviewSwitch) => update_row(
            p,
            "update-switch",
            press_button(
                p,
                "review-switch",
                "Review switch",
                ButtonKind::Secondary,
                SidebarPress::ReviewSwitch,
            ),
        ),
        _ => {
            let label = sidebar_label(&update, install_failure(ui));
            let mut foot = row()
                .key("check-for-updates")
                .h(20.0)
                .mt(2.0)
                .px(8.0)
                .center_y()
                .radius(p.k.radius.sm)
                .child(
                    text(label)
                        .key("label")
                        .font(p.meta())
                        .color(c.text_muted)
                        .truncate(),
                );
            if let Some(press) = press {
                foot = foot
                    .role("button")
                    .label(label)
                    .hover(c.hover)
                    .press(c.pressed)
                    .focusable(true)
                    .focus_ring(2.0, -2.0, c.border_focus)
                    .on_press(move |ui: &mut Ui| press.run(ui));
            }
            foot
        }
    }
}

/// General's Updates section: the update to act on, while there is one, then the channel. The
/// running version and a manual check live in the sidebar's foot, on every pane.
pub fn section(ui: &Ui, p: Paint) -> El {
    let update = status(ui);
    let mut rows = Vec::new();
    let detail = match &update {
        UiUpdateStatus::NeedsReopen { .. } => reopen_notice(ui),
        UiUpdateStatus::Failed => install_failure(ui),
        _ => None,
    };
    if let Some(notice) = notice(&update, detail) {
        let color = if matches!(
            update,
            UiUpdateStatus::Failed | UiUpdateStatus::NeedsReopen { .. }
        ) {
            p.warning()
        } else {
            p.muted()
        };
        rows.push(controls::setting_row(
            p,
            "update",
            &notice.title,
            Some((notice.detail, color)),
            action(p, &update),
        ));
    }
    let current = ui.doc.update_channel();
    let channel_copy = match current {
        UpdateChannel::Stable => "Tested releases",
        UpdateChannel::Dev => "Every change merged to dev",
    };
    rows.push(controls::setting_row(
        p,
        "channel",
        "Update channel",
        Some((channel_copy.into(), p.muted())),
        SegmentedControl::new(
            &CHANNELS.map(|(label, _)| label.to_owned()),
            CHANNELS.iter().position(|(_, channel)| *channel == current),
        )
        .fit()
        .on_pick(|ui: &mut Ui, index, _: &mut Tx| {
            if let Some((_, channel)) = CHANNELS.get(index) {
                ui.set_update_channel(*channel);
            }
        })
        .build(p.k)
        .key("channel-picker"),
    ));
    controls::section(p, "updates", "Updates", rows)
}

/// The one button an update's row carries.
fn action(p: Paint, update: &UiUpdateStatus) -> El {
    match update {
        UiUpdateStatus::Ready { .. } => install_button(p, "install", ButtonKind::Primary),
        UiUpdateStatus::Switch { channel, .. } => controls::button(
            p,
            "switch",
            &format!("Switch to {}", channel_label(channel)),
            ButtonKind::Primary,
            |ui: &mut Ui, _: &mut Tx| ui.confirm_update_switch(),
        ),
        UiUpdateStatus::Download { .. } => controls::button(
            p,
            "download",
            "Download",
            ButtonKind::Primary,
            |ui: &mut Ui, _: &mut Tx| ui.download_update(),
        ),
        UiUpdateStatus::NeedsReopen { .. } => controls::button(
            p,
            "quit",
            "Quit SpaceFred",
            ButtonKind::Primary,
            |ui: &mut Ui, _: &mut Tx| ui.quit(),
        ),
        _ if update.can_check() => controls::button(
            p,
            "check",
            "Check again",
            ButtonKind::Secondary,
            |ui: &mut Ui, _: &mut Tx| ui.check_for_updates(),
        ),
        _ => el().key("idle"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(status: &UiUpdateStatus) -> Option<String> {
        notice(status, None).map(|notice| notice.title)
    }

    #[test]
    fn failed_install_shows_install_reason_instead_of_check_failure() {
        let reason = format!("{UPDATE_FAILED_PREFIX}could not replace app bundle");
        assert_eq!(
            notice(&UiUpdateStatus::Failed, Some(&reason)).map(|notice| notice.detail),
            Some(reason.clone())
        );
        assert_eq!(
            sidebar_label(&UiUpdateStatus::Failed, Some(&reason)),
            "Update install failed"
        );
        assert_eq!(
            title(&UiUpdateStatus::Failed).as_deref(),
            Some("Couldn't check for updates")
        );
        assert_eq!(
            sidebar_label(&UiUpdateStatus::Failed, None),
            "Update check failed"
        );
    }

    #[test]
    fn general_shows_an_update_row_only_when_there_is_something_to_act_on() {
        // The sidebar's foot already shows the version and what the updater is doing, so an
        // idle General repeats neither.
        for quiet in [
            UiUpdateStatus::Idle,
            UiUpdateStatus::Checking,
            UiUpdateStatus::UpToDate,
            UiUpdateStatus::Downloading,
            UiUpdateStatus::Installing,
            UiUpdateStatus::Unavailable,
        ] {
            assert_eq!(notice(&quiet, None), None, "{quiet:?}");
        }
        let version = || "0.3.4".to_owned();
        assert_eq!(
            title(&UiUpdateStatus::Ready { version: version() }).as_deref(),
            Some("SpaceFred 0.3.4 is ready")
        );
        assert_eq!(
            title(&UiUpdateStatus::Switch {
                channel: "dev".into(),
                version: version(),
            })
            .as_deref(),
            Some("SpaceFred 0.3.4 is on Dev")
        );
        assert_eq!(
            title(&UiUpdateStatus::Download { version: version() }).as_deref(),
            Some("SpaceFred 0.3.4 is out")
        );
        assert_eq!(
            notice(&UiUpdateStatus::SourceBuild, None).map(|notice| notice.detail),
            Some("SpaceFred does not install Anomaly's Spaceman releases.".to_owned())
        );
    }

    fn update_ui(pane: Pane, update: UiUpdateStatus, error: Option<&str>) -> Ui {
        let mut ui = crate::playground::blank_fixture();
        ui.pane = pane;
        let agent = ui.agent.as_mut().expect("the fixture publishes an agent");
        agent.update = update;
        agent.last_error = error.map(str::to_owned);
        ui
    }

    #[test]
    fn sidebar_foot_offers_the_action_each_update_needs() {
        let version = || "0.3.4".to_owned();
        let failure = format!("{UPDATE_FAILED_PREFIX}could not replace app bundle");
        assert_eq!(
            sidebar_press(&UiUpdateStatus::Ready { version: version() }, None),
            Some(SidebarPress::Install)
        );
        assert_eq!(
            sidebar_press(&UiUpdateStatus::Download { version: version() }, None),
            Some(SidebarPress::Download)
        );
        assert_eq!(
            sidebar_press(
                &UiUpdateStatus::Switch {
                    channel: "dev".into(),
                    version: version(),
                },
                None,
            ),
            Some(SidebarPress::ReviewSwitch)
        );
        // A failed install keeps its error on screen; a failed check just checks again.
        assert_eq!(
            sidebar_press(&UiUpdateStatus::Failed, Some(&failure)),
            Some(SidebarPress::ShowDetails)
        );
        assert_eq!(
            sidebar_press(&UiUpdateStatus::Failed, None),
            Some(SidebarPress::Check)
        );
        assert_eq!(
            sidebar_press(&UiUpdateStatus::Idle, None),
            Some(SidebarPress::Check)
        );
        assert_eq!(
            sidebar_press(&UiUpdateStatus::UpToDate, None),
            Some(SidebarPress::Check)
        );
        for busy in [
            UiUpdateStatus::Checking,
            UiUpdateStatus::Downloading,
            UiUpdateStatus::Installing,
            UiUpdateStatus::SourceBuild,
            UiUpdateStatus::Unavailable,
        ] {
            assert_eq!(sidebar_press(&busy, None), None, "{busy:?}");
        }
    }

    #[test]
    fn a_ready_update_installs_without_leaving_the_pane() {
        let mut ui = update_ui(
            Pane::Rules,
            UiUpdateStatus::Ready {
                version: "0.3.4".into(),
            },
            None,
        );
        SidebarPress::Install.run(&mut ui);
        assert_eq!(ui.pane, Pane::Rules);
    }

    #[test]
    fn a_download_starts_it_and_opens_general_where_its_explanation_lives() {
        let mut ui = update_ui(
            Pane::Rules,
            UiUpdateStatus::Download {
                version: "0.3.4".into(),
            },
            None,
        );
        SidebarPress::Download.run(&mut ui);
        assert_eq!(ui.pane, Pane::General);
    }

    #[test]
    fn a_channel_switch_opens_general_instead_of_rechecking() {
        let mut ui = update_ui(
            Pane::Rules,
            UiUpdateStatus::Switch {
                channel: "dev".into(),
                version: "0.3.4".into(),
            },
            None,
        );
        SidebarPress::ReviewSwitch.run(&mut ui);
        assert_eq!(ui.pane, Pane::General);
    }

    #[test]
    fn a_failed_install_opens_general_and_keeps_its_error() {
        let reason = format!("{UPDATE_FAILED_PREFIX}could not replace app bundle");
        let mut ui = update_ui(Pane::Rules, UiUpdateStatus::Failed, Some(&reason));
        SidebarPress::ShowDetails.run(&mut ui);
        assert_eq!(ui.pane, Pane::General);
        assert_eq!(
            ui.agent
                .as_ref()
                .and_then(|agent| agent.last_error.as_deref()),
            Some(reason.as_str()),
            "the details the click reveals must survive it"
        );
    }

    #[test]
    fn a_failed_check_just_checks_again() {
        let mut ui = update_ui(Pane::Rules, UiUpdateStatus::Failed, None);
        SidebarPress::Check.run(&mut ui);
        assert_eq!(ui.pane, Pane::Rules);
    }

    #[test]
    fn needs_reopen_prompts_to_quit_and_reopen_instead_of_restarting_forever() {
        let status = UiUpdateStatus::NeedsReopen {
            version: "0.3.4".into(),
        };
        assert!(!status.can_check());
        assert_eq!(sidebar_label(&status, None), "Quit and reopen SpaceFred");
        assert_eq!(
            sidebar_press(&status, None),
            Some(SidebarPress::ShowDetails)
        );
        let fallback = notice(&status, None).unwrap();
        assert_eq!(fallback.title, "SpaceFred 0.3.4 is installed");
        assert!(
            fallback
                .detail
                .to_lowercase()
                .contains("quit and reopen spacefred")
        );

        let detail = format!(
            "{UPDATE_REOPEN_PREFIX}Spaceman 0.3.4 is installed; quit and reopen Spaceman (EAGAIN)"
        );
        assert_eq!(
            notice(&status, Some(&detail)).map(|notice| notice.detail),
            Some(detail.clone())
        );

        let mut ui = update_ui(Pane::Rules, status, Some(&detail));
        assert_eq!(install_failure(&ui), None);
        assert_eq!(reopen_notice(&ui), Some(detail.as_str()));
        SidebarPress::ShowDetails.run(&mut ui);
        assert_eq!(ui.pane, Pane::General);
    }
}
