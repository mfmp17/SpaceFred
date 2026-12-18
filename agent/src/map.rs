//! Rules as a workspace map: a tile per workspace showing the apps whose new windows open there,
//! the apps that float below, and under those the running apps Spaceman floats with no rule.
//! Rules are optional: without one a window opens on the workspace in view and can move to any
//! other. Dragging an app to another tile, or to the float box, rewrites its rule. An app can
//! have several rules, each for the windows a title filter picks out (`filter`). Everything sits
//! at computed positions, so a drag knows where the pointer is from the dragged icon's own spot.
//! The map is as wide as the pane's cards (`Ui::card_w`): its tiles and chips share that width
//! out, and its labels sit on the page's text rail.

mod defaults;
mod drag;
mod filter;
#[cfg(test)]
mod tests;

use rune::{Cursor, El, PointerPress, Tx, el, row, text};
use rune_kit::{Menu as KitMenu, MenuItem, Placement};
use spaceman::WorkspaceId;

pub use defaults::{fixture_default_floats, poll as poll_default_floats};
pub use drag::Drag;
pub use filter::{FilterDraft, sheet as filter_sheet};

use crate::{
    Menu, Pane, Ui,
    apps::{self, App},
    controls::{self, METRICS, Paint},
    playground::{Scene, reset_fixture},
    rules::{Doc, Place, Rule},
    view::scroll_body,
};
use defaults::DefaultFloat;

const COLS: usize = 5;
const TILE_H: f32 = 100.0;
const GAP: f32 = 8.0;
/// A section label's line and the gap to what it names, as over a card.
const HEAD_H: f32 = 16.0;
const HEAD_GAP: f32 = METRICS.label_gap;
const GRID_TOP: f32 = HEAD_H + HEAD_GAP;
const SECTION_GAP: f32 = METRICS.section_gap;
/// Inside a tile: where its icons start, their size and spacing, and how many fit.
const TILE_PAD: f32 = 12.0;
const ICONS_TOP: f32 = 38.0;
const ICON: f32 = 24.0;
const ICON_GAP: f32 = 6.0;
const ICONS_PER_ROW: usize = 3;
const ICONS_SHOWN: usize = 6;
/// The float box and its chips.
const BOX_PAD: f32 = 8.0;
const CHIP_H: f32 = 32.0;
const CHIP_GAP: f32 = 8.0;
const CHIP_ICON: f32 = 20.0;
const CHIPS_PER_ROW: usize = 4;
/// Pointer travel before a press on an app becomes a drag.
const SLOP: f32 = 3.0;
/// The dot a title rule's icon wears.
const TITLE_DOT: f32 = 8.0;
/// Tile hover "+" button footprint.
const ADD_BTN: f32 = 22.0;
/// Beside the map's first label: a rule is a default for new windows, never a fence.
const OPTIONAL: &str = "Optional. Any window can move to any workspace";

pub(crate) const SCENES: &[Scene] = &[
    ("rules", fixture),
    ("rules-drag", |ui| {
        fixture(ui);
        ui.drag = Drag::fixture(&ui.doc, ui.card_w);
    }),
    ("rules-add", |ui| {
        fixture(ui);
        ui.open_add_menu(Place::Workspace(WorkspaceId::THREE));
    }),
    // A second Safari rule, for the windows a title filter picks out.
    ("rules-filter", |ui| {
        fixture(ui);
        filter::fixture_sheet(ui, "Docs");
    }),
    // The same sheet before anything is typed: Safari's every-window rule is taken.
    ("rules-filter-taken", |ui| {
        fixture(ui);
        ui.edit(|doc| doc.add_rule(filter::SAFARI, None, Place::Workspace(WorkspaceId::FOUR)));
        filter::fixture_sheet(ui, "");
    }),
    // A built-in float's choices, beside one a rule tiles.
    ("rules-default", |ui| {
        fixture(ui);
        defaults::fixture_menu(ui);
    }),
];

/// The fixture's rules, and Safari twice: its Work windows on 1 and its Claude windows on 2.
fn fixture(ui: &mut Ui) {
    reset_fixture(ui, Pane::Rules);
    ui.edit(|doc| {
        doc.add_rule(
            filter::SAFARI,
            Some("Work"),
            Place::Workspace(WorkspaceId::ONE),
        );
        doc.add_rule(
            filter::SAFARI,
            Some("Claude"),
            Place::Workspace(WorkspaceId::TWO),
        );
    });
}

