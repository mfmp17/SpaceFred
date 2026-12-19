//! Workspaces pane: display assignments and optional launch-on-switch apps for numbered and
//! referenced named workspaces.

mod displays;
#[cfg(test)]
mod tests;

pub(crate) use displays::{
    ConnectedDisplay, THIRD_FIXTURE_ID, fixture_long_name, fixture_pair, fixture_quad,
    fixture_three,
};

use rune::{El, Tx, row, text};
use rune_kit::{Menu as KitMenu, MenuItem, Placement, SegmentedControl};
use spaceman::{WorkspaceId, shortcuts::Shortcuts};

use crate::{
    Menu, Pane, Ui, apps,
    controls::{self, METRICS, Paint},
    panes::shortcuts::switch_keys,
    rules::{Doc, Place},
    view::scroll_body,
};

use displays::{Choice, MAIN, SECONDARY};

/// How often the pane reads the connected displays while it is on screen, in seconds.
const DISPLAY_REFRESH_SECONDS: f64 = 1.0;

/// The label of the extra segment a workspace gets when its saved display is unplugged.
const UNPLUGGED: &str = "Not connected";

const CHEVRON: f32 = 12.0;
const MENU_W: f32 = 220.0;
const APP_NAME_MAX_W: f32 = 132.0;

/// Built-in default display for `workspace` from `spaceman::Workspaces::default_assignment`.
fn default_monitor(workspace: WorkspaceId) -> &'static str {
    match spaceman::Workspaces::default_assignment(workspace) {
        spaceman::DisplaySelector::Secondary => SECONDARY,
        spaceman::DisplaySelector::Main | spaceman::DisplaySelector::Preferred(_) => MAIN,
    }
}

/// Which display `workspace` currently targets: explicit override from `config.toml`, or its
/// built-in default (1–5 and named workspaces on Main, 6–10 on Secondary).
fn effective_monitor(doc: &Doc, workspace: WorkspaceId) -> String {
    doc.monitor(workspace)
        .unwrap_or_else(|| default_monitor(workspace).to_owned())
}

/// Reads the connected displays when Settings › Workspaces is on screen, about once a second, so
/// plugging a display in shows its segment without reopening Settings.
pub(crate) fn poll_displays(ui: &mut Ui, clock: f64) -> bool {
    if ui.fixture || ui.pane != Pane::Workspaces {
        return false;
    }
    if ui
        .displays_at
        .is_some_and(|read| clock - read < DISPLAY_REFRESH_SECONDS)
    {
        return false;
    }
    ui.displays_at = Some(clock);
    let Some(connected) = read_displays() else {
        return false;
    };
    if connected == ui.displays {
        return false;
    }
    ui.displays = connected;
    true
}

#[cfg(target_os = "macos")]
fn read_displays() -> Option<Vec<displays::ConnectedDisplay>> {
    spaceman::macos::outputs()
        .ok()
        .map(|outputs| displays::connected(&outputs))
}

#[cfg(not(target_os = "macos"))]
fn read_displays() -> Option<Vec<displays::ConnectedDisplay>> {
    None
}

/// One card: a display and the workspaces assigned to it.
struct Section {
    key: String,
    title: String,
    caption: String,
    workspaces: Vec<WorkspaceId>,
}

/// The pane's cards in display order, then the displays a saved selector names but that are not
/// plugged in, which keep their assignment instead of losing it.
fn sections(doc: &Doc, choices: &[Choice], workspaces: Vec<WorkspaceId>) -> Vec<Section> {
    let mut buckets: Vec<Vec<WorkspaceId>> = (0..choices.len()).map(|_| Vec::new()).collect();
    let mut unplugged = Vec::new();
    for workspace in workspaces {
        match displays::index_of(choices, &effective_monitor(doc, workspace)) {
            Some(index) => buckets[index].push(workspace),
            None => unplugged.push(workspace),
        }
    }
    let mut sections = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let workspaces = std::mem::take(&mut buckets[index]);
        if workspaces.is_empty() && !choice.connected {
            continue;
        }
        sections.push(Section {
            key: format!("display-{index}"),
            title: choice.title.clone(),
            caption: choice.caption.clone(),
            workspaces,
        });
    }
    if !unplugged.is_empty() {
        sections.push(Section {
            key: "unplugged-display".to_owned(),
            title: "Disconnected displays".to_owned(),
            caption: "Saved in config.toml".to_owned(),
            workspaces: unplugged,
        });
    }
    sections
}

