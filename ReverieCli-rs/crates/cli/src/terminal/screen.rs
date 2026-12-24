use super::{
    Panel,
    connectors::{masked_input, private_command},
    cursor_backend::CursorBackend,
    input::{Input, display_text, wrapped},
};
use crossterm::{
    event::{
        DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute, terminal,
};
use ratatui::{
    Terminal, TerminalOptions, Viewport,
    backend::CrosstermBackend,
    layout::{Constraint, Layout},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};
use std::io::{self, Stdout};
use unicode_width::UnicodeWidthStr;

struct Mode {
    enhanced: bool,
}
impl Drop for Mode {
    fn drop(&mut self) {
        if self.enhanced {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        let _ = terminal::disable_raw_mode();
    }
}

pub struct Screen {
    terminal: Terminal<CursorBackend<CrosstermBackend<Stdout>>>,
    _mode: Mode,
}
impl Screen {
    pub fn new() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut mode = Mode { enhanced: false };
        execute!(io::stdout(), EnableBracketedPaste)?;
        if terminal::supports_keyboard_enhancement().unwrap_or(false) {
            execute!(
                io::stdout(),
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                )
            )?;
            mode.enhanced = true;
        }
        let rows = terminal::size()?.1;
        let terminal = Terminal::with_options(
            CursorBackend::new(CrosstermBackend::new(io::stdout())),
            TerminalOptions {
                viewport: Viewport::Inline(rows.saturating_sub(1).clamp(3, 12)),
            },
        )?;
        Ok(Self {
            terminal,
            _mode: mode,
        })
    }
    pub fn width(&self) -> u16 {
        terminal::size().map(|size| size.0).unwrap_or(80).max(1)
    }
    pub fn lines(&mut self, lines: &[String]) -> io::Result<()> {
        for chunk in lines.chunks(64) {
            let text = chunk.iter().cloned().map(Line::from).collect::<Vec<_>>();
            self.terminal.insert_before(chunk.len() as u16, |buffer| {
                Paragraph::new(text).render(buffer.area, buffer);
            })?;
        }
        Ok(())
    }
    pub fn print(&mut self, text: &str) -> io::Result<()> {
        self.lines(&wrapped(&display_text(text), self.width()))
    }
    pub fn feed(&mut self, pending: &mut String, text: &str) -> io::Result<()> {
        pending.push_str(text);
        let lines = wrapped(&display_text(pending), self.width());
        if lines.len() > 1 {
            self.lines(&lines[..lines.len() - 1])?;
        }
        *pending = lines.last().cloned().unwrap_or_default();
        Ok(())
    }
    pub fn flush(&mut self, pending: &mut String) -> io::Result<()> {
        if !pending.is_empty() {
            self.print(pending)?;
            pending.clear();
        }
        Ok(())
    }
    pub fn draw(
        &mut self,
        input: &Input,
        status: &str,
        live: &str,
        panel: Option<&Panel>,
    ) -> io::Result<()> {
        self.terminal
            .draw(|frame| render(frame, input, status, live, panel))?;
        Ok(())
    }
}
fn render(
    frame: &mut ratatui::Frame,
    input: &Input,
    status: &str,
    live: &str,
    panel: Option<&Panel>,
) {
    let hidden = panel.is_some_and(|panel| panel.kind.is_secret())
        || panel.is_none()
            && (private_command(&input.text)
                || super::models::private_headers_command(&input.text)
                || super::media::private_command(&input.text));
    let masked = hidden.then(|| masked_input(input));
    let input = masked.as_ref().unwrap_or(input);
    let area = frame.area();
    let input_width = area.width.max(1);
    let lines = editor_lines(&input.text, input_width);
    let ordinary_picker = panel.is_some_and(|p| {
        !p.options.is_empty()
            && matches!(
                p.kind,
                super::PanelKind::Models | super::PanelKind::Sessions
            )
    });
    let [header_rows, body_rows, input_rows, help_rows] = screen_rows(
        area.height,
        lines.len(),
        panel.is_some(),
        ordinary_picker,
        !live.trim().is_empty(),
    );
    let [header, body, editor, help] = Layout::vertical([
        Constraint::Length(header_rows),
        Constraint::Min(body_rows),
        Constraint::Length(input_rows),
        Constraint::Length(help_rows),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(status).style(Style::default().fg(Color::LightMagenta)),
        header,
    );
    if let Some(panel) = panel {
        let title_rows = panel_title_rows(ordinary_picker, body.height);
        let visible = body.height.saturating_sub(title_rows) as usize;
        let start = panel.selected.saturating_sub(visible.saturating_sub(1));
        let mut lines = Vec::new();
        if title_rows != 0 {
            lines.push(Line::styled(
                display_text(&panel.title),
                Style::default().fg(Color::LightCyan),
            ));
        }
        for (index, label) in panel.options.iter().enumerate().skip(start).take(visible) {
            let checked = if panel.multiple {
                if panel.checked.contains(&index) {
                    "[x] "
                } else {
                    "[ ] "
                }
            } else {
                ""
            };
            lines.push(Line::from(vec![
                Span::styled(
                    if panel.selected == index {
                        "› "
                    } else {
                        "  "
                    },
                    Style::default().fg(Color::LightMagenta),
                ),
                Span::raw(numbered_panel_label(index + 1, checked, label)),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), body);
    } else {
        frame.render_widget(
            Paragraph::new(display_text(live)).wrap(Wrap { trim: false }),
            body,
        );
    }
    let block = if editor.height >= 3 {
        Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
            .title(if panel.is_some() { " Reply " } else { " You " })
    } else {
        Block::default()
    };
    let inner = block.inner(editor);
    frame.render_widget(block, editor);
    let prefix = editor_lines(&input.text[..input.cursor], input_width);
    let cursor_row = prefix.len().saturating_sub(1);
    let scroll = cursor_row.saturating_sub(inner.height.saturating_sub(1) as usize);
    frame.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(scroll)
                .map(Line::from)
                .collect::<Vec<_>>(),
        ),
        inner,
    );
    let column = prefix
        .last()
        .map(|line| line.width())
        .unwrap_or(0)
        .min(inner.width.saturating_sub(1) as usize);
    if inner.width > 0 && inner.height > 0 {
        frame.set_cursor_position((
            inner.x + column as u16,
            inner.y + (cursor_row - scroll) as u16,
        ));
    }
    frame.render_widget(
        Paragraph::new(footer_hint(hidden, panel.is_some(), ordinary_picker))
            .style(Style::default().fg(Color::DarkGray)),
        help,
    );
}

fn footer_hint(hidden: bool, has_panel: bool, ordinary_picker: bool) -> &'static str {
    if hidden {
        "Input masked · Enter submit · Esc/Ctrl+C cancel"
    } else if ordinary_picker {
        "Enter pick  Esc cancel  ↑↓ move"
    } else if has_panel {
        "↑↓ select · Space multi-select · Enter submit · Esc cancel"
    } else {
        "Enter send · Shift+Enter/Ctrl+J newline · Ctrl+C stop · /help"
    }
}

