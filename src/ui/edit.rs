//! Line edits on plain strings. Positions are byte offsets, `a..b` is the
//! selection. Each returns the new text and selection, or None for no change.

use cherrust::core::lists::{self, Enter};

pub type Edited = Option<(String, usize, usize)>;

/// Start of the first and end of the last selected line. A selection that
/// ends at a line start does not include that line.
fn lines(text: &str, a: usize, b: usize) -> (usize, usize) {
    let last = if b > a && text[..b].ends_with('\n') {
        b - 1
    } else {
        b
    };
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let end = text[last..].find('\n').map_or(text.len(), |i| last + i);
    (start, end)
}

fn splice(text: &str, from: usize, to: usize, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..from]);
    out.push_str(with);
    out.push_str(&text[to..]);
    out
}

pub fn delete_line(text: &str, a: usize, b: usize) -> Edited {
    if text.is_empty() {
        return None;
    }
    let (mut start, mut end) = lines(text, a, b);
    // Take the newline after the block, or the one before the last line.
    if end < text.len() {
        end += 1;
    } else {
        start = start.saturating_sub(1);
    }
    Some((splice(text, start, end, ""), start, start))
}

pub fn duplicate_line(text: &str, a: usize, b: usize) -> Edited {
    let (start, end) = lines(text, a, b);
    let copy = format!("\n{}", &text[start..end]);
    Some((splice(text, end, end, &copy), a, b))
}

pub fn move_line(text: &str, a: usize, b: usize, down: bool) -> Edited {
    let (start, end) = lines(text, a, b);
    let block = &text[start..end];
    if down {
        if end == text.len() {
            return None;
        }
        let next = end + 1;
        let stop = text[next..].find('\n').map_or(text.len(), |i| next + i);
        let swapped = format!("{}\n{block}", &text[next..stop]);
        let by = stop - next + 1;
        let out = splice(text, start, stop, &swapped);
        let limit = out.len();
        Some((out, (a + by).min(limit), (b + by).min(limit)))
    } else {
        let above = start.checked_sub(1)?;
        let from = text[..above].rfind('\n').map_or(0, |i| i + 1);
        let swapped = format!("{block}\n{}", &text[from..above]);
        let by = start - from;
        Some((splice(text, from, end, &swapped), a - by, b - by))
    }
}

/// Enter: continues or ends a list, or keeps the indentation.
pub fn enter(text: &str, a: usize, b: usize, in_lists: bool, indent: bool) -> Edited {
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[start..a];
    let mut insert = String::from("\n");
    let mut done = false;
    if in_lists && a == b {
        let end = text[a..].find('\n').map_or(text.len(), |i| a + i);
        match lists::on_enter(before, &text[a..end]) {
            Some(Enter::Continue(marker)) => {
                insert.push_str(&marker);
                done = true;
            }
            Some(Enter::End(_)) => return Some((splice(text, start, a, ""), start, start)),
            None => {}
        }
    }
    if indent && !done {
        let rest = before.trim_start_matches([' ', '\t']);
        insert.push_str(&before[..before.len() - rest.len()]);
    }
    let at = a + insert.len();
    Some((splice(text, a, b, &insert), at, at))
}

/// Applies `change` to each selected line. It returns how many bytes to drop
/// from the line start, and what to put there.
fn each_line(text: &str, a: usize, b: usize, change: impl Fn(&str) -> (usize, String)) -> Edited {
    let (start, end) = lines(text, a, b);
    let mut block = String::new();
    let (mut na, mut nb) = (a, b);
    let mut at = start;
    for (i, line) in text[start..end].split('\n').enumerate() {
        if i > 0 {
            block.push('\n');
        }
        let (drop, put) = change(line);
        block.push_str(&put);
        block.push_str(&line[drop..]);
        for (old, new) in [(a, &mut na), (b, &mut nb)] {
            if old >= at {
                *new = *new + put.len() - drop.min(old - at);
            }
        }
        at += line.len() + 1;
    }
    let out = splice(text, start, end, &block);
    (out != text).then_some((out, na, nb))
}

pub fn tab(text: &str, a: usize, b: usize, width: usize, spaces: bool) -> Edited {
    if text[a..b].contains('\n') {
        let unit = if spaces {
            " ".repeat(width)
        } else {
            "\t".into()
        };
        return each_line(text, a, b, |line| {
            (
                0,
                if line.is_empty() {
                    String::new()
                } else {
                    unit.clone()
                },
            )
        });
    }
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let column = text[start..a].chars().count();
    let insert = if spaces {
        " ".repeat(width - column % width)
    } else {
        "\t".into()
    };
    let at = a + insert.len();
    Some((splice(text, a, b, &insert), at, at))
}

pub fn untab(text: &str, a: usize, b: usize, width: usize) -> Edited {
    each_line(text, a, b, |line| {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let drop = if line.starts_with('\t') {
            1
        } else {
            spaces.min(width)
        };
        (drop, String::new())
    })
}

pub fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

pub fn char_of(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(e: Edited, text: &str, a: usize, b: usize) {
        assert_eq!(e, Some((text.into(), a, b)));
    }

    #[test]
    fn lines_are_deleted_and_duplicated() {
        is(delete_line("a\nb\nc", 2, 2), "a\nc", 2, 2);
        is(delete_line("a\nb", 2, 3), "a", 1, 1);
        is(delete_line("a\nb\nc", 0, 2), "b\nc", 0, 0);
        assert_eq!(delete_line("", 0, 0), None);
        is(duplicate_line("ab\nc", 1, 1), "ab\nab\nc", 1, 1);
    }

    #[test]
    fn lines_move() {
        is(move_line("a\nbb\nc", 3, 3, false), "bb\na\nc", 1, 1);
        is(move_line("a\nbb\nc", 0, 1, true), "bb\na\nc", 3, 4);
        is(move_line("a\nb", 0, 2, true), "b\na", 2, 3);
        assert_eq!(move_line("a\nb", 0, 0, false), None);
        assert_eq!(move_line("a\nb", 3, 3, true), None);
    }

    #[test]
    fn enter_continues() {
        is(enter("- a", 3, 3, true, true), "- a\n- ", 6, 6);
        is(enter("x\n- ", 4, 4, true, true), "x\n", 2, 2);
        is(enter("  a", 3, 3, true, true), "  a\n  ", 6, 6);
        is(enter("- a", 3, 3, false, true), "- a\n", 4, 4);
        is(enter("abc", 1, 2, true, true), "a\nc", 2, 2);
    }

    #[test]
    fn tabs_indent() {
        is(tab("ab", 2, 2, 4, true), "ab  ", 4, 4);
        is(tab("a\nb", 0, 3, 2, true), "  a\n  b", 2, 7);
        is(untab("  a\n\tb", 0, 6, 4), "a\nb", 0, 3);
        is(untab("  ab", 1, 1, 4), "ab", 0, 0);
        assert_eq!(untab("ab", 1, 1, 4), None);
    }

    #[test]
    fn offsets_convert() {
        assert_eq!(byte_of("żab", 1), 2);
        assert_eq!(char_of("żab", 3), 2);
        assert_eq!(byte_of("ż", 9), 2);
    }
}