impl Ui {
    pub fn open_launch_menu(&mut self, workspace: WorkspaceId) {
        if self.menu == Some(Menu::Launch(workspace)) {
            self.menu = None;
            return;
        }
        self.running = if self.fixture {
            apps::fixture_running()
        } else {
            apps::running()
        };
        for app in &self.running {
            self.apps.get(&app.bundle_id);
        }
        self.menu = Some(Menu::Launch(workspace));
    }

    pub fn set_workspace_launch(&mut self, workspace: WorkspaceId, bundle_id: Option<&str>) {
        self.menu = None;
        let bundle_id = bundle_id.map(str::to_owned);
        let target: Vec<String> = bundle_id.iter().cloned().collect();
        if self.doc.launches(workspace) != target {
            self.edit(move |doc| doc.set_launch(workspace, bundle_id.as_deref()));
        }
    }

    /// Toggles `bundle_id` in `workspace`'s ordered launch list so selecting or unchecking an app
    /// in a multi-app launch menu never silently drops the other configured apps.
    pub fn toggle_workspace_launch(&mut self, workspace: WorkspaceId, bundle_id: &str) {
        self.menu = None;
        let mut next = self.doc.launches(workspace);
        if let Some(pos) = next
            .iter()
            .position(|existing| existing.eq_ignore_ascii_case(bundle_id))
        {
            next.remove(pos);
        } else {
            next.push(bundle_id.to_owned());
        }
        if !next.is_empty()
            && spaceman::config::WorkspaceLaunch::try_new(workspace, next.clone()).is_err()
        {
            return;
        }
        self.edit(move |doc| doc.set_launches(workspace, &next));
    }
}

pub fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let choices = displays::choices(&ui.displays);
    let shortcuts = ui.doc.shortcuts();
    let per_display = ui.doc.per_display_workspaces();
    let mode_copy = if per_display {
        "Each connected display gets its own 1–10"
    } else {
        "One shared set of workspaces 1–10 across displays"
    };
    let mode_toggle = controls::toggle_row(
        p,
        "per-display-workspaces",
        "Separate workspaces per display",
        Some((mode_copy.to_owned(), p.muted())),
        per_display,
        move |ui: &mut Ui| {
            ui.edit(|doc| doc.set_per_display_workspaces(!per_display));
        },
    );
    let mut cards = vec![controls::section(
        p,
        "workspace-mode",
        "Multi-display",
        vec![mode_toggle],
    )];
    if per_display {
        cards.push(per_display_section(p, &choices));
        let launch_rows: Vec<El> = WorkspaceId::numbered()
            .map(|workspace| per_display_workspace_row(ui, p, &shortcuts, workspace, layer))
            .collect();
        cards.push(controls::section_with(
            p,
            "per-display-workspaces-list",
            "Workspaces 1–10",
            controls::caption(p, "Launch when closed"),
            launch_rows,
        ));
        let named: Vec<WorkspaceId> = ui
            .doc
            .workspaces_with_referenced(std::iter::empty())
            .into_iter()
            .filter(|workspace| workspace.letter().is_some())
            .collect();
        if !named.is_empty() {
            let rows: Vec<El> = named
                .into_iter()
                .map(|workspace| {
                    let target = effective_monitor(&ui.doc, workspace);
                    monitor_row(ui, p, &choices, &shortcuts, workspace, &target, layer)
                })
                .collect();
            cards.push(controls::section_with(
                p,
                "named-workspaces",
                "Named workspaces",
                controls::caption(p, "Shared across displays"),
                rows,
            ));
        }
    } else {
        for section in sections(
            &ui.doc,
            &choices,
            ui.doc.workspaces_with_referenced(WorkspaceId::numbered()),
        ) {
            let rows: Vec<El> = if section.workspaces.is_empty() {
                vec![empty_display_row(p)]
            } else {
                section
                    .workspaces
                    .iter()
                    .map(|workspace| {
                        let target = effective_monitor(&ui.doc, *workspace);
                        monitor_row(ui, p, &choices, &shortcuts, *workspace, &target, layer)
                    })
                    .collect()
            };
            cards.push(controls::section_with(
                p,
                &section.key,
                &section.title,
                controls::caption(p, &section.caption),
                rows,
            ));
        }
    }
    scroll_body("workspaces-body", controls::page("sections", cards))
}

