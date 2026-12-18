//! Counter-insensitive, segment-aware fuzzy window-title matching for recall.

use std::collections::BTreeSet;

/// Minimum fuzzy title similarity score (on a 0..=1000 scale) to match in Tier 3.
const FUZZY_MATCH_THRESHOLD: u32 = 500;
/// Minimum token Dice score (on a 0..=1000 scale) to match without a shared
/// leading or trailing project/site anchor segment. Strictly above `500` so
/// two-token titles sharing only one token (e.g. `anomalyco/a` vs `anomalyco/b`
/// or `Report (2024)` vs `Report (2023)`) do not pair unrelated windows.
const NON_ANCHOR_DICE_THRESHOLD: u32 = 550;

/// Generic single-word tokens that never justify a fuzzy title match on their own.
pub(super) const GENERIC_TOKENS: &[&str] = &[
    "blank",
    "default",
    "document",
    "draft",
    "file",
    "folder",
    "home",
    "new",
    "note",
    "notes",
    "page",
    "preferences",
    "settings",
    "start",
    "tab",
    "untitled",
    "welcome",
    "window",
];

pub(super) fn normalized_identity_title(raw: Option<&str>) -> Option<String> {
    let cleaned = strip_unread_counters(raw?);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Fuzzy similarity score between two raw titles on a 0..=1000 scale, or
/// `None` when below `FUZZY_MATCH_THRESHOLD`.
#[must_use]
pub fn fuzzy_title_score(left: &str, right: &str) -> Option<u32> {
    let left_segs = clean_title_segments(left)?;
    let right_segs = clean_title_segments(right)?;
    fuzzy_segments_score(&left_segs, &right_segs)
}

pub(super) fn clean_title_segments(raw: &str) -> Option<Vec<String>> {
    let cleaned = strip_unread_counters(raw);
    if cleaned.is_empty() {
        return None;
    }
    let segments = split_title_segments(&cleaned);
    (!segments.is_empty()).then_some(segments)
}

/// Lowercase `raw`, remove standalone parenthesized/bracketed unread counters
/// like `(3)`, `(12)`, `(99+)`, `[2]`, and collapse whitespace.
fn strip_unread_counters(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    let mut out = String::with_capacity(lower.len());
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '(' || ch == '[' {
            let close = if ch == '(' { ')' } else { ']' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner = &chars[i + 1..i + 1 + rel_end];
                if is_unread_counter(inner) {
                    out.push(' ');
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_unread_counter(inner: &[char]) -> bool {
    let trimmed: Vec<char> = inner
        .iter()
        .copied()
        .filter(|c| !c.is_whitespace())
        .collect();
    if trimmed.is_empty() {
        return false;
    }
    let digits = trimmed.strip_suffix(&['+']).unwrap_or(&trimmed);
    (1..=3).contains(&digits.len()) && digits.iter().all(char::is_ascii_digit)
}

fn split_title_segments(cleaned: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let is_sep = matches!(ch, '—' | '–' | '|' | '·')
            || (ch == '-'
                && i > 0
                && i + 1 < chars.len()
                && chars[i - 1].is_whitespace()
                && chars[i + 1].is_whitespace());
        if is_sep {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                segments.push(trimmed.to_owned());
            }
            current.clear();
        } else {
            current.push(ch);
        }
        i += 1;
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        segments.push(trimmed.to_owned());
    }
    segments
}

/// Strip a shared leading or trailing app-chrome segment (such as
/// `"google chrome"` or `"visual studio code"`) when at least 3 multi-segment
/// titles are present and every one of them shares that exact leading or
/// trailing segment. Single-segment titles (a utility window's bare
/// `"Quick Help"`) cannot carry the chrome, so they neither block the strip
/// nor are changed by it.
pub(super) fn strip_common_chrome_segments(
    cand_segs: &mut [Option<Vec<String>>],
    rem_segs: &mut [Option<Vec<String>>],
) {
    // The participants are fixed up front: once any of them is down to one
    // segment, stripping stops, exactly as when every title participates.
    let participants: Vec<bool> = cand_segs
        .iter()
        .chain(rem_segs.iter())
        .map(|segs| segs.as_ref().is_some_and(|segs| segs.len() >= 2))
        .collect();
    if participants.iter().filter(|&&is_in| is_in).count() < 3 {
        return;
    }
    loop {
        let multi = || {
            cand_segs
                .iter()
                .chain(rem_segs.iter())
                .zip(&participants)
                .filter_map(|(segs, &is_in)| is_in.then_some(segs.as_ref()).flatten())
        };
        if !multi().all(|segs| segs.len() >= 2) {
            break;
        }
        let common_tail = {
            let mut iter = multi();
            let first = iter.next().and_then(|s| s.last()).cloned();
            first.filter(|tail| iter.all(|segs| segs.last() == Some(tail)))
        };
        let common_head = {
            let mut iter = multi();
            let first = iter.next().and_then(|s| s.first()).cloned();
            first.filter(|head| iter.all(|segs| segs.first() == Some(head)))
        };
        let strip_tail = common_tail.is_some();
        if !strip_tail && common_head.is_none() {
            break;
        }
        for (segs, &is_in) in cand_segs
            .iter_mut()
            .chain(rem_segs.iter_mut())
            .zip(&participants)
        {
            let Some(segs) = segs.as_mut().filter(|_| is_in) else {
                continue;
            };
            if strip_tail {
                segs.pop();
            } else {
                segs.remove(0);
            }
        }
    }
}

pub(super) fn fuzzy_segments_score(left: &[String], right: &[String]) -> Option<u32> {
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let left_tokens = tokenize_segments(left);
    let right_tokens = tokenize_segments(right);
    if left_tokens.is_empty() || right_tokens.is_empty() {
        return None;
    }

    // Counter-stripped exact equality (e.g. "Inbox (4) - Gmail" vs "Inbox (3) - Gmail").
    if left == right {
        return has_non_generic_token(&left_tokens).then_some(1000);
    }

    let shared_tokens: Vec<&str> = left_tokens
        .intersection(&right_tokens)
        .map(String::as_str)
        .collect();
    if !shared_tokens
        .iter()
        .any(|token| is_non_generic_token(token))
    {
        return None;
    }

    let dice_millis =
        u32::try_from((2_000 * shared_tokens.len()) / (left_tokens.len() + right_tokens.len()))
            .unwrap_or(1000);

    let mut best = if dice_millis >= NON_ANCHOR_DICE_THRESHOLD {
        dice_millis
    } else {
        0
    };

    // Multi-segment titles sharing their leading or trailing project/site segment
    // (e.g. "spaceman — Cargo.toml" vs "spaceman — main.rs").
    if left.len() >= 2 && right.len() >= 2 {
        let matched_anchor = if left.first() == right.first() {
            left.first()
        } else if left.last() == right.last() {
            left.last()
        } else {
            None
        };
        if let Some(anchor) = matched_anchor {
            let anchor_tokens = tokenize_str(anchor);
            if has_non_generic_token(&anchor_tokens) {
                let anchor_score = (FUZZY_MATCH_THRESHOLD + dice_millis / 2).min(999);
                best = best.max(anchor_score);
            }
        }
    }

    (best >= FUZZY_MATCH_THRESHOLD).then_some(best)
}

fn tokenize_segments(segments: &[String]) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for segment in segments {
        tokens.extend(tokenize_str(segment));
    }
    tokens
}

fn tokenize_str(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| token.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

fn has_non_generic_token(tokens: &BTreeSet<String>) -> bool {
    tokens.iter().any(|token| is_non_generic_token(token))
}

fn is_non_generic_token(token: &str) -> bool {
    !is_generic_token(token) && !token.chars().all(|c| c.is_ascii_digit())
}

fn is_generic_token(token: &str) -> bool {
    GENERIC_TOKENS.binary_search(&token).is_ok()
}
