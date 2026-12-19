//! What the Workspace HUD shows: each display's row of workspaces, with their layouts and
//! the apps in them. Title-free: bundle IDs and preview rects only.

use super::{bridge::hud_preview_rect, *};

impl<B: WorkspaceBackend> WorkspaceRuntime<B> {
    /// Per display (left to right then top to bottom), its visible and occupied workspaces, plus
    /// its first empty enabled workspace when the visible one is already occupied.
    pub(super) fn workspace_menu(
        &self,
        visible: &[ResolvedWorkspace],
        outputs: &macos::DisplayOutputs,
    ) -> Vec<status_item::DisplayWorkspaces> {
        let per_display = self.config.per_display_workspaces();
        let focused = self
            .focus
            .live_shown_focus()
            .filter(|(window, _)| {
                self.focus.empty_choice().is_none()
                    && self.focus.guarded_window() != Some(window)
                    && !self.parked.contains_key(window)
            })
            .map(|(window, workspace)| {
                if self.stays_on_screen(window) {
                    *workspace
                } else {
                    self.workspaces
                        .workspace_of_any(window)
                        .unwrap_or(*workspace)
                }
            })
            .or(self.focus.history().current)
            .map(|workspace| self.visible_workspace_for_display(workspace, visible, outputs));
        let sections: Vec<_> = outputs
            .ordered()
            .into_iter()
            .filter_map(|display| {
                let current = visible
                    .iter()
                    .find(|resolved| resolved.display_id == display.id)
                    .map(|resolved| resolved.workspace);
                let workspaces = self
                    .menu_workspaces(&display.id, current, outputs)
                    .into_iter()
                    .map(|workspace| {
                        let mut apps = Vec::new();
                        for window in self.workspaces.windows(workspace) {
                            if !apps.contains(&window.app.pid) {
                                apps.push(window.app.pid);
                            }
                        }
                        status_item::MenuWorkspace {
                            workspace,
                            current: current == Some(workspace),
                            apps,
                        }
                    })
                    .collect::<Vec<_>>();
                (!workspaces.is_empty()).then_some((display, current, workspaces))
            })
            .collect();
        let shortcut_section = per_display.then(|| {
            sections
                .iter()
                .position(|(_, current, _)| focused.is_some() && *current == focused)
                .or_else(|| {
                    let display_id = &outputs.resolve(self.workspaces.assignment(focused?)).id;
                    sections
                        .iter()
                        .position(|(display, _, _)| display.id == *display_id)
                })
                .or_else(|| {
                    sections
                        .iter()
                        .position(|(display, _, _)| display.id == outputs.main().id)
                })
                .unwrap_or(0)
        });
        sections
            .into_iter()
            .enumerate()
            .map(
                |(index, (display, _, workspaces))| status_item::DisplayWorkspaces {
                    display: outputs.label(display),
                    bind_number_shortcuts: !per_display || shortcut_section == Some(index),
                    workspaces,
                },
            )
            .collect()
    }

    /// The menu-bar glyphs: each managed display's visible workspace, left to right, with
    /// portrait glyphs drawn tall and each display named for VoiceOver. A compact menu bar
    /// icon (`settings.menu_bar_icon = "compact"`) keeps only the focused workspace's glyph.
    pub(super) fn status_layouts(
        &self,
        visible: &[ResolvedWorkspace],
        outputs: &macos::DisplayOutputs,
    ) -> Vec<status_item::WorkspaceLayout> {
        let ordered = outputs.ordered();
        let mut shown: Vec<&ResolvedWorkspace> = visible
            .iter()
            .filter(|resolved| self.scope.manages_selector(&resolved.selector))
            .collect();
        shown.sort_by_key(|resolved| {
            ordered
                .iter()
                .position(|display| display.id == resolved.display_id)
                .unwrap_or(usize::MAX)
        });
        if self.config.menu_bar_icon() == crate::config::MenuBarIcon::Compact {
            // One glyph: the focused workspace's display, or the first one before any focus.
            let focused = self.focus.history().current;
            let keep = shown
                .iter()
                .position(|resolved| Some(resolved.workspace) == focused)
                .unwrap_or(0);
            shown = shown.into_iter().skip(keep).take(1).collect();
        }
        shown
            .into_iter()
            .map(|resolved| {
                let display = ordered
                    .iter()
                    .find(|display| display.id == resolved.display_id);
                let portrait = display.copied().is_some_and(shows_portrait);
                status_item::WorkspaceLayout {
                    workspace: resolved.workspace.to_string(),
                    mode: self.workspace_preview(resolved.workspace, hud_preview_rect(portrait)),
                    portrait,
                    display: display.map(|display| outputs.label(display)),
                }
            })
            .collect()
    }

