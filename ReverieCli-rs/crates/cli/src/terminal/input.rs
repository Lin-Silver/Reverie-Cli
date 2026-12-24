use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Default)]
pub struct Input {
    pub text: String,
    pub cursor: usize,
}

impl Input {
    pub fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
        if !text.is_empty() && self.cursor < self.text.len() {
            // Inserting a base or a joiner can attach the existing suffix to the new text.
            // Give the caret downstream affinity, using the complete buffer for context.
            let mut boundary = GraphemeCursor::new(self.cursor, self.text.len(), true);
            if matches!(boundary.is_boundary(&self.text, 0), Ok(false))
                && let Ok(Some(next)) = boundary.next_boundary(&self.text, 0)
            {
                self.cursor = next;
            }
        }
    }
    pub fn paste(&mut self, text: &str) {
        self.insert(&plain_text(&text.replace("\r\n", "\n").replace('\r', "\n")));
    }
    pub fn left(&mut self) {
        self.cursor = self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
    }
    pub fn right(&mut self) {
        if let Some(grapheme) = self.text[self.cursor..].graphemes(true).next() {
            self.cursor += grapheme.len();
        }
    }
    pub fn backspace(&mut self) {
        let end = self.cursor;
        self.left();
        self.erase_and_place_caret(self.cursor, end, EraseCaret::AfterJoined);
    }
    pub fn delete(&mut self) {
        let start = self.cursor;
        self.right();
        self.erase_and_place_caret(start, self.cursor, EraseCaret::BeforeJoined);
    }
    fn erase_and_place_caret(&mut self, start: usize, end: usize, caret: EraseCaret) {
        let ordinary_interior_gap = start < end
            && self.text[..start]
                .chars()
                .next_back()
                .is_some_and(|ch| !ch.is_control())
            && self.text[end..]
                .chars()
                .next()
                .is_some_and(|ch| !ch.is_control())
            // Stored newlines and tabs are editable text, not expanded display cells.
            && (!self.text[start..end].chars().any(char::is_control)
                || matches!(&self.text[start..end], "\n" | "\t"));
        self.text.replace_range(start..end, "");
        self.cursor = start;
        if !ordinary_interior_gap {
            return;
        }

        // Erasing a separator can turn its two neighbours into one character.
        // Keep that character in front of Delete and behind Backspace.
        let mut boundary = unicode_segmentation::GraphemeCursor::new(start, self.text.len(), true);
        if matches!(boundary.is_boundary(&self.text, 0), Ok(false)) {
            let edge = match caret {
                EraseCaret::BeforeJoined => boundary.prev_boundary(&self.text, 0),
                EraseCaret::AfterJoined => boundary.next_boundary(&self.text, 0),
            };
            if let Ok(Some(edge)) = edge {
                self.cursor = edge;
            }
        }
    }
    pub fn home(&mut self) {
        self.cursor = self.text[..self.cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
    }
    pub fn end(&mut self) {
        self.cursor += self.text[self.cursor..]
            .find('\n')
            .unwrap_or(self.text.len() - self.cursor);
    }
    pub fn vertical(&mut self, up: bool) {
        let line_start = self.text[..self.cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let column = self.text[line_start..self.cursor]
            .graphemes(true)
            .map(editor_width)
            .sum::<usize>();
        let target = if up {
            if line_start == 0 {
                return;
            }
            self.text[..line_start - 1]
                .rfind('\n')
                .map(|i| i + 1)
                .unwrap_or(0)
        } else {
            let Some(end) = self.text[self.cursor..].find('\n') else {
                return;
            };
            self.cursor + end + 1
        };
        let mut width = 0;
        self.cursor = target;
        for grapheme in self.text[target..]
            .split('\n')
            .next()
            .unwrap_or_default()
            .graphemes(true)
        {
            let size = editor_width(grapheme);
            if width + size > column {
                break;
            }
            width += size;
            self.cursor += grapheme.len();
        }
    }
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }
}

enum EraseCaret {
    BeforeJoined,
    AfterJoined,
}

// A tab is one editable grapheme; expand it only for display and visual columns.
const TAB: &str = "    ";

fn editor_width(grapheme: &str) -> usize {
    if grapheme == "\t" {
        TAB.len()
    } else {
        grapheme.width()
    }
}

fn plain_text(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .collect()
}

