//! Display helpers for text the interface did not write itself.

use std::path::{MAIN_SEPARATOR, Path};
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

const CUT_MARK: &str = "...";

/// Make outside text safe for one screen row. Session titles and paths come
/// from other programs: a control character could move the cursor or recolor
/// the screen, and a line break would split the row.
pub(super) fn one_line(value: &str) -> String {
    value
        .chars()
        .filter_map(|ch| match ch {
            '\t' | '\n' | '\r' => Some(' '),
            ch if ch.is_control() || is_bidi_control(ch) => None,
            ch => Some(ch),
        })
        .collect()
}

// Explicit direction overrides can make a row read in a different order than
// it is stored, which matters when the row is a path.
fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Columns the text occupies on a terminal.
pub(super) fn width(value: &str) -> usize {
    value.width()
}

/// Shorten to at most `max` columns, marking a cut with "...".
pub(super) fn fit(value: &str, max: usize) -> String {
    if value.width() <= max {
        return value.to_owned();
    }
    if max <= CUT_MARK.len() {
        return prefix_within(value, max).to_owned();
    }
    format!("{}{CUT_MARK}", prefix_within(value, max - CUT_MARK.len()))
}

/// Break text at spaces into lines of at most `max` columns, so a caller can
/// indent every line; a word longer than a line is cut.
pub(super) fn wrap(value: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if max == 0 {
        return lines;
    }
    let mut line = String::new();
    for word in value.split_whitespace() {
        let word = fit(word, max);
        if !line.is_empty() && line.width() + 1 + word.width() > max {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Wrap exact values (IDs and paths) without dropping characters in long
/// words. Callers sanitize once at the rendering boundary.
pub(super) fn wrap_exact(mut value: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if max == 0 {
        return lines;
    }
    while !value.is_empty() {
        let part = prefix_within(value, max);
        if part.is_empty() {
            break;
        }
        lines.push(part.to_owned());
        value = &value[part.len()..];
    }
    lines
}

/// Wrap prose at spaces like `wrap`, but split a word longer than a line
/// instead of cutting it, so nothing is lost except the space at a break.
pub(super) fn wrap_words(mut value: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if max == 0 {
        return lines;
    }
    while !value.is_empty() {
        let part = prefix_within(value, max);
        if part.is_empty() {
            break;
        }
        if part.len() == value.len() {
            lines.push(part.to_owned());
            break;
        }
        let rest = &value[part.len()..];
        let (line, next) = if let Some(after) = rest.strip_prefix(' ') {
            (part, after)
        } else if let Some(space) = part
            .rfind(' ')
            .filter(|&space| !part[..space].trim().is_empty())
        {
            (&part[..space], &value[space + 1..])
        } else {
            (part, rest)
        };
        lines.push(line.to_owned());
        // Trailing spaces after a break, such as a Markdown line break, add no line.
        if next.bytes().all(|byte| byte == b' ') {
            break;
        }
        value = next;
    }
    lines
}

/// Keep the end of the text, for input that grows at the end.
pub(super) fn tail_within(value: &str, max: usize) -> &str {
    let mut start = value.len();
    for (index, _) in value.char_indices().rev() {
        if value[index..].width() > max {
            break;
        }
        start = index;
    }
    &value[start..]
}

// Widths are measured on whole prefixes rather than summed per character, so
// sequences that unicode-width treats as one glyph (emoji with a variation
// selector, for example) are measured the way the renderer measures them. A
// zero-width mark stays with the character before it.
pub(super) fn prefix_within(value: &str, max: usize) -> &str {
    let mut end = 0;
    for (index, ch) in value.char_indices() {
        let next = index + ch.len_utf8();
        if value[..next].width() > max {
            break;
        }
        end = next;
    }
    &value[..end]
}

/// Show a path below the user's home directory from `~`.
pub(super) fn home_relative(path: &str, user_home: Option<&Path>) -> String {
    let Some(user_home) = user_home else {
        return path.to_owned();
    };
    match Path::new(path).strip_prefix(user_home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        Err(_) => path.to_owned(),
    }
}

/// A short age such as "12s ago".
pub(super) fn ago(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match seconds {
        0..60 => format!("{seconds}s ago"),
        60..3600 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::{fit, width, wrap_words};

    #[test]
    fn fit_keeps_display_cells_within_the_requested_budget() {
        for (text, columns, expected, cells) in [
            ("~/dev/app", 9, "~/dev/app", 9),
            ("", 0, "", 0),
            ("~/dev/a-long-project-name", 12, "~/dev/a-l...", 12),
            ("abcdef", 3, "abc", 3),
            ("abcdef", 0, "", 0),
            ("日本語のプロジェクト", 9, "日本語...", 9),
            ("日本語のプロジェクト", 10, "日本語...", 9),
            ("cafe\u{301} au lait", 7, "cafe\u{301}...", 7),
        ] {
            let cut = fit(text, columns);
            assert_eq!(cut, expected, "{text:?} in {columns} cells");
            assert_eq!(width(&cut), cells, "{text:?} in {columns} cells");
            assert!(cells <= columns);
        }
        for text in [
            "ok \u{2764}\u{fe0f} done",
            "fix \u{1f41b} bug",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} team",
        ] {
            for columns in 0..=width(text) {
                assert!(
                    width(&fit(text, columns)) <= columns,
                    "{text:?} cut to {columns}"
                );
            }
        }
    }

    #[test]
    fn prose_wraps_between_words_and_keeps_long_words_whole() {
        assert_eq!(
            wrap_words("Before I change the release script I need your call", 20),
            ["Before I change the", "release script I", "need your call"]
        );
        assert_eq!(
            wrap_words("see /srv/very/long/path/name now", 10),
            ["see", "/srv/very/", "long/path/", "name now"]
        );
        assert_eq!(wrap_words("日本語のパス", 4), ["日本", "語の", "パス"]);
        assert_eq!(
            wrap_words(&format!("See {}  ", "x".repeat(58)), 58),
            ["See".to_owned(), "x".repeat(58)]
        );
        assert!(wrap_words("anything", 0).is_empty());
        assert!(wrap_words("", 10).is_empty());
        for value in [
            "First, the script currently pushes tags as part of the build.",
            "claude:boot:1114701:30037069 and /srv/日本語のパス with spaces",
            "  indented line with  two spaces",
            "A Markdown line that ends in two spaces  ",
        ] {
            for columns in [6, 14, 30] {
                let parts = wrap_words(value, columns);
                assert!(parts.iter().all(|part| width(part) <= columns));
                assert!(parts.iter().all(|part| !part.trim().is_empty()));
                let kept: String = parts.concat().chars().filter(|c| *c != ' ').collect();
                let original: String = value.chars().filter(|c| *c != ' ').collect();
                assert_eq!(kept, original, "{value:?} at {columns}");
            }
        }
    }
}