/// Where everything in the map goes, from the rules.
struct Layout {
    grid: DropGrid,
    /// Rules by tile, in file order.
    routed: Vec<Vec<Rule>>,
    floating: Vec<Rule>,
    /// The built-in floats shown under the float box.
    defaults: Vec<DefaultFloat>,
}

impl Layout {
    /// The map for a pane whose cards are `width` wide, with no built-in float running.
    fn new(doc: &Doc, width: f32) -> Layout {
        Layout::with_running(doc, width, &[])
    }

    /// The map, with a chip for each of the `running` apps Spaceman floats by default.
    fn with_running(doc: &Doc, width: f32, running: &[String]) -> Layout {
        let rules = doc.rules();
        let defaults = defaults::listed(&rules, running);
        let tiles = doc.workspaces_with_referenced(WorkspaceId::numbered());
        let mut routed = vec![Vec::new(); tiles.len()];
        let mut floating = Vec::new();
        for rule in rules {
            match rule.place {
                Place::Workspace(workspace) => {
                    if let Some(index) = tiles.iter().position(|tile| *tile == workspace) {
                        routed[index].push(rule);
                    }
                }
                Place::Float | Place::Pin | Place::Ignore => floating.push(rule),
                // Tiling is the default, so a tile rule has no place on the map, except the
                // one that tiles a built-in float: that shows on its default chip.
                // `spaceman rules` and config.toml edit the others.
                Place::Tile => {}
            }
        }
        Layout {
            grid: DropGrid {
                width,
                tiles,
                floating_len: floating.len(),
            },
            routed,
            floating,
            defaults,
        }
    }

    /// The `slot`th icon in a tile, from the tile's top-left.
    fn icon_offset(slot: usize) -> (f32, f32) {
        let (col, row) = (slot % ICONS_PER_ROW, slot / ICONS_PER_ROW);
        (
            TILE_PAD + col as f32 * (ICON + ICON_GAP),
            ICONS_TOP + row as f32 * (ICON + ICON_GAP),
        )
    }

    /// A rule's item: its top-left in the map and its size.
    fn spot(&self, rule: &Rule) -> Option<((f32, f32), (f32, f32))> {
        if let Some(slot) = self.floating.iter().position(|r| r.index == rule.index) {
            return Some((self.grid.chip_origin(slot), (self.grid.chip_w(), CHIP_H)));
        }
        self.routed.iter().enumerate().find_map(|(tile, rules)| {
            let slot = rules.iter().position(|r| r.index == rule.index)?;
            let (x, y) = self.grid.tile_origin(tile);
            let (dx, dy) = Self::icon_offset(slot);
            Some(((x + dx, y + dy), (ICON, ICON)))
        })
    }
}

/// The map's geometry: the tiles and how many chips the float box holds. Drag handlers keep a
/// copy to hit-test the pointer.
#[derive(Clone, Debug)]
struct DropGrid {
    /// The map's width: the pane's card width.
    width: f32,
    tiles: Vec<WorkspaceId>,
    floating_len: usize,
}

impl DropGrid {
    /// A workspace tile's width: the map's, shared between the columns.
    fn tile_w(&self) -> f32 {
        (self.width - (COLS - 1) as f32 * GAP) / COLS as f32
    }

    /// A float chip's width: the box's inside, shared between a row of chips.
    fn chip_w(&self) -> f32 {
        (self.width - 2.0 * BOX_PAD - (CHIPS_PER_ROW - 1) as f32 * CHIP_GAP) / CHIPS_PER_ROW as f32
    }

    fn grid_rows(&self) -> usize {
        self.tiles.len().div_ceil(COLS)
    }

    fn grid_h(&self) -> f32 {
        let rows = self.grid_rows() as f32;
        rows * TILE_H + (rows - 1.0).max(0.0) * GAP
    }

    fn float_head_top(&self) -> f32 {
        GRID_TOP + self.grid_h() + SECTION_GAP
    }