fn screen_rows(
    height: u16,
    editor_lines: usize,
    has_panel: bool,
    ordinary_picker: bool,
    has_live_text: bool,
) -> [u16; 4] {
    // Two to five total rows cannot fit the normal chrome and a readable
    // option. A plain catalog keeps one input row; the selected option takes
    // precedence over the header, footer, and (only at two rows) list title.
    if ordinary_picker && (2..=5).contains(&height) {
        return [
            u16::from(height >= 4),
            1 + u16::from(height >= 3),
            1,
            u16::from(height >= 5),
        ];
    }
    // One visible line of live output and one editable line fit alongside
    // the status at this height. Don't reserve an empty body while idle.
    if height == 3 && !has_panel && has_live_text {
        return [1, 1, 1, 0];
    }
    let header_rows = u16::from(height >= 3);
    let help_rows = u16::from(height >= 4);
    let body_rows = if has_panel && height >= 6 {
        2
    } else {
        u16::from(height >= 4)
    };
    let input_rows = (editor_lines.clamp(1, 3) as u16 + 2).min(
        height
            .saturating_sub(header_rows + help_rows + body_rows)
            .max(1),
    );
    [header_rows, body_rows, input_rows, help_rows]
}

fn panel_title_rows(ordinary_picker: bool, body_rows: u16) -> u16 {
    u16::from(!ordinary_picker || body_rows != 1)
}

