//! Continuing lists when Enter is pressed.

#[derive(Debug, PartialEq)]
pub enum Enter {
    /// Start the next line with this marker.
    Continue(String),
    /// The item is empty: remove its marker (this many characters from the
    /// line start) and end the list.
    End(usize),
}

/// `before` is the current line up to the cursor, `after` the rest of it.
/// Returns None for an ordinary newline.
pub fn on_enter(before: &str, after: &str) -> Option<Enter> {
    let indent_len = before.len() - before.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = before.split_at(indent_len);
    let (marker_len, next) = marker(rest)?;
    if rest[marker_len..].trim().is_empty() && after.trim().is_empty() {
        return Some(Enter::End(before.chars().count()));
    }
    Some(Enter::Continue(format!("{indent}{next}")))
}

/// Length of the marker starting `s`, and the marker for the following item.
fn marker(s: &str) -> Option<(usize, String)> {
    if let Some(bullet) = s.chars().next().filter(|c| "-*+".contains(*c)) {
        let tail = s[1..].strip_prefix(' ')?;
        for done in ["[ ]", "[x]", "[X]"] {
            if let Some(t) = tail.strip_prefix(done)
                && (t.is_empty() || t.starts_with(' '))
            {
                let len = 5 + usize::from(!t.is_empty());
                return Some((len, format!("{bullet} [ ] ")));
            }
        }
        return Some((2, format!("{bullet} ")));
    }
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 9 {
        return None;
    }
    let delimiter = s[digits..].chars().next().filter(|c| ".)".contains(*c))?;
    s[digits + 1..].strip_prefix(' ')?;
    let number: u64 = s[..digits].parse().ok()?;
    Some((digits + 2, format!("{}{delimiter} ", number + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cont(s: &str) -> Option<Enter> {
        Some(Enter::Continue(s.into()))
    }

    #[test]
    fn markers_continue() {
        assert_eq!(on_enter("- milk", ""), cont("- "));
        assert_eq!(on_enter("  * a", ""), cont("  * "));
        assert_eq!(on_enter("9. nine", ""), cont("10. "));
        assert_eq!(on_enter("1) one", ""), cont("2) "));
        assert_eq!(on_enter("- [x] done", ""), cont("- [ ] "));
        assert_eq!(on_enter("- ", "split"), cont("- "));
    }

    #[test]
    fn empty_items_end_the_list() {
        assert_eq!(on_enter("- ", ""), Some(Enter::End(2)));
        assert_eq!(on_enter("  - [ ] ", ""), Some(Enter::End(8)));
        assert_eq!(on_enter("3. ", ""), Some(Enter::End(3)));
    }

    #[test]
    fn other_lines_are_left_alone() {
        for line in [
            "",
            "text",
            "-5 degrees",
            "**bold**",
            "1.5 litres",
            "---",
            "-",
        ] {
            assert_eq!(on_enter(line, ""), None, "{line}");
        }
    }
}
