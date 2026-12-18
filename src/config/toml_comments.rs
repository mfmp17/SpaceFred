//! Shared `toml_edit` comment-preservation helpers used by both the CLI config merger
//! (`src/cli/merge.rs`) and Settings's in-place editor (`agent/src/rules/comments.rs`).
//!
//! Comments placed directly above a removed key or table with no blank line are treated as
//! attached to that item and removed with it; comments separated by at least one blank line
//! (section headings, commented-out examples) stay in the file, moving onto the next key,
//! next table header, or the document's trailing decor.

use toml_edit::{Decor, DocumentMut, Item, RawString, Table};

/// Returns comments in `prefix` separated from the following item by at least one blank line,
/// ending in a newline. Comments directly above the item (no blank line) return `None`.
#[must_use]
pub fn detached_comments(prefix: &str) -> Option<String> {
    if !prefix.contains('#') {
        return None;
    }
    let mut last_blank_end = None;
    let mut offset = 0;
    for line in prefix.split_inclusive('\n') {
        offset += line.len();
        // A whole line only: indentation before the item itself is not a blank line.
        if line.ends_with('\n') && line.trim().is_empty() {
            last_blank_end = Some(offset);
        }
    }
    let kept = trim_trailing_blank_lines(&prefix[..last_blank_end?]);
    if !kept.contains('#') || kept.is_empty() {
        return None;
    }
    if kept.ends_with('\n') {
        Some(kept.to_owned())
    } else {
        Some(format!("{kept}\n"))
    }
}

/// Convenience wrapper for `detached_comments` over an optional `RawString`.
#[must_use]
pub fn detached_prefix(prefix: Option<&RawString>) -> Option<String> {
    prefix
        .and_then(RawString::as_str)
        .and_then(detached_comments)
}

/// Strips trailing blank lines while preserving each kept line's line ending.
#[must_use]
pub fn trim_trailing_blank_lines(s: &str) -> &str {
    let mut end = s.len();
    for line in s.split_inclusive('\n').rev() {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        if content.trim().is_empty() {
            end -= line.len();
        } else {
            break;
        }
    }
    &s[..end]
}

/// Prepends `comment` above what `decor` leads, keeping a blank line between them.
pub fn prepend_decor_comment(decor: &mut Decor, comment: &str) {
    let existing = decor
        .prefix()
        .and_then(RawString::as_str)
        .unwrap_or_default()
        .to_owned();
    decor.set_prefix(join_comment_prefix(comment, &existing));
}

/// Joins `comment` ahead of an item's existing prefix, ensuring a blank line separates them.
#[must_use]
pub fn join_comment_prefix(comment: &str, existing: &str) -> String {
    if existing.is_empty() {
        format!("{comment}\n")
    } else if existing.starts_with('\n') || existing.starts_with("\r\n") {
        format!("{comment}{existing}")
    } else {
        format!("{comment}\n{existing}")
    }
}

/// Joins `comment` ahead of trailing document/array text, ensuring a blank line when needed.
#[must_use]
pub fn join_comment_trailing(comment: &str, existing: &str) -> String {
    if existing.is_empty() {
        comment.to_owned()
    } else if existing.starts_with('\n') || existing.starts_with("\r\n") {
        format!("{comment}{existing}")
    } else {
        format!("{comment}\n{existing}")
    }
}