    /// The HUD for an action on `workspace`. `from` is the workspace a switch left on that
    /// workspace's display, so the HUD can start there.
    pub(super) fn hud_for(
        &self,
        workspace: WorkspaceId,
        kind: UiHudKind,
        from: Option<WorkspaceId>,
        outputs: &macos::DisplayOutputs,
    ) -> Box<UiHudEvent> {
        let visible = self.visible_workspaces(outputs);
        let displays = outputs
            .displays()
            .iter()
            .take(HUD_MAX_DISPLAYS)
            .map(|display| {
                let current = visible
                    .iter()
                    .find(|resolved| resolved.display_id == display.id)
                    .map(|resolved| resolved.workspace);
                let from = from.filter(|from| {
                    *from != workspace
                        && current == Some(workspace)
                        && outputs.resolve(self.workspaces.assignment(*from)).id == display.id
                });
                let portrait = shows_portrait(display);
                UiHudDisplay {
                    id: display.id.clone(),
                    visible: current,
                    from,
                    workspaces: self
                        .listed_workspaces(&display.id, current, outputs)
                        .into_iter()
                        .map(|workspace| self.hud_workspace(workspace, hud_preview_rect(portrait)))
                        .collect(),
                    order: self.ordered_workspaces_for_display(&display.id, outputs),
                    portrait,
                }
            })
            .collect();
        Box::new(UiHudEvent {
            workspace,
            kind,
            displays,
        })
    }

    /// `workspace` for the HUD, its tiles in `preview` space.
    fn hud_workspace(&self, workspace: WorkspaceId, preview: crate::Rect) -> UiHudWorkspace {
        let fullscreen = self.workspaces.deck(workspace).is_monocle();
        let engine = self.workspaces.engine(workspace);
        let preferred_slot = fullscreen
            .then(|| {
                self.workspaces
                    .preferred_focus(workspace)
                    .and_then(|window| engine.slot_for_window(&window))
            })
            .flatten();
        let to_hud_tile = |placement: crate::Placement| UiHudTile {
            key: placement.slot.0,
            rect: placement.frame,
            bundle: placement
                .window
                .as_ref()
                .and_then(|window| self.bundle_id(&window.app))
                .map(str::to_owned),
        };
        let mut placements = engine.preview_placements(preview).into_iter();
        let mut tiles: Vec<UiHudTile> = placements
            .by_ref()
            .take(HUD_MAX_TILES)
            .map(&to_hud_tile)
            .collect();
        // If a Fullscreen Layout workspace has more than HUD_MAX_TILES windows and the
        // front window sits past the cap, keep it in the last visible slot so front_tile
        // never misreports tiles[0] as front.
        if let Some(slot) = preferred_slot
            && !tiles.iter().any(|tile| tile.key == slot.0)
            && let Some(front) = placements.find(|placement| placement.slot == slot)
            && let Some(last) = tiles.last_mut()
        {
            *last = to_hud_tile(front);
        }
        let front_tile = if fullscreen {
            preferred_slot
                .map(|slot| slot.0)
                .filter(|key| tiles.iter().any(|tile| tile.key == *key))
                .or_else(|| tiles.first().map(|tile| tile.key))
        } else {
            None
        };
        let mut owned: Vec<_> = self
            .workspaces
            .floating_entries()
            .filter(|(_, owner)| *owner == workspace)
            .map(|(window, _)| window)
            .collect();
        owned.sort_by_key(|window| (window.app.pid, window.window_id));
        let mut floating: Vec<String> = Vec::new();
        for window in owned {
            if floating.len() == HUD_MAX_FLOATING {
                break;
            }
            if let Some(bundle) = self.bundle_id(&window.app)
                && !floating.iter().any(|known| known == bundle)
            {
                floating.push(bundle.to_owned());
            }
        }
        UiHudWorkspace {
            workspace,
            fullscreen,
            front_tile,
            tiles,
            floating,
        }
    }
}

/// Whether the menu bar and HUD draw `display` tall: when its frame stands taller than it
/// is wide. The one test both use, so a nearly square display gets the same shape in each.
const fn shows_portrait(display: &macos::DisplayOutput) -> bool {
    display.frame.height > display.frame.width
}