fn per_display_section(p: Paint, choices: &[Choice]) -> El {
    let shown: Vec<&Choice> = {
        let connected: Vec<&Choice> = choices.iter().filter(|choice| choice.connected).collect();
        if connected.is_empty() {
            choices.iter().collect()
        } else {
            connected
        }
    };
    let rows = shown
        .into_iter()
        .enumerate()
        .map(|(index, choice)| per_display_row(p, index, choice))
        .collect();
    controls::section(p, "connected-displays", "Connected displays", rows)
}

fn per_display_row(p: Paint, index: usize, choice: &Choice) -> El {
    let subtitle = choice
        .name
        .as_deref()
        .filter(|name| !name.is_empty() && *name != choice.title)
        .map(str::to_owned)
        .or_else(|| {
            (choice.selector != MAIN && choice.selector != SECONDARY)
                .then(|| choice.caption.clone())
        });
    let range = text("Workspaces 1–10")
        .key("range")
        .font(p.label())
        .color(p.muted());
    controls::setting_row(
        p,
        &format!("per-display-{index}"),
        &choice.title,
        subtitle.map(|copy| (copy, p.muted())),
        range,
    )
}

fn per_display_workspace_row(
    ui: &Ui,
    p: Paint,
    shortcuts: &Shortcuts,
    workspace: WorkspaceId,
    layer: &mut Vec<El>,
) -> El {
    let launches = ui.doc.launches(workspace);
    let launch_el = launch_control(ui, p, workspace, &launches, false, layer);
    let title = row_title(shortcuts, workspace);
    controls::setting_row(
        p,
        &format!("workspace-{workspace}"),
        &title,
        None,
        launch_el,
    )
}

fn empty_display_row(p: Paint) -> El {
    controls::row_frame("empty", false).child(
        text("No workspaces assigned")
            .key("label")
            .font(p.row_title())
            .color(p.faint()),
    )
}

/// The `config.toml` override picking `chosen` writes; `None` clears it, so picking a
/// workspace's built-in default leaves no redundant entry behind.
fn override_for(workspace: WorkspaceId, chosen: &str) -> Option<String> {
    (chosen != default_monitor(workspace)).then(|| chosen.to_owned())
}

/// The row's muted caption: the display the row differs from, named as its card and picker do,
/// or the fallback note for an unplugged one. An unplugged preferred display always falls back to
/// Main in `DisplayInventory::resolve`, even for workspaces 6–10 whose built-in default is
/// Secondary.
///
/// `effective` is the row's saved `monitor` text, which may be a UUID or a name, so both it and
/// the built-in default resolve to displays first: a workspace saved by the Secondary display's
/// UUID picks that display, and needs no note about a default it already is.
fn row_description(choices: &[Choice], workspace: WorkspaceId, effective: &str) -> Option<String> {
    let Some(current) = displays::index_of(choices, effective) else {
        return Some("Not connected · uses Main until it returns".to_owned());
    };
    let default = default_monitor(workspace);
    let built_in = displays::index_of(choices, default);
    if built_in == Some(current) {
        return None;
    }
    let name = built_in.map_or_else(
        || {
            if default == SECONDARY {
                "Secondary"
            } else {
                "Main"
            }
        },
        |index| choices[index].note.as_str(),
    );
    Some(format!("Default: {name}"))
}

fn full_row_description(
    choices: &[Choice],
    workspace: WorkspaceId,
    effective: &str,
    compact_launch_name: Option<&str>,
) -> Option<String> {
    let display_note = row_description(choices, workspace, effective);
    match (compact_launch_name, display_note) {
        (Some(app), Some(note)) => Some(format!("Launches {app} · {note}")),
        (Some(app), None) => Some(format!("Launches {app}")),
        (None, note) => note,
    }
}

