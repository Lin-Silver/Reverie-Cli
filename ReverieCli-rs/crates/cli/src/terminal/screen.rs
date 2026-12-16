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
    let header_rows = u16::from(area.height >= 3);
    let help_rows = u16::from(area.height >= 4);
    let body_rows = if panel.is_some() && area.height >= 6 {
        2
    } else {
        u16::from(area.height >= 4)
    };
    let input_rows = (lines.len().clamp(1, 3) as u16 + 2).min(
        area.height
            .saturating_sub(header_rows + help_rows + body_rows)
            .max(1),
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
        let visible = body.height.saturating_sub(1) as usize;
        let start = panel.selected.saturating_sub(visible.saturating_sub(1));
        let mut lines = vec![Line::styled(
            display_text(&panel.title),
            Style::default().fg(Color::LightCyan),
        )];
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
                Span::raw(format!("{}{checked}{}", index + 1, display_text(label))),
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
        Paragraph::new(if hidden {
            "Input masked · Enter submit · Esc/Ctrl+C cancel"
        } else if panel.is_some() {
            "↑↓ select · Space multi-select · Enter submit · Esc cancel"
        } else {
            "Enter send · Shift+Enter/Ctrl+J newline · Ctrl+C stop · /help"
        })
        .style(Style::default().fg(Color::DarkGray)),
        help,
    );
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
                .any(|row| row.contains("› 30[x] choice-29"))
        );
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