    fn box_top(&self) -> f32 {
        self.float_head_top() + HEAD_H + HEAD_GAP
    }

    /// The float box holds its rules and the Add chip.
    fn box_h(&self) -> f32 {
        let rows = (self.floating_len + 1).div_ceil(CHIPS_PER_ROW) as f32;
        2.0 * BOX_PAD + rows * CHIP_H + (rows - 1.0) * CHIP_GAP
    }

    fn height(&self) -> f32 {
        self.box_top() + self.box_h()
    }

    fn tile_origin(&self, index: usize) -> (f32, f32) {
        let (col, row) = (index % COLS, index / COLS);
        (
            col as f32 * (self.tile_w() + GAP),
            GRID_TOP + row as f32 * (TILE_H + GAP),
        )
    }

    fn chip_origin(&self, slot: usize) -> (f32, f32) {
        let (col, row) = (slot % CHIPS_PER_ROW, slot / CHIPS_PER_ROW);
        (
            BOX_PAD + col as f32 * (self.chip_w() + CHIP_GAP),
            self.box_top() + BOX_PAD + row as f32 * (CHIP_H + CHIP_GAP),
        )
    }

    /// The place under a point in the map.
    fn target_at(&self, x: f32, y: f32) -> Option<Place> {
        if (0.0..=self.width).contains(&x)
            && (GRID_TOP - GAP..=GRID_TOP + self.grid_h() + GAP).contains(&y)
        {
            let col = ((x + GAP / 2.0) / (self.tile_w() + GAP))
                .floor()
                .clamp(0.0, (COLS - 1) as f32);
            let row = ((y - GRID_TOP + GAP / 2.0) / (TILE_H + GAP))
                .floor()
                .clamp(0.0, (self.grid_rows() - 1) as f32);
            let index = row as usize * COLS + col as usize;
            return self.tiles.get(index).map(|tile| Place::Workspace(*tile));
        }
        let top = self.float_head_top();
        ((0.0..=self.width).contains(&x)
            && (top..=self.box_top() + self.box_h() + GAP).contains(&y))
        .then_some(Place::Float)
    }
}

pub fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let layout = Layout::with_running(&ui.doc, ui.card_w, &ui.default_floats);
    let width = layout.grid.width;
    let view = MapView {
        ui,
        p,
        layout: &layout,
        active: ui
            .agent
            .as_ref()
            .map_or(&[][..], |agent| agent.active_workspaces.as_slice()),
        target: ui
            .drag
            .as_ref()
            .filter(|drag| drag.moved)
            .and_then(|drag| drag.target),
    };
    // The labels sit on the text rail, as over a card; the tiles and the float box take the
    // card's edges.
    let heading = |key: &str, title: &str, accessory: Option<El>, top: f32| {
        el().key(key)
            .absolute(0.0, top)
            .w(width)
            .child(controls::section_header(p, title, accessory))
    };
    let mut map = el()
        .key("map")
        .w(width)
        .h(layout.grid.height())
        .child(heading(
            "where",
            "Where new windows open",
            Some(controls::caption(p, OPTIONAL)),
            0.0,
        ));
    for (index, workspace) in layout.grid.tiles.iter().copied().enumerate() {
        let (x, y) = layout.grid.tile_origin(index);
        map = map.child(view.tile(index, workspace, layer).absolute(x, y));
    }
    map = map
        .child(heading(
            "float-heading",
            "Floating",
            None,
            layout.grid.float_head_top(),
        ))
        .child(view.float_box(layer));
    if let Some(drag) = ui.drag.as_ref().filter(|drag| drag.moved) {
        map = map.children(view.ghost(drag));
    }
    // Drag positions are in map coordinates, so scrolling the body doesn't move drop targets.
    // The built-in floats flow under the map: they are no drop target and take no rule.
    let rules = rune::col()
        .key("rules")
        .child(map)
        .children(view.default_floats(layer));
    scroll_body("rules-body", rules)
}

#[derive(Clone, Copy)]
struct MapView<'a> {
    ui: &'a Ui,
    p: Paint,
    layout: &'a Layout,
    active: &'a [WorkspaceId],
    target: Option<Place>,
}