/// The picker's segments and the selected one: every display's label, then `Not connected` when
/// `effective` names a display that is not plugged in.
fn picker(choices: &[Choice], effective: &str) -> (Vec<String>, usize) {
    let mut labels: Vec<String> = choices.iter().map(|choice| choice.label.clone()).collect();
    let selected = displays::index_of(choices, effective).unwrap_or_else(|| {
        labels.push(UNPLUGGED.to_owned());
        choices.len()
    });
    (labels, selected)
}

/// A row's title. Workspace 10 also names the keys that switch to it, because its key is `0`,
/// not its number. They are read from `[shortcuts]`, so they follow the base modifier and a
/// rebinding, and the title says nothing when no shortcut switches to it. Issue 350.
fn row_title(shortcuts: &Shortcuts, workspace: WorkspaceId) -> String {
    let keys = (workspace.number() == Some(10))
        .then(|| switch_keys(shortcuts, workspace))
        .flatten();
    match keys {
        Some(keys) => format!("Workspace {workspace} ({keys})"),
        None => format!("Workspace {workspace}"),
    }
}

fn app_display_name(ui: &Ui, bundle_id: &str) -> String {
    ui.apps
        .cached(bundle_id)
        .map_or_else(|| apps::fallback_name(bundle_id), |app| app.name.clone())
}

/// Apps offered in `workspace`'s Launch menu: its current launch apps (if any), apps routed
/// here by `[[rules]]`, and running apps, deduplicated.
fn launch_candidates(ui: &Ui, workspace: WorkspaceId, current: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut push = |bundle_id: &str, preferred_name: Option<&str>| {
        if spaceman::config::validate_bundle_id(bundle_id).is_err()
            || out
                .iter()
                .any(|(existing, _)| existing.eq_ignore_ascii_case(bundle_id))
        {
            return;
        }
        let name = preferred_name
            .map(str::to_owned)
            .unwrap_or_else(|| app_display_name(ui, bundle_id));
        out.push((bundle_id.to_owned(), name));
    };
    for bundle_id in current {
        push(bundle_id, None);
    }
    for rule in ui.doc.rules() {
        if rule.place == Place::Workspace(workspace)
            && let Some(bundle_id) = &rule.bundle_id
        {
            push(bundle_id, None);
        }
    }
    for app in &ui.running {
        push(&app.bundle_id, Some(&app.name));
    }
    out
}

fn launch_summary(ui: &Ui, current: &[String]) -> Option<(String, String)> {
    let first = current.first()?;
    let first_name = app_display_name(ui, first);
    if current.len() == 1 {
        return Some((first_name.clone(), first_name));
    }
    let all = current
        .iter()
        .map(|id| app_display_name(ui, id))
        .collect::<Vec<_>>()
        .join(", ");
    Some((format!("{first_name} +{}", current.len() - 1), all))
}

