//! Removing `[[rules]]` (or inline `rules = [...]`) entries without losing unrelated comments
//! set off by blank lines, such as section headings or commented-out rules. Comments placed
//! directly above a removed rule with no blank line stay attached to that rule and go with it.

use spaceman::config::toml_comments::{
    collect_detached_table_comments, detached_comments, join_comment_prefix, join_comment_trailing,
    next_table_after, next_value_key_after, prepend_decor_comment, splice_comment_after,
    trim_trailing_blank_lines,
};
pub(super) use spaceman::config::toml_comments::{
    explicit_table_position, merge_detached_comments, prepend_key_comment, remove_table_key,
};
use toml_edit::{Item, RawString, Value};

use super::Doc;

impl Doc {
    pub fn remove(&mut self, index: usize) {
        self.remove_entry("rules", index);
    }

    pub(super) fn remove_entry(&mut self, section: &str, index: usize) {
        enum Removed {
            None,
            Table {
                position: Option<isize>,
                comment: Option<String>,
                emptied: bool,
            },
            Inline {
                comment: Option<String>,
                emptied: bool,
            },
        }
        let removed = match self.doc.get_mut(section) {
            Some(Item::ArrayOfTables(rules)) if index < rules.len() => {
                let (position, comment) = rules
                    .get(index)
                    .map(|table| {
                        (
                            table.position(),
                            table
                                .decor()
                                .prefix()
                                .and_then(RawString::as_str)
                                .and_then(detached_comments),
                        )
                    })
                    .unwrap_or((None, None));
                rules.remove(index);
                Removed::Table {
                    position,
                    comment,
                    emptied: rules.is_empty(),
                }
            }
            Some(Item::Value(Value::Array(rules))) if index < rules.len() => {
                let comment = rules
                    .get(index)
                    .and_then(|value| value.decor().prefix())
                    .and_then(RawString::as_str)
                    .and_then(detached_comments);
                rules.remove(index);
                if rules.is_empty() {
                    let trailing = rules
                        .trailing()
                        .as_str()
                        .map(trim_trailing_blank_lines)
                        .filter(|text| text.contains('#') && !text.is_empty())
                        .map(|text| {
                            if text.ends_with('\n') {
                                text.to_owned()
                            } else {
                                format!("{text}\n")
                            }
                        });
                    let combined = match (comment, trailing) {
                        (Some(a), Some(b)) => Some(join_comment_trailing(&a, &b)),
                        (Some(a), None) => Some(a),
                        (None, Some(b)) => Some(b),
                        (None, None) => None,
                    };
                    Removed::Inline {
                        comment: combined,
                        emptied: true,
                    }
                } else {
                    if let Some(comment) = comment {
                        if let Some(next) = rules.get_mut(index) {
                            prepend_decor_comment(next.decor_mut(), &comment);
                        } else {
                            let trailing = rules.trailing().as_str().unwrap_or_default().to_owned();
                            rules.set_trailing(join_comment_trailing(&comment, &trailing));
                        }
                    }
                    Removed::Inline {
                        comment: None,
                        emptied: false,
                    }
                }
            }
            _ => Removed::None,
        };
        match removed {
            Removed::Table {
                position,
                comment,
                emptied,
            } => {
                if emptied {
                    self.doc.remove(section);
                }
                if let Some(comment) = comment {
                    self.splice_table_comment(section, position, index, &comment);
                }
            }
            Removed::Inline {
                comment,
                emptied: true,
            } => {
                let key_comment = self
                    .doc
                    .key(section)
                    .and_then(|key| key.leaf_decor().prefix())
                    .and_then(RawString::as_str)
                    .and_then(detached_comments);
                let next_root_key = next_value_key_after(self.doc.as_table(), section);
                self.doc.remove(section);
                let combined = match (key_comment, comment) {
                    (Some(a), Some(b)) => Some(join_comment_prefix(&a, &b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                if let Some(comment) = combined {
                    if let Some(next_key) = next_root_key
                        && let Some(mut key) = self.doc.key_mut(&next_key)
                    {
                        prepend_decor_comment(key.leaf_decor_mut(), &comment);
                    } else if let Some(target) = next_table_after(self.doc.as_table_mut(), None) {
                        prepend_decor_comment(target.decor_mut(), &comment);
                    } else {
                        let trailing = self.doc.trailing().as_str().unwrap_or_default().to_owned();
                        self.doc
                            .set_trailing(join_comment_trailing(&comment, &trailing));
                    }
                }
            }
            Removed::Inline { emptied: false, .. } | Removed::None => {}
        }
    }

    /// Removes top-level table `key` (and any subtables inside it), preserving detached
    /// comments set off by a blank line above any removed table header or scalar key.
    pub(super) fn remove_table(&mut self, key: &str) {
        let mut comments = Vec::new();
        let mut inline_comment = None;
        let next_root_key = next_value_key_after(self.doc.as_table(), key);
        match self.doc.get(key) {
            Some(Item::Table(table)) => {
                collect_detached_table_comments(table, None, &mut comments);
            }
            Some(Item::Value(_)) => {
                inline_comment = self
                    .doc
                    .key(key)
                    .and_then(|k| k.leaf_decor().prefix())
                    .and_then(RawString::as_str)
                    .and_then(detached_comments);
            }
            _ => {}
        }
        self.doc.remove(key);
        self.splice_removed_table_comments(comments, inline_comment, next_root_key);
    }

    /// Removes scalar key `key_name` from the table at `path` (`["settings", "gaps"]` for
    /// `[settings.gaps]`), preserving any detached comment separated by a blank line above that
    /// key. Inline tables have no such comments to keep and just lose the key.
    pub(super) fn remove_key_in_table(&mut self, path: &[&str], key_name: &str) {
        let Some((first, rest)) = path.split_first() else {
            return;
        };
        let Some(mut item) = self.doc.as_table_mut().get_mut(first) else {
            return;
        };
        let mut enclosing_header = item.as_table().and_then(explicit_table_position);
        for name in rest {
            let Some(next) = item
                .as_table_like_mut()
                .and_then(|table| table.get_mut(name))
            else {
                return;
            };
            if let Some(pos) = next.as_table().and_then(explicit_table_position) {
                enclosing_header = Some(pos);
            }
            item = next;
        }
        let removed = match item.as_table_mut() {
            Some(table) => {
                let pos = explicit_table_position(table).or(enclosing_header);
                remove_table_key(table, key_name).map(|comment| (pos, comment))
            }
            None => {
                if let Some(table) = item.as_table_like_mut() {
                    table.remove(key_name);
                }
                None
            }
        };
        if let Some((pos, comment)) = removed {
            self.splice_detached_after_table(pos, comment);
        }
    }

    /// Splices a detached comment that belonged to the end of the table at `table_position`
    /// onto the following table header, or into the document's trailing decor.
    pub(super) fn splice_detached_after_table(
        &mut self,
        table_position: Option<isize>,
        comment: String,
    ) {
        self.splice_removed_table_comments(vec![(table_position, comment)], None, None);
    }

    /// Removes nested table `child` (explicit, dotted, or inline) from top-level table `parent`,
    /// preserving any detached comment set off by a blank line above the removed subtable or key.
    pub(super) fn remove_subtable(&mut self, parent: &str, child: &str) {
        let mut comments = Vec::new();
        match self.doc.get_mut(parent) {
            Some(Item::Table(table)) => {
                let parent_header = explicit_table_position(table);
                match table.get(child) {
                    Some(Item::Table(sub)) => {
                        collect_detached_table_comments(sub, parent_header, &mut comments);
                        table.remove(child);
                    }
                    Some(Item::Value(_)) => {
                        if let Some(comment) = remove_table_key(table, child) {
                            comments.push((parent_header, comment));
                        }
                    }
                    _ => {
                        table.remove(child);
                    }
                }
            }
            Some(item) => {
                if let Some(table) = item.as_table_like_mut() {
                    table.remove(child);
                }
            }
            None => {}
        }
        self.splice_removed_table_comments(comments, None, None);
    }

    fn splice_removed_table_comments(
        &mut self,
        mut comments: Vec<(Option<isize>, String)>,
        inline_comment: Option<String>,
        next_root_key: Option<String>,
    ) {
        if let Some(comment) = inline_comment {
            if let Some(next_key) = next_root_key
                && let Some(mut key) = self.doc.key_mut(&next_key)
            {
                prepend_decor_comment(key.leaf_decor_mut(), &comment);
            } else if let Some(target) = next_table_after(self.doc.as_table_mut(), None) {
                prepend_decor_comment(target.decor_mut(), &comment);
            } else {
                let trailing = self.doc.trailing().as_str().unwrap_or_default().to_owned();
                self.doc
                    .set_trailing(join_comment_trailing(&comment, &trailing));
            }
        }
        comments.sort_by_key(|(pos, _)| *pos);
        // Splice in reverse order so multiple detached headings prepended onto the
        // same following table keep their original top-to-bottom order.
        for (pos, comment) in comments.into_iter().rev() {
            splice_comment_after(&mut self.doc, pos, &comment);
        }
    }

    fn splice_table_comment(
        &mut self,
        section: &str,
        removed_position: Option<isize>,
        index: usize,
        comment: &str,
    ) {
        if let Some(pos) = removed_position
            && let Some(target) = next_table_after(self.doc.as_table_mut(), Some(pos))
        {
            prepend_decor_comment(target.decor_mut(), comment);
            return;
        }
        if let Some(Item::ArrayOfTables(entries)) = self.doc.get_mut(section)
            && let Some(next) = entries.get_mut(index)
        {
            prepend_decor_comment(next.decor_mut(), comment);
            return;
        }
        let trailing = self.doc.trailing().as_str().unwrap_or_default().to_owned();
        self.doc
            .set_trailing(join_comment_trailing(comment, &trailing));
    }
}