// Keep the display index distinct from labels that themselves start
// with digits. A one-column separator also preserves room in narrow lists.
fn numbered_panel_label(number: usize, checked: &str, label: &str) -> String {
    format!("{number} {checked}{}", display_text(label))
}

fn editor_lines(text: &str, width: u16) -> Vec<String> {
    let mut lines = wrapped(&display_text(text), width);
    if lines
        .last()
        .is_some_and(|line| line.width() >= usize::from(width))
    {
        lines.push(String::new());
    }
    lines
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.terminal.clear();
        let _ = self.terminal.show_cursor();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::PanelKind;
    use ratatui::backend::{Backend, TestBackend};
    use std::collections::HashSet;

    fn draw(width: u16, height: u16, text: &str, panel: Option<&Panel>) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let input = Input {
            text: text.into(),
            cursor: text.len(),
        };
        terminal
            .draw(|frame| render(frame, &input, "Ready", "", panel))
            .unwrap();
        terminal
    }

    fn rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                line
            })
            .collect()
    }

    #[test]
    fn three_row_inline_area_renders_live_output_and_a_visible_editor_caret() {
        let text = "draft before\nfinal draft";
        let input = Input {
            text: text.into(),
            cursor: text.len(),
        };
        for (live, first_content_row) in [("Partial reply", "Partial reply"), (" ", "draft before")]
        {
            let mut terminal = Terminal::new(TestBackend::new(32, 3)).unwrap();
            terminal
                .draw(|frame| render(frame, &input, "Ready", live, None))
                .unwrap();
            let output = rows(&terminal);
            assert!(output[0].starts_with("Ready"));
            assert!(output[1].starts_with(first_content_row));
            assert!(output[2].starts_with("final draft"));
            let cursor = terminal.backend_mut().get_cursor_position().unwrap();
            assert_eq!((cursor.x, cursor.y), (11, 2));
        }
    }

    #[test]
    fn narrow_single_choice_catalog_footer_shows_enter_and_escape() {
        for kind in [PanelKind::Models, PanelKind::Sessions] {
            let panel = Panel {
                title: "Choose".into(),
                options: vec!["first".into(), "second".into()],
                selected: 0,
                multiple: false,
                checked: HashSet::new(),
                kind,
                source: serde_json::Value::Null,
                draft: Input::default(),
            };
            let output = rows(&draw(22, 8, "", Some(&panel)));
            assert_eq!(output.last().unwrap().trim_end(), "Enter pick  Esc cancel");
        }
    }

    #[test]
    fn editor_cursor_uses_the_actual_inner_width_for_ascii_and_cjk() {
        for text in ["abcdefghijk", "中文abcdefg"] {
            let mut terminal = draw(12, 12, text, None);
            let row = rows(&terminal)
                .iter()
                .position(|row| row.starts_with(text))
                .unwrap();
            let cursor = terminal.backend_mut().get_cursor_position().unwrap();
            assert_eq!((cursor.x, cursor.y), (11, row as u16), "{text}");
        }
    }

    #[test]
    fn editor_and_cursor_use_the_same_wrapping_with_spaces_and_newlines() {
        let mut terminal = draw(12, 12, "123456789 abcd", None);
        let cursor = terminal.backend_mut().get_cursor_position().unwrap();
        assert!(rows(&terminal)[cursor.y as usize].starts_with("cd"));
        assert_eq!(cursor.x, 2);
        let mut terminal = draw(12, 12, "first\n第二行", None);
        let cursor = terminal.backend_mut().get_cursor_position().unwrap();
        assert!(rows(&terminal)[cursor.y as usize].starts_with("第二行"));
        assert_eq!(cursor.x, 6);
    }

    #[test]
    fn a_full_input_row_leaves_a_visible_caret_on_the_next_line() {
        let mut terminal = draw(12, 8, "abcdefghijkl", None);
        let cursor = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(cursor.x, 0);
        assert!(rows(&terminal)[cursor.y as usize].trim().is_empty());
        assert!(rows(&terminal)[cursor.y as usize - 1].starts_with("abcdefghijkl"));
    }

    #[test]
    fn a_large_paste_keeps_the_tail_and_cursor_visible_without_scroll_truncation() {
        let mut terminal = draw(30, 10, &("a\n".repeat(70_000) + "tail"), None);
        let cursor = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(cursor.x, 4);
        assert!(rows(&terminal)[cursor.y as usize].starts_with("tail"));
    }

    #[test]
    fn selected_option_remains_visible_beside_a_multiline_reply_in_a_small_terminal() {
        let panel = Panel {
            title: "Choose".into(),
            options: (0..30).map(|i| format!("choice-{i}")).collect(),
            selected: 29,
            multiple: true,
            checked: HashSet::from([29]),
            kind: PanelKind::Question,
            source: serde_json::Value::Null,
            draft: Input::default(),
        };
        let terminal = draw(40, 7, "line 1\nline 2\nline 3", Some(&panel));
        assert!(
            rows(&terminal)
                .iter()
                .any(|row| row.contains("› 30 [x] choice-29"))
        );
    }

    #[test]
    fn tiny_model_and_session_lists_show_the_selected_row_and_keep_the_editor() {
        for height in 2..=5 {
            for kind in [PanelKind::Models, PanelKind::Sessions] {
                let panel = Panel {
                    title: "Choose".into(),
                    options: vec!["first".into(), "second".into(), "last".into()],
                    selected: 2,
                    multiple: false,
                    checked: HashSet::new(),
                    kind,
                    source: serde_json::Value::Null,
                    draft: Input::default(),
                };
                let mut terminal = draw(32, height, "draft", Some(&panel));
                let output = rows(&terminal);
                assert!(
                    output.iter().any(|row| row.contains("3 last")),
                    "{output:?}"
                );
                let cursor = terminal.backend_mut().get_cursor_position().unwrap();
                assert!(output[usize::from(cursor.y)].contains("draft"));
            }
        }
    }

    #[test]
    fn tiny_terminals_keep_a_line_of_input_and_the_caret_visible() {
        for height in 1..=6 {
            let mut terminal = draw(12, height, "中a", None);
            let cursor = terminal.backend_mut().get_cursor_position().unwrap();
            let output = rows(&terminal);
            assert!(
                output.iter().any(|row| row.contains("中a")),
                "height={height}"
            );
            assert!(
                output[cursor.y as usize].starts_with("中a"),
                "height={height}"
            );
            assert_eq!(cursor.x, 3, "height={height}");
        }
    }

    #[test]
    fn misplaced_inline_header_values_are_masked_before_submission() {
        for command in [
            "/opencode headers X-Key=inline-private-value",
            "/codex headers X-Key=inline-private-value",
            "/model headers 1 X-Key=inline-private-value",
            "/opencode HEADERS X-Key=inline-private-value",
            "/opencode 'headers' X-Key=inline-private-value",
        ] {
            let terminal = draw(90, 10, command, None);
            let output = rows(&terminal).join("\n");
            assert!(!output.contains("inline-private-value"), "{command}");
            assert!(output.contains("Input masked"));
        }
    }

    #[test]
    fn secrets_do_not_reach_the_rendered_buffer_and_tiny_sizes_do_not_panic() {
        let panel = Panel {
            title: "API key".into(),
            options: vec![],
            selected: 0,
            multiple: false,
            checked: HashSet::new(),
            kind: PanelKind::ConnectorSecret,
            source: serde_json::Value::Null,
            draft: Input::default(),
        };
        let terminal = draw(60, 10, "private-中文-key", Some(&panel));
        let output = rows(&terminal).join("\n");
        assert!(!output.contains("private") && !output.contains("中文"));
        assert!(output.contains("Input masked"));
        for width in [0, 1, 2, 4, 12] {
            for height in [0, 1, 2, 3, 5] {
                draw(width, height, "中文👩‍💻\nnext", None);
            }
        }
    }
}