/// Combines two optional detached-comment blocks in document order.
#[must_use]
pub fn merge_detached_comments(first: Option<String>, second: Option<String>) -> Option<String> {
    match (first, second) {
        (Some(a), Some(b)) => Some(join_comment_prefix(&a, &b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Prepends `comment` onto `key_name`'s leaf decor in `table`, if present.
pub fn prepend_key_comment(table: &mut Table, key_name: &str, comment: &str) {
    if let Some(mut key) = table.key_mut(key_name) {
        prepend_decor_comment(key.leaf_decor_mut(), comment);
    }
}

/// Returns the first scalar/value key in `table` appearing after `key_name`.
#[must_use]
pub fn next_value_key_after(table: &Table, key_name: &str) -> Option<String> {
    let mut saw_key = false;
    for (key, item) in table.iter() {
        if saw_key && item.is_value() {
            return Some(key.to_owned());
        }
        if key == key_name {
            saw_key = true;
        }
    }
    None
}

/// Removes `key_name` from `table`, preserving any detached comment set off by a blank line
/// above that key. If a following value key exists in `table`, the comment is prepended onto
/// it immediately; otherwise it is returned so the caller can attach it to a newly inserted key
/// or splice it after `table`.
pub fn remove_table_key(table: &mut Table, key_name: &str) -> Option<String> {
    let detached = table
        .key(key_name)
        .and_then(|key| detached_prefix(key.leaf_decor().prefix()));
    let next_key = detached
        .as_ref()
        .and_then(|_| next_value_key_after(table, key_name));
    table.remove(key_name);
    let comment = detached?;
    if let Some(next_key) = next_key
        && let Some(mut key) = table.key_mut(&next_key)
    {
        prepend_decor_comment(key.leaf_decor_mut(), &comment);
        None
    } else {
        Some(comment)
    }
}

/// Returns `table`'s document position only when it has its own explicit `[header]` (not an
/// implicit or dotted intermediate table created by `a.b = c`).
#[must_use]
pub fn explicit_table_position(table: &Table) -> Option<isize> {
    (!table.is_implicit() && !table.is_dotted())
        .then(|| table.position())
        .flatten()
}

/// Collects every detached comment above explicit table headers and scalar keys within `table`,
/// threading the enclosing explicit header's document position down through implicit/dotted
/// subtables so comments stay anchored to their real section instead of teleporting to EOF.
pub fn collect_detached_table_comments(
    table: &Table,
    enclosing_header: Option<isize>,
    out: &mut Vec<(Option<isize>, String)>,
) {
    let own_header = explicit_table_position(table);
    let header = own_header.or(enclosing_header);
    if !table.is_implicit()
        && !table.is_dotted()
        && let Some(comment) = detached_prefix(table.decor().prefix())
    {
        out.push((header, comment));
    }
    for (key, item) in table.iter() {
        match item {
            Item::Table(sub) => collect_detached_table_comments(sub, header, out),
            Item::ArrayOfTables(array) => {
                for sub in array.iter() {
                    collect_detached_table_comments(sub, header, out);
                }
            }
            Item::Value(_) => {
                if let Some(comment) = table
                    .key(key)
                    .and_then(|k| detached_prefix(k.leaf_decor().prefix()))
                {
                    out.push((header, comment));
                }
            }
            Item::None => {}
        }
    }
}

/// Position of the first explicit header table strictly after `min_exclusive` (or any explicit
/// header table when `min_exclusive` is `None`).
fn min_table_position(table: &Table, min_exclusive: Option<isize>) -> Option<isize> {
    let mut best: Option<isize> = None;
    let mut consider = |candidate: Option<isize>| {
        if let Some(pos) = candidate
            && min_exclusive.is_none_or(|after| pos > after)
            && best.is_none_or(|current| pos < current)
        {
            best = Some(pos);
        }
    };
    for (_, item) in table.iter() {
        match item {
            Item::Table(sub) => {
                if !sub.is_implicit() && !sub.is_dotted() {
                    consider(sub.position());
                }
                consider(min_table_position(sub, min_exclusive));
            }
            Item::ArrayOfTables(array) => {
                for sub in array.iter() {
                    consider(sub.position());
                    consider(min_table_position(sub, min_exclusive));
                }
            }
            _ => {}
        }
    }
    best
}

/// Finds the explicit header table at document position `target`.
fn find_table_at_position_mut(table: &mut Table, target: isize) -> Option<&mut Table> {
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(sub) => {
                if !sub.is_implicit() && !sub.is_dotted() && sub.position() == Some(target) {
                    return Some(sub);
                }
                if let Some(found) = find_table_at_position_mut(sub, target) {
                    return Some(found);
                }
            }
            Item::ArrayOfTables(array) => {
                for sub in array.iter_mut() {
                    if sub.position() == Some(target) {
                        return Some(sub);
                    }
                    if let Some(found) = find_table_at_position_mut(sub, target) {
                        return Some(found);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns the first explicit header table strictly after `min_exclusive` (or the first header
/// table in the document when `min_exclusive` is `None`).
pub fn next_table_after(table: &mut Table, min_exclusive: Option<isize>) -> Option<&mut Table> {
    let pos = min_table_position(table, min_exclusive)?;
    find_table_at_position_mut(table, pos)
}

/// Splices `comment` onto the first explicit header table strictly after `after` (or the first
/// header table in the document when `after` is `None`), falling back to the document's trailing
/// decor with a blank line separating any existing EOF comment.
pub fn splice_comment_after(doc: &mut DocumentMut, after: Option<isize>, comment: &str) {
    if let Some(target) = next_table_after(doc.as_table_mut(), after) {
        prepend_decor_comment(target.decor_mut(), comment);
    } else {
        let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
        doc.set_trailing(join_comment_trailing(comment, &trailing));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_comments_handles_crlf_and_ignores_attached_comments() {
        assert_eq!(detached_comments("# attached\r\n"), None);
        assert_eq!(
            detached_comments("# heading\r\n\r\n# attached\r\n"),
            Some("# heading\r\n".to_owned())
        );
        assert_eq!(
            detached_comments("\n# section\n\n  "),
            Some("\n# section\n".to_owned())
        );
    }

    #[test]
    fn dotted_subtable_inherits_enclosing_header_position_and_stays_before_next_section() {
        let source = "\
version = 1

[settings]

# Gap notes

gaps.inner = 6

[shortcuts]
modifier = \"control\"
";
        let mut doc = source.parse::<DocumentMut>().unwrap();
        let settings = doc.get("settings").unwrap().as_table().unwrap();
        let mut kept = Vec::new();
        collect_detached_table_comments(settings, None, &mut kept);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].0.is_some(), "expected [settings] header position");
        assert!(kept[0].1.contains("# Gap notes"));

        let (pos, comment) = kept.pop().unwrap();
        doc.remove("settings");
        splice_comment_after(&mut doc, pos, &comment);
        let rendered = doc.to_string();
        let note_pos = rendered.find("# Gap notes").unwrap();
        let shortcuts_pos = rendered.find("[shortcuts]").unwrap();
        assert!(
            note_pos < shortcuts_pos,
            "detached comment must stay before [shortcuts], got:\n{rendered}"
        );
    }

    #[test]
    fn root_dotted_key_comment_splices_before_first_following_table() {
        let source = "\
version = 1

# Root gap note

settings.gaps.inner = 6

[shortcuts]
modifier = \"control\"
";
        let mut doc = source.parse::<DocumentMut>().unwrap();
        let settings = doc.get("settings").unwrap().as_table().unwrap();
        let mut kept = Vec::new();
        collect_detached_table_comments(settings, None, &mut kept);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, None);

        let (pos, comment) = kept.pop().unwrap();
        doc.remove("settings");
        splice_comment_after(&mut doc, pos, &comment);
        let rendered = doc.to_string();
        let note_pos = rendered.find("# Root gap note").unwrap();
        let shortcuts_pos = rendered.find("[shortcuts]").unwrap();
        assert!(
            note_pos < shortcuts_pos,
            "root dotted comment must stay before [shortcuts], got:\n{rendered}"
        );
    }

    #[test]
    fn splice_comment_after_preserves_blank_line_before_eof_comment() {
        let source = "\
version = 1

# Detached

[labs]
scratchpad = true
# Footer
";
        let mut doc = source.parse::<DocumentMut>().unwrap();
        let labs = doc.get("labs").unwrap().as_table().unwrap();
        let pos = labs.position();
        let comment = detached_prefix(labs.decor().prefix()).unwrap();
        doc.remove("labs");
        splice_comment_after(&mut doc, pos, &comment);
        let rendered = doc.to_string();
        assert!(
            rendered.contains("# Detached\n\n# Footer\n"),
            "expected blank line between detached comment and EOF comment, got:\n{rendered:?}"
        );
    }
}
