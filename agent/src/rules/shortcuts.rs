//! `[shortcuts]` as Settings › Shortcuts edits it: one binding at a time, in place, so comments
//! and every other binding survive. A built-in shortcut moved to a new chord leaves `none` on
//! its old one, and moving it back home removes both.

use spaceman::{
    WorkspaceId,
    shortcuts::{self, Chord, Command, Key, Modifiers, Shortcuts},
};
use toml_edit::{Item, Table, TableLike, value};

use super::{
    Doc,
    comments::{
        explicit_table_position, merge_detached_comments, prepend_key_comment, remove_table_key,
    },
};

impl Doc {
    /// `[shortcuts]` as Spaceman reads it, or the built-ins while the file has an error.
    /// Cached on `Doc` and invalidated automatically on any document mutation.
    pub fn shortcuts(&self) -> Shortcuts {
        self.doc.shortcuts()
    }

    /// Whether `[shortcuts]` customizes any shortcut shown in Settings › Shortcuts.
    /// `option_click_keep_visible` is a `config.toml`-only preference and does not count as
    /// custom shortcuts.
    pub fn has_custom_shortcuts(&self) -> bool {
        self.shortcuts_table().is_some_and(|table| {
            table
                .iter()
                .any(|(key, _)| key != "option_click_keep_visible")
        })
    }

    /// Gives `command` (in `spaceman ctl` syntax) the one chord `chord`, or none at all.
    /// `default` is the chord its built-in shortcut uses, if it has one.
    pub fn set_shortcut(&mut self, command: &str, default: Option<Chord>, chord: Option<Chord>) {
        let Ok(Some(target)) = shortcuts::parse_command(command) else {
            return;
        };
        let shortcuts = self.shortcuts();
        let named = self.named_workspaces();
        let default = default.filter(|_| shortcuts.defaults);
        let shortcuts_header = self
            .doc
            .get("shortcuts")
            .and_then(Item::as_table)
            .and_then(explicit_table_position);
        let bindings = self.bindings_mut();
        let bindings_pos = explicit_table_position(bindings).or(shortcuts_header);
        let ours = bound_keys(bindings, |bound| bound == Some(&target));
        let mut vacated_built_ins = Vec::new();
        let mut detached = None;
        for key in ours {
            if let Ok(old) = shortcuts::parse_chord(&key) {
                let keep_as_none = chord != Some(old)
                    && (default == Some(old) || is_implicit_shortcut(old, &shortcuts, &named));
                if keep_as_none {
                    super::set_table_item(bindings, &key, value("none"));
                    continue;
                }
                if default != Some(old)
                    && chord != Some(old)
                    && is_implicit_shortcut(old, &shortcuts, &named)
                {
                    vacated_built_ins.push(old);
                }
                if chord == Some(old) && default != Some(old) {
                    continue;
                }
            }
            detached = merge_detached_comments(detached, remove_table_key(bindings, &key));
        }
        if let Some(chord) = chord {
            if default == Some(chord) {
                detached = merge_detached_comments(detached, remove_chord(bindings, chord));
            } else if let Some(existing) = find_chord(bindings, chord) {
                super::set_table_item(bindings, &existing, value(command));
            } else {
                let key = chord.source();
                bindings.insert(&key, value(command));
                if let Some(comment) = detached.take() {
                    prepend_key_comment(bindings, &key, &comment);
                }
            }
        }
        // Moving or clearing a command that had taken over another built-in chord leaves `none`
        // on that chord so the previously cleared or moved built-in shortcut stays inactive.
        for vacated in vacated_built_ins {
            if find_chord(bindings, vacated).is_none() {
                let key = vacated.source();
                bindings.insert(&key, value("none"));
                if let Some(comment) = detached.take() {
                    prepend_key_comment(bindings, &key, &comment);
                }
            }
        }
        // The built-in shortcut keeps its chord unless something claims it.
        if let Some(default) = default
            && chord != Some(default)
            && find_chord(bindings, default).is_none()
        {
            let key = default.source();
            bindings.insert(&key, value("none"));
            if let Some(comment) = detached.take() {
                prepend_key_comment(bindings, &key, &comment);
            }
        }
        if let Some(comment) = detached {
            self.splice_detached_after_table(bindings_pos, comment);
        }
        self.tidy_shortcuts();
    }