#[cfg(test)]
mod numbered_panel_label_tests {
    use super::numbered_panel_label;

    #[test]
    fn numeric_panel_labels_are_distinct_from_their_display_index() {
        assert_eq!(numbered_panel_label(1, "", "10%"), "1 10%");
        assert_eq!(
            numbered_panel_label(12, "", "3.0 \u{7248}"),
            "12 3.0 \u{7248}"
        );
        assert_ne!(
            numbered_panel_label(1, "", "23"),
            numbered_panel_label(12, "", "3")
        );
    }

    #[test]
    fn checkbox_and_unicode_labels_keep_their_existing_meaning() {
        assert_eq!(
            numbered_panel_label(30, "[x] ", "choice-29"),
            "30 [x] choice-29"
        );
        assert_eq!(
            numbered_panel_label(2, "[ ] ", "\u{9009}\u{9879}\u{1f9ea}"),
            "2 [ ] \u{9009}\u{9879}\u{1f9ea}"
        );
    }

    #[test]
    fn labels_keep_the_existing_display_text_filter_and_tab_expansion() {
        assert_eq!(numbered_panel_label(1, "", "A\x1b\tB\x03"), "1 A    B");
    }
}

#[cfg(test)]
mod footer_hint_tests {
    use super::footer_hint;