pub fn display_text(text: &str) -> String {
    plain_text(text).replace('\t', TAB)
}
pub fn wrapped(text: &str, width: u16) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut column = 0;
    for grapheme in text.graphemes(true) {
        if grapheme == "\n" {
            lines.push(std::mem::take(&mut line));
            column = 0;
        } else {
            let size = grapheme.width();
            if column > 0 && column + size > usize::from(width.max(1)) {
                lines.push(std::mem::take(&mut line));
                column = 0;
            }
            line.push_str(grapheme);
            column += size;
        }
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod erase_cluster_regressions {
    use super::Input;
    use unicode_segmentation::UnicodeSegmentation;

    fn boundary(s: &str, pos: usize) -> bool {
        pos == s.len() || s.grapheme_indices(true).any(|(at, _)| pos == at)
    }

    fn joined_case(keep_left: &str, left: &str, right: &str, keep_right: &str) {
        let original = [keep_left, left, "X", right, keep_right].concat();
        let start = keep_left.len() + left.len();
        assert!(boundary(&original, start) && boundary(&original, start + 1));
        let after = [keep_left, left, right, keep_right].concat();
        assert!(!boundary(&after, start));
        let remaining = [keep_left, keep_right].concat();

        let mut forward = Input {
            text: original.clone(),
            cursor: start,
        };
        forward.delete();
        assert_eq!(forward.text, after);
        assert_eq!(forward.cursor, keep_left.len());
        forward.delete();
        assert_eq!(forward.text, remaining);
        assert_eq!(forward.cursor, keep_left.len());

        let mut backward = Input {
            text: original,
            cursor: start + 1,
        };
        backward.backspace();
        assert_eq!(backward.text, after);
        assert_eq!(backward.cursor, keep_left.len() + left.len() + right.len());
        backward.backspace();
        assert_eq!(backward.text, remaining);
        assert_eq!(backward.cursor, keep_left.len());
    }

    #[test]
    fn repeated_erase_removes_the_joined_emoji_not_an_unrelated_neighbour() {
        joined_case("中", "👩\u{200d}", "💻", "文");
    }

    #[test]
    fn repeated_erase_of_flags_retains_context_and_regional_indicator_parity() {
        joined_case("中", "🇨", "🇳", "文");
        joined_case("中🇦🇧", "🇨", "🇩", "🇪🇫文");
    }

    #[test]
    fn ordinary_unchanged_boundaries_keep_their_exact_byte_position() {
        for (prefix, removed, suffix) in [
            ("甲", "字", "乙"),
            ("中e", "X\u{301}", "文"),
            ("中", "👩\u{200d}💻", "文"),
            ("", "甲", "乙"),
            ("甲", "乙", ""),
            ("", "甲", ""),
        ] {
            let original = [prefix, removed, suffix].concat();
            let expected = [prefix, suffix].concat();
            let mut forward = Input {
                text: original.clone(),
                cursor: prefix.len(),
            };
            let mut backward = Input {
                text: original,
                cursor: prefix.len() + removed.len(),
            };
            forward.delete();
            backward.backspace();
            assert_eq!((&forward.text, forward.cursor), (&expected, prefix.len()));
            assert_eq!((&backward.text, backward.cursor), (&expected, prefix.len()));
        }
    }

    #[test]
    fn erasing_at_the_outer_edge_keeps_text_and_caret_untouched() {
        let mut input = Input {
            text: "中".into(),
            cursor: 0,
        };
        input.backspace();
        assert_eq!(input.text, "中");
        assert_eq!(input.cursor, 0);
        input.cursor = input.text.len();
        input.delete();
        assert_eq!(input.text, "中");
        assert_eq!(input.cursor, input.text.len());
    }
}

#[cfg(test)]
mod text_separator_erase_regressions {
    use super::Input;

    fn check_both(
        left: &str,
        separator: &str,
        right: &str,
        expected_left: [&str; 2],
        repeated: Option<(&str, usize)>,
    ) {
        let old = [left, separator, right].concat();
        let after = [left, right].concat();
        for (backward, region) in [false, true].into_iter().zip(expected_left) {
            let mut input = Input {
                text: old.clone(),
                cursor: left.len() + if backward { separator.len() } else { 0 },
            };
            let erase = if backward {
                Input::backspace
            } else {
                Input::delete
            };
            erase(&mut input);
            assert_eq!(input.text, after);
            assert_eq!(&input.text[..input.cursor], region);
            if let Some((remaining, pos)) = repeated {
                erase(&mut input);
                assert_eq!(input.text, remaining);
                assert_eq!(input.cursor, pos);
            }
        }
    }

    #[test]
    fn deleting_one_stored_line_break_or_tab_can_join_a_base_and_combining_mark() {
        for separator in ["\n", "\t"] {
            check_both("e", separator, "\u{301}x", ["", "e\u{301}"], Some(("x", 0)));
        }
    }

    #[test]
    fn deleting_one_stored_separator_respects_joiners_and_preceding_flag_pairs() {
        for separator in ["\n", "\t"] {
            check_both(
                "中👩\u{200d}",
                separator,
                "💻文",
                ["中", "中👩\u{200d}💻"],
                Some(("中文", "中".len())),
            );
            check_both(
                "中🇦🇧🇨",
                separator,
                "🇩🇪🇫文",
                ["中🇦🇧", "中🇦🇧🇨🇩"],
                Some(("中🇦🇧🇪🇫文", "中🇦🇧".len())),
            );
        }
    }

    #[test]
    fn stored_separator_without_a_new_join_preserves_the_exact_position() {
        for separator in ["\n", "\t"] {
            for (left, right) in [
                ("甲", "乙"),
                ("", "文"),
                ("文", ""),
                ("文\t", "乙"),
                ("甲", "\n乙"),
            ] {
                check_both(left, separator, right, [left, left], None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_preserves_tabs_but_normalizes_line_endings_and_filters_controls() {
        let mut input = Input::default();
        input.insert("target:\n!");
        input.left();
        input.paste("\t@echo \u{6d4b}\u{8bd5}\u{1f9ea}\r\n\t\r\x03\x1b");
        assert_eq!(&input.text[input.cursor..], "!");
        assert_eq!(
            input.text,
            "target:\n\t@echo \u{6d4b}\u{8bd5}\u{1f9ea}\n\t\n!"
        );
        assert_eq!(display_text("\tX"), "    X");
        assert_eq!(
            input.take(),
            "target:\n\t@echo \u{6d4b}\u{8bd5}\u{1f9ea}\n\t\n!"
        );
    }

    #[test]
    fn vertical_navigation_uses_rendered_tab_columns_without_splitting_tabs() {
        let mut input = Input::default();
        input.insert("01234567\n\tX");
        input.vertical(true);
        assert_eq!(input.cursor, 5);
        input.vertical(false);
        assert_eq!(input.cursor, input.text.len());
        input.vertical(true);
        input.left();
        input.left();
        input.vertical(false);
        assert_eq!(&input.text[input.cursor..], "\tX");
        input.delete();
        assert_eq!(input.text, "01234567\nX");
    }

    #[test]
    fn editing_and_wrapping_keep_cjk_combining_and_emoji_graphemes_intact() {
        let mut input = Input::default();
        input.insert("中文e\u{301}👩‍💻\n第二行");
        input.home();
        input.left();
        input.backspace();
        assert_eq!(input.text, "中文e\u{301}\n第二行");
        input.backspace();
        assert_eq!(input.text, "中文\n第二行");
        input.home();
        input.right();
        input.vertical(false);
        assert_eq!(&input.text[..input.cursor], "中文\n第");
        input.delete();
        assert_eq!(input.text, "中文\n第行");
        assert_eq!(wrapped("中👩‍💻文", 4), ["中👩‍💻", "文"]);
        assert_eq!(wrapped("a\n\nlast", 80), ["a", "", "last"]);
        assert_eq!(display_text("a\u{1b}[31mb\t\nc"), "a[31mb    \nc");
    }
}

#[cfg(test)]
mod mid_insert_cluster_regressions {
    use super::Input;
    use unicode_segmentation::UnicodeSegmentation;

    fn is_boundary(input: &Input) -> bool {
        input.cursor == input.text.len()
            || input
                .text
                .grapheme_indices(true)
                .any(|(i, _)| i == input.cursor)
    }

    fn ordinary_insert(prefix: &str, added: &str, suffix: &str, expected_left: &str) -> Input {
        let mut input = Input {
            text: [prefix, suffix].concat(),
            cursor: prefix.len(),
        };
        assert!(is_boundary(&input));
        input.insert(added);
        assert_eq!(input.text, [prefix, added, suffix].concat());
        assert!(is_boundary(&input));
        assert_eq!(&input.text[..input.cursor], expected_left);
        input
    }

    #[test]
    fn ordinary_insert_keeps_valid_boundaries_and_noop_position() {
        ordinary_insert("中", "字", "文", "中字");
        ordinary_insert("文", "e\u{301}", "", "文e\u{301}");
        ordinary_insert("e", "\u{301}", "文", "e\u{301}");
        ordinary_insert("中", "👩\u{200d}💻", "", "中👩\u{200d}💻");
        ordinary_insert("中", "", "文", "中");
        ordinary_insert("", "", "", "");
    }

    #[test]
    fn base_before_existing_accent_leaves_caret_after_the_whole_cluster() {
        let mut input = ordinary_insert("", "e", "\u{301}文", "e\u{301}");
        let mut typing = input.clone();
        typing.insert("甲");
        assert_eq!(typing.text, "e\u{301}甲文");
        input.left();
        assert_eq!(input.cursor, 0);
        input.right();
        assert_eq!(&input.text[..input.cursor], "e\u{301}");
        input.backspace();
        assert_eq!(input.text, "文");
        assert_eq!(input.cursor, 0);
    }

    #[test]
    fn joining_existing_emoji_preserves_ordinary_typing_and_erases_one_cluster() {
        let mut input = ordinary_insert("中👩", "\u{200d}", "💻文", "中👩\u{200d}💻");
        let mut typing = input.clone();
        typing.insert("甲");
        assert_eq!(typing.text, "中👩\u{200d}💻甲文");
        input.left();
        assert_eq!(&input.text[..input.cursor], "中");
        input.right();
        assert_eq!(&input.text[..input.cursor], "中👩\u{200d}💻");
        input.backspace();
        assert_eq!(input.text, "中文");
        assert_eq!(&input.text[..input.cursor], "中");
    }
}