    /// Sets the modifiers every built-in shortcut holds. A built-in shortcut unbound with
    /// `none` stays unbound on its new chord; fixed chords (such as Scratchpad's `alt+\`)
    /// stay put because they do not follow `modifier`.
    pub fn set_shortcut_modifier(&mut self, modifier: Modifiers) {
        let shortcuts = self.shortcuts();
        let old = shortcuts.modifier;
        if old == modifier {
            return;
        }
        if shortcuts.defaults {
            let named = self.named_workspaces();
            let shortcuts_header = self
                .doc
                .get("shortcuts")
                .and_then(Item::as_table)
                .and_then(explicit_table_position);
            let bindings = self.bindings_mut();
            let bindings_pos = explicit_table_position(bindings).or(shortcuts_header);
            let unbound = bound_keys(bindings, |bound| bound.is_none());
            let overridden = bound_keys(bindings, |bound| bound.is_some());
            let mut suppress_moved = Vec::new();
            let mut detached = None;
            for key in unbound {
                let Ok(chord) = shortcuts::parse_chord(&key) else {
                    continue;
                };
                if !shortcuts::is_built_in_chord(chord, old, &named) {
                    continue;
                }
                detached = merge_detached_comments(detached, remove_table_key(bindings, &key));
                suppress_moved.push(chord);
            }
            for key in overridden {
                let Ok(chord) = shortcuts::parse_chord(&key) else {
                    continue;
                };
                if shortcuts::is_built_in_chord(chord, old, &named) {
                    suppress_moved.push(chord);
                }
            }
            for chord in suppress_moved {
                let moved = shortcuts::retarget_built_in(chord, old, modifier);
                if find_chord(bindings, moved).is_none() {
                    let key = moved.source();
                    bindings.insert(&key, value("none"));
                    if let Some(comment) = detached.take() {
                        prepend_key_comment(bindings, &key, &comment);
                    }
                }
            }
            if let Some(comment) = detached {
                self.splice_detached_after_table(bindings_pos, comment);
            }
        }
        if modifier == Modifiers::OPTION {
            self.shortcuts_table_mut();
            self.remove_key_in_table(&["shortcuts"], "modifier");
        } else {
            let table = self.shortcuts_table_mut();
            super::set_table_item(table, "modifier", value(modifier.source()));
        }
        self.tidy_shortcuts();
    }

    /// Back to the built-in shortcuts: `[shortcuts]` leaves the file, keeping
    /// `option_click_keep_visible` if configured in `config.toml`.
    pub fn reset_shortcuts(&mut self) {
        if self
            .shortcuts_table()
            .is_some_and(|table| table.contains_key("option_click_keep_visible"))
        {
            self.remove_key_in_table(&["shortcuts"], "defaults");
            self.remove_key_in_table(&["shortcuts"], "modifier");
            self.remove_subtable("shortcuts", "bindings");
            self.tidy_shortcuts();
        } else {
            self.remove_table("shortcuts");
        }
    }

    /// Puts Switch to space 1–10 back on their built-in chords and leaves every other shortcut.
    pub fn reset_switch_shortcuts(&mut self) {
        let modifier = self.shortcuts().modifier;
        for number in 1..=10 {
            let default = shortcuts::Chord {
                modifiers: shortcuts::numbered_switch_modifiers(modifier),
                key: shortcuts::Key::Number(number),
            };
            self.set_shortcut(&format!("switch {number}"), Some(default), Some(default));
        }
    }

    fn shortcuts_table(&self) -> Option<&dyn TableLike> {
        self.doc.get("shortcuts").and_then(Item::as_table_like)
    }

    fn shortcuts_table_mut(&mut self) -> &mut Table {
        promote_table_at(self.doc.as_table_mut(), "shortcuts", true)
    }

    fn bindings_mut(&mut self) -> &mut Table {
        promote_table_at(self.shortcuts_table_mut(), "bindings", false)
    }