    #[test]
    fn a_single_choice_catalog_does_not_advertise_space_to_toggle() {
        let hint = footer_hint(false, true, true);
        assert!(!hint.contains("Space"));
        assert!(hint.contains("↑↓ move"));
    }

    #[test]
    fn the_first_22_columns_explain_how_to_choose_and_cancel() {
        // These leading characters are intentionally ASCII, one cell each.
        assert!(footer_hint(false, true, true).starts_with("Enter pick  Esc cancel"));
    }

    #[test]
    fn other_footers_are_not_replaced_by_catalog_instructions() {
        assert!(footer_hint(false, true, false).contains("Space multi-select"));
        assert!(footer_hint(false, false, false).starts_with("Enter send"));
        assert!(footer_hint(true, false, false).starts_with("Input masked"));
        assert!(footer_hint(true, true, true).starts_with("Input masked"));
    }
}

#[cfg(test)]
mod live_output_rows_tests {
    use super::screen_rows;

    #[test]
    fn three_rows_fit_status_live_output_and_editor_even_with_a_multiline_draft() {
        for editor_lines in [1, 2, 3, 100] {
            assert_eq!(
                screen_rows(3, editor_lines, false, false, true),
                [1, 1, 1, 0]
            );
        }
    }

    #[test]
    fn three_rows_leave_a_second_editor_line_when_idle() {
        assert_eq!(screen_rows(3, 2, false, false, false), [1, 0, 2, 0]);
    }

    #[test]
    fn no_layout_or_option_changes_for_shorter_taller_or_panel_views() {
        assert_eq!(screen_rows(2, 2, false, false, true), [0, 0, 2, 0]);
        assert_eq!(screen_rows(4, 2, false, false, true), [1, 1, 1, 1]);
        let normal_panel = screen_rows(3, 2, true, false, false);
        assert_eq!(screen_rows(3, 2, true, false, true), normal_panel);
        let ordinary_picker = screen_rows(3, 2, true, true, false);
        assert_eq!(screen_rows(3, 2, true, true, true), ordinary_picker);
    }
}