impl MapView<'_> {
    fn tile(self, index: usize, workspace: WorkspaceId, layer: &mut Vec<El>) -> El {
        let c = &self.p.k.c;
        let rules = &self.layout.routed[index];
        let active = self.active.contains(&workspace);
        let target = self.target == Some(Place::Workspace(workspace));
        let border = if target {
            (1.5, c.border_focus)
        } else if active {
            (1.5, c.border_strong)
        } else {
            (self.p.hair, c.border_weak)
        };
        let mut tile = el()
            .key(format!("tile-{workspace}"))
            .role("group")
            .label(format!("Workspace {workspace}"))
            .size(self.layout.grid.tile_w(), TILE_H)
            .radius(self.p.k.radius.lg)
            .fill(if target { c.layer_02 } else { c.layer_01 })
            .border(border.0, border.1)
            .hover_group()
            .child(
                text(workspace.to_string())
                    .key("number")
                    .font(self.p.tabular(self.p.strong()))
                    .color(if active {
                        self.p.text()
                    } else {
                        self.p.muted()
                    })
                    .absolute(TILE_PAD, 10.0),
            )
            .child(
                self.add_button(Place::Workspace(workspace), layer)
                    .absolute(self.layout.grid.tile_w() - 30.0, 8.0),
            );
        let overflow = rules.len() > ICONS_SHOWN;
        for (slot, rule) in rules.iter().enumerate() {
            let (x, y) = Layout::icon_offset(slot);
            if overflow && slot == ICONS_SHOWN - 1 {
                tile = tile.child(
                    el().key("more")
                        .size(ICON, ICON)
                        .radius(self.p.k.radius.md)
                        .fill(c.layer_03)
                        .center()
                        .child(
                            text(format!("+{}", rules.len() - slot))
                                .font(self.p.tabular(self.p.tag()))
                                .color(self.p.muted()),
                        )
                        .absolute(x, y),
                );
                break;
            }
            let item = self.draggable(rule, self.app_icon(rule, ICON), layer);
            tile = tile.child(item.absolute(x, y));
        }
        tile
    }

    /// The float box: a chip per floating app, then Add.
    fn float_box(self, layer: &mut Vec<El>) -> El {
        let c = &self.p.k.c;
        let top = self.layout.grid.box_top();
        let target = self.target == Some(Place::Float);
        let mut area = el()
            .key("float-box")
            .w(self.layout.grid.width)
            .h(self.layout.grid.box_h())
            .radius(self.p.k.radius.lg)
            .fill(if target { c.layer_02 } else { c.layer_01 })
            .border(
                if target { 1.5 } else { self.p.hair },
                if target {
                    c.border_focus
                } else {
                    c.border_weak
                },
            )
            .absolute(0.0, top);
        for (slot, rule) in self.layout.floating.iter().enumerate() {
            let (x, y) = self.layout.grid.chip_origin(slot);
            let chip = self.chip(rule);
            area = area.child(self.draggable(rule, chip, layer).absolute(x, y - top));
        }
        let (x, y) = self.layout.grid.chip_origin(self.layout.floating.len());
        area.child(self.add_chip(layer).absolute(x, y - top))
    }

    fn chip(self, rule: &Rule) -> El {
        let c = &self.p.k.c;
        let name = self.rule_label(rule);
        row()
            .size(self.layout.grid.chip_w(), CHIP_H)
            .px(6.0)
            .gap(8.0)
            .center_y()
            .radius(self.p.k.radius.md)
            .fill(c.layer_02)
            .child(self.app_icon(rule, CHIP_ICON))
            .child(
                text(match rule.place {
                    Place::Ignore => format!("{name} · ignored"),
                    Place::Pin => format!("{name} · pinned"),
                    _ => name,
                })
                .key("name")
                .font(self.p.row_title())
                .color(self.p.text())
                .truncate()
                .shrink(),
            )
    }

    fn add_chip(self, layer: &mut Vec<El>) -> El {
        let c = &self.p.k.c;
        let trigger = row()
            .key("add-float")
            .role("button")
            .label("Add app")
            .size(self.layout.grid.chip_w(), CHIP_H)
            .px(8.0)
            .gap(6.0)
            .center_y()
            .radius(self.p.k.radius.md)
            .border(self.p.hair, c.border_base)
            .hover(c.hover)
            .press(c.pressed)
            .focusable(true)
            .focus_ring(2.0, -2.0, c.border_focus)
            .on_press(|ui: &mut Ui| ui.open_add_menu(Place::Float))
            .child(rune::icon(&rune_theme_opencode::icons::PLUS, 14.0).color(c.icon_muted))
            .child(
                text("Add app")
                    .font(self.p.row_title())
                    .color(self.p.muted()),
            );
        self.add_menu("add-float-menu", trigger, Place::Float, layer)
    }

    /// A tile's Add, shown while the pointer is over the tile or its menu is open.
    fn add_button(self, place: Place, layer: &mut Vec<El>) -> El {
        let c = &self.p.k.c;
        let open = self.ui.menu == Some(Menu::Add(place));
        let trigger = el()
            .key("add")
            .role("button")
            .label("Add an app here")
            .size(ADD_BTN, ADD_BTN)
            .center()
            .radius(self.p.k.radius.sm)
            .hover(c.hover)
            .press(c.pressed)
            .on_press(move |ui: &mut Ui| ui.open_add_menu(place))
            .child(rune::icon(&rune_theme_opencode::icons::PLUS, 14.0).color(c.icon_muted));
        let trigger = if open || self.ui.drag.is_some() {
            trigger.opacity(if open { 1.0 } else { 0.0 })
        } else {
            trigger.group_opacity(0.0, 1.0)
        };
        let key = match place {
            Place::Workspace(workspace) => format!("add-{workspace}-menu"),
            Place::Float | Place::Pin | Place::Tile | Place::Ignore => "add-menu".into(),
        };
        self.add_menu(&key, trigger, place, layer)
    }

    fn add_menu(self, key: &str, trigger: El, place: Place, layer: &mut Vec<El>) -> El {
        let open = self.ui.menu == Some(Menu::Add(place));
        let mut menu = KitMenu::new(key)
            .trigger(trigger)
            .placement(Placement::BottomStart)
            .gutter(4.0)
            .min_width(220.0)
            .open(open)
            .on_close(|ui: &mut Ui| ui.menu = None);
        if open {
            menu = menu.group_label("Running apps");
            if self.ui.running.is_empty() {
                menu = menu.item(MenuItem::new("No apps are running").disabled(true));
            }
            let ruled = filter::ruled_apps(&self.ui.doc);
            // Every running app is here, ruled or not: an app takes as many rules as it has
            // kinds of window. One with a rule already asks which windows this rule is for.
            for app in &self.ui.running {
                let bundle_id = app.bundle_id.clone();
                let lead = controls::icon_or_initial(
                    self.p,
                    self.ui.apps.cached(&bundle_id),
                    &app.name,
                    METRICS.icon,
                );
                let label = if ruled
                    .iter()
                    .any(|id| spaceman::config::same_bundle_id(id, &bundle_id))
                {
                    format!("{}…", app.name)
                } else {
                    app.name.clone()
                };
                menu = menu.item(
                    MenuItem::new(label)
                        .lead(lead)
                        .on_select(move |ui: &mut Ui| ui.add_app(&bundle_id, place)),
                );
            }
        }
        menu.build(self.p.k, layer)
    }

    /// `item` for `rule`, dragged to move it and right-clicked for its menu.
    fn draggable(self, rule: &Rule, item: El, layer: &mut Vec<El>) -> El {
        let index = rule.index;
        let Some((origin, size)) = self.layout.spot(rule) else {
            return item;
        };
        let dragging = self
            .ui
            .drag
            .as_ref()
            .is_some_and(|drag| drag.rule == index && drag.moved);
        let grid = self.layout.grid.clone();
        let drag_rule = rule.clone();
        let item = item
            .key(format!("rule-{index}"))
            .role("button")
            .label(self.rule_name(rule))
            .help(self.rule_help(rule))
            .cursor(Cursor::Grab)
            .opacity(if dragging { 0.3 } else { 1.0 })
            .on_drag(move |ui: &mut Ui, d: &mut rune::Drag, _: &mut Tx| {
                drag::drag(ui, d, &drag_rule, origin, size, |x, y| grid.target_at(x, y))
            })
            .on_secondary_press(move |ui: &mut Ui, press: PointerPress, _: &mut Tx| {
                ui.menu = Some(Menu::Rule(index, press));
            });
        let point = match self.ui.menu {
            Some(Menu::Rule(open, point)) if open == index => Some(point),
            _ => None,
        };
        let mut menu = rune_kit::context_menu(format!("rule-{index}-menu"), item, point)
            .on_close(|ui: &mut Ui| ui.menu = None);
        if point.is_some() {
            // An exact `title` rule keeps its matcher; config.toml edits that.
            if rule.bundle_id.is_some() && rule.title.is_none() {
                let editing = rule.clone();
                menu = menu.item(
                    MenuItem::new("Title contains…")
                        .on_select(move |ui: &mut Ui| ui.edit_filter(&editing)),
                );
            }
            let other = if rule.place == Place::Float {
                ("Pin on all workspaces", Place::Pin)
            } else {
                ("Float", Place::Float)
            };
            let expected = rule.clone();
            menu = menu.item(MenuItem::new(other.0).on_select(move |ui: &mut Ui| {
                ui.menu = None;
                ui.try_edit(|doc| doc.place_matching(&expected, other.1));
            }));
            let expected = rule.clone();
            menu = menu.item(MenuItem::new("Remove rule").on_select(move |ui: &mut Ui| {
                ui.menu = None;
                ui.try_edit(|doc| doc.remove_matching(&expected));
            }));
        }
        menu.build(self.p.k, layer)
    }

    /// The dragged item, following the pointer above everything else in the map.
    fn ghost(self, drag: &Drag) -> Option<El> {
        let rule = self
            .layout
            .routed
            .iter()
            .flatten()
            .chain(&self.layout.floating)
            .find(|rule| rule.index == drag.rule)?;
        let item = if drag.size.1 == CHIP_H {
            self.chip(rule)
        } else {
            self.app_icon(rule, ICON)
        };
        let mut ghost = item
            .key("ghost")
            .cursor(Cursor::Grabbing)
            .absolute(drag.origin.0 + drag.delta.0, drag.origin.1 + drag.delta.1);
        for shadow in &self.p.k.elevation.floating {
            ghost = ghost.box_shadow(*shadow);
        }
        Some(ghost)
    }

    fn rule_app<'a>(self, rule: &Rule) -> Option<&'a App>
    where
        Self: 'a,
    {
        self.ui.apps.cached(rule.bundle_id.as_deref()?)
    }

    fn rule_name(self, rule: &Rule) -> String {
        match (self.rule_app(rule), &rule.bundle_id, rule.title_filter()) {
            (Some(app), _, _) => app.name.clone(),
            (None, Some(bundle_id), _) => apps::fallback_name(bundle_id),
            (None, None, Some(title)) => title.to_owned(),
            (None, None, None) => "Any app".into(),
        }
    }

    /// A chip's name: the app, and the title filter that picks out some of its windows.
    fn rule_label(self, rule: &Rule) -> String {
        let name = self.rule_name(rule);
        match (&rule.bundle_id, rule.title_filter()) {
            (Some(_), Some(filter)) => format!("{name} “{filter}”"),
            _ => name,
        }
    }

    fn rule_help(self, rule: &Rule) -> String {
        let name = self.rule_name(rule);
        match (&rule.title, &rule.title_contains) {
            (Some(title), _) => format!("{name}, windows titled “{title}”"),
            (None, Some(part)) => format!("{name}, windows whose title contains “{part}”"),
            (None, None) => name,
        }
    }

    fn app_icon(self, rule: &Rule, size: f32) -> El {
        let icon =
            controls::icon_or_initial(self.p, self.rule_app(rule), &self.rule_name(rule), size);
        if rule.app_wide() {
            return icon;
        }
        // A rule for some of an app's windows wears a dot.
        let c = &self.p.k.c;
        icon.child(
            el().key("title-dot")
                .size(TITLE_DOT, TITLE_DOT)
                .radius(TITLE_DOT / 2.0)
                .fill(c.icon_accent)
                .border(1.5, c.layer_01)
                .absolute(size - 6.0, -2.0),
        )
    }
}