    /// Drops a `[shortcuts.bindings]` or `[shortcuts]` table an edit emptied.
    fn tidy_shortcuts(&mut self) {
        let bindings_empty = self
            .doc
            .get("shortcuts")
            .and_then(Item::as_table_like)
            .and_then(|table| table.get("bindings"))
            .and_then(Item::as_table_like)
            .is_some_and(TableLike::is_empty);
        if bindings_empty {
            self.remove_subtable("shortcuts", "bindings");
        }
        if self
            .doc
            .get("shortcuts")
            .and_then(Item::as_table_like)
            .is_some_and(TableLike::is_empty)
        {
            self.remove_table("shortcuts");
        }
    }
}

/// Returns `parent[name]` as a standard `Table`, promoting an inline table cleanly:
/// any leading comments/blank lines on `Key::leaf_decor()` move onto the new table's own
/// `decor` (and `leaf_decor` is cleared so `toml_edit` never emits them inside `[...]`).
fn promote_table_at<'a>(
    parent: &'a mut Table,
    name: &str,
    implicit_if_missing: bool,
) -> &'a mut Table {
    if matches!(
        parent.get(name),
        Some(Item::Value(toml_edit::Value::InlineTable(_)))
    ) {
        let prefix = parent
            .key(name)
            .and_then(|key| key.leaf_decor().prefix())
            .and_then(toml_edit::RawString::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(mut key) = parent.key_mut(name) {
            key.leaf_decor_mut().clear();
        }
        if let Some(Item::Value(toml_edit::Value::InlineTable(inline))) = parent.get_mut(name) {
            let suffix = inline
                .decor()
                .suffix()
                .and_then(toml_edit::RawString::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            let mut promoted = std::mem::take(inline).into_table();
            if let Some(prefix) = prefix {
                promoted.decor_mut().set_prefix(prefix);
            }
            if let Some(suffix) = suffix {
                promoted.decor_mut().set_suffix(suffix);
            }
            if let Some(slot) = parent.get_mut(name) {
                *slot = Item::Table(promoted);
            }
        }
    } else if parent.get(name).is_some_and(|item| !item.is_table()) {
        if let Some(mut key) = parent.key_mut(name) {
            key.leaf_decor_mut().clear();
        }
        if let Some(slot) = parent.get_mut(name) {
            *slot = Item::Table(Table::new());
        }
    }
    let item = parent.entry(name).or_insert_with(|| {
        if implicit_if_missing {
            implicit_table()
        } else {
            Item::Table(Table::new())
        }
    });
    let Item::Table(table) = item else {
        unreachable!("just made a table")
    };
    table
}

fn implicit_table() -> Item {
    let mut table = Table::new();
    table.set_implicit(true);
    Item::Table(table)
}

/// The keys of every binding whose command passes `keep` (`None` for `none`).
fn bound_keys(bindings: &dyn TableLike, keep: impl Fn(Option<&Command>) -> bool) -> Vec<String> {
    bindings
        .iter()
        .filter(|(_, item)| {
            item.as_str()
                .and_then(|source| shortcuts::parse_command(source).ok())
                .is_some_and(|command| keep(command.as_ref()))
        })
        .map(|(key, _)| key.to_owned())
        .collect()
}

/// The key that spells `chord`, however it is written (`alt+h`, `Option + H`).
fn find_chord(bindings: &dyn TableLike, chord: Chord) -> Option<String> {
    bindings
        .iter()
        .map(|(key, _)| key)
        .find(|key| shortcuts::parse_chord(key).is_ok_and(|parsed| parsed == chord))
        .map(str::to_owned)
}

fn remove_chord(bindings: &mut Table, chord: Chord) -> Option<String> {
    let key = find_chord(bindings, chord)?;
    remove_table_key(bindings, &key)
}

/// Whether removing `chord` from `[shortcuts.bindings]` would re-expose an implicit shortcut
/// (a built-in default under `shortcuts.defaults`, or a fixed Scratchpad chord).
fn is_implicit_shortcut(chord: Chord, shortcuts: &Shortcuts, named: &[WorkspaceId]) -> bool {
    (shortcuts.defaults && shortcuts::is_built_in_chord(chord, shortcuts.modifier, named))
        || (shortcuts.scratchpad && is_scratchpad_chord(chord))
}

fn is_scratchpad_chord(chord: Chord) -> bool {
    chord.key == Key::Character('\\')
        && !chord.modifiers.control
        && !chord.modifiers.command
        && chord.modifiers.option
}

#[cfg(test)]
mod tests;