fn launch_control(
    ui: &Ui,
    p: Paint,
    workspace: WorkspaceId,
    current: &[String],
    compact: bool,
    layer: &mut Vec<El>,
) -> El {
    let c = &p.k.c;
    let open = ui.menu == Some(Menu::Launch(workspace));
    let trigger = match (current.first(), launch_summary(ui, current)) {
        (Some(bundle_id), Some((chip_label, full_names))) => {
            let app = ui.apps.cached(bundle_id);
            let name = app_display_name(ui, bundle_id);
            let mut chip = row()
                .key("launch")
                .role("button")
                .label(format!("Launch on switch: {full_names}"))
                .help(format!("Opens {full_names} when switching here if closed"))
                .h(METRICS.row_h_compact)
                .px(if compact { 6.0 } else { 8.0 })
                .gap(if compact { 4.0 } else { 6.0 })
                .center_y()
                .radius(p.k.radius.md)
                .fill(if open { c.hover } else { c.layer_02 })
                .hover(c.hover)
                .press(c.pressed)
                .focusable(true)
                .focus_ring(2.0, -2.0, c.border_focus)
                .on_press(move |ui: &mut Ui| ui.open_launch_menu(workspace))
                .child(controls::icon_or_initial(p, app, &name, METRICS.icon));
            if !compact {
                chip = chip.child(
                    text(chip_label)
                        .key("launch-name")
                        .font(p.row_title())
                        .color(p.text())
                        .max_w(APP_NAME_MAX_W)
                        .truncate(),
                );
            }
            chip.child(rune::icon(p.k.glyph.chevron_down, CHEVRON).color(c.icon_muted))
        }
        _ if compact => {
            let mut button = row()
                .key("launch")
                .role("button")
                .label("Launch app on switch")
                .help("Launch an app when switching here if closed")
                .size(METRICS.row_h_compact, METRICS.row_h_compact)
                .center()
                .radius(p.k.radius.md)
                .hover(c.hover)
                .press(c.pressed)
                .focusable(true)
                .focus_ring(2.0, -2.0, c.border_focus)
                .on_press(move |ui: &mut Ui| ui.open_launch_menu(workspace))
                .child(rune::icon(&rune_theme_opencode::icons::PLUS, 14.0).color(c.icon_muted));
            if open {
                button = button.fill(c.hover);
            }
            button
        }
        _ => {
            let mut button = row()
                .key("launch")
                .role("button")
                .label("Launch app on switch")
                .help("Launch an app when switching here if closed")
                .h(METRICS.row_h_compact)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(p.k.radius.md)
                .hover(c.hover)
                .press(c.pressed)
                .focusable(true)
                .focus_ring(2.0, -2.0, c.border_focus)
                .on_press(move |ui: &mut Ui| ui.open_launch_menu(workspace))
                .child(
                    text("Launch")
                        .key("launch-placeholder")
                        .font(p.description())
                        .color(if open { p.text() } else { p.faint() }),
                )
                .child(rune::icon(p.k.glyph.chevron_down, CHEVRON).color(c.icon_muted));
            if open {
                button = button.fill(c.hover);
            }
            button
        }
    };
    let mut menu = KitMenu::new(format!("launch-{workspace}-menu"))
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .min_width(MENU_W)
        .open(open)
        .on_close(|ui: &mut Ui| ui.menu = None);
    if open {
        menu = menu.item(
            MenuItem::new("None")
                .checked(current.is_empty())
                .on_select(move |ui: &mut Ui| ui.set_workspace_launch(workspace, None)),
        );
        let candidates = launch_candidates(ui, workspace, current);
        menu = menu.separator().group_label("Launch when closed");
        if candidates.is_empty() {
            menu = menu.item(MenuItem::new("No apps are running").disabled(true));
        }
        for (bundle_id, name) in candidates {
            let checked = current
                .iter()
                .any(|active| active.eq_ignore_ascii_case(&bundle_id));
            let lead =
                controls::icon_or_initial(p, ui.apps.cached(&bundle_id), &name, METRICS.icon);
            menu = menu.item(MenuItem::new(name).lead(lead).checked(checked).on_select(
                move |ui: &mut Ui| {
                    ui.toggle_workspace_launch(workspace, &bundle_id);
                },
            ));
        }
    }
    menu.build(p.k, layer)
}

fn monitor_row(
    ui: &Ui,
    p: Paint,
    choices: &[Choice],
    shortcuts: &Shortcuts,
    workspace: WorkspaceId,
    effective: &str,
    layer: &mut Vec<El>,
) -> El {
    let (labels, selected) = picker(choices, effective);
    let selectors: Vec<String> = choices
        .iter()
        .map(|choice| choice.selector.clone())
        .collect();
    let picker = SegmentedControl::new(&labels, Some(selected))
        .fit()
        .on_pick(move |ui: &mut Ui, index, _: &mut Tx| {
            let Some(chosen) = selectors.get(index) else {
                return;
            };
            let monitor = override_for(workspace, chosen);
            ui.edit(|doc| doc.set_monitor(workspace, monitor.as_deref()));
        })
        .build(p.k)
        .key("monitor");
    let launches = ui.doc.launches(workspace);
    let compact = choices.len() > 2 || selected >= choices.len();
    let compact_name = compact
        .then(|| launch_summary(ui, &launches).map(|(_, full)| full))
        .flatten();
    let launch_el = launch_control(ui, p, workspace, &launches, compact, layer);
    let title = row_title(shortcuts, workspace);
    let description = full_row_description(choices, workspace, effective, compact_name.as_deref())
        .map(|copy| (copy, p.muted()));
    controls::setting_row(
        p,
        &format!("workspace-{workspace}"),
        &title,
        description,
        row()
            .key("controls")
            .gap(8.0)
            .center_y()
            .child(launch_el)
            .child(picker),
    )
}
