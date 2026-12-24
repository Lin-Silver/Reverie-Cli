use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use std::{
    collections::VecDeque,
    io, thread,
    time::{Duration, Instant},
};
use termwiz::input::{InputEvent, InputParser, KeyCode as NativeKey, Modifiers};
use windows_sys::Win32::System::Console::{
    ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetStdHandle, INPUT_RECORD, PeekConsoleInputW,
    ReadConsoleInputW, ReadConsoleW, STD_INPUT_HANDLE, SetConsoleMode, WINDOW_BUFFER_SIZE_EVENT,
};

pub struct InputEvents {
    console: usize,
    saved_mode: u32,
    parser: InputParser,
    queue: VecDeque<Event>,
    escape: Option<Instant>,
    surrogate: Option<u16>,
}

fn escape_deadline(text: &str) -> Option<Instant> {
    text.ends_with('\x1b').then(Instant::now)
}

impl InputEvents {
    pub fn new() -> io::Result<Self> {
        // Keep keyboard input in the VT stream, including split paste sequences.
        // Native resize records are handled separately in poll.
        let console = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut saved_mode = 0;
        if unsafe { GetConsoleMode(console, &mut saved_mode) } == 0
            || unsafe { SetConsoleMode(console, saved_mode | ENABLE_VIRTUAL_TERMINAL_INPUT) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            console: console as usize,
            saved_mode,
            parser: InputParser::new(),
            queue: VecDeque::new(),
            escape: None,
            surrogate: None,
        })
    }

    fn parse(&mut self, bytes: &[u8], more: bool) {
        for event in self.parser.parse_as_vec(bytes, more) {
            if let Some(event) = convert(event) {
                self.queue.push_back(event);
            }
        }
    }

    pub fn poll(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        let started = Instant::now();
        loop {
            if let Some(event) = self.queue.pop_front() {
                return Ok(Some(event));
            }
            let mut record = INPUT_RECORD::default();
            let mut count = 0;
            if unsafe { PeekConsoleInputW(self.console as _, &mut record, 1, &mut count) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // ConPTY queues resize records even without ENABLE_WINDOW_INPUT.
            // ReadConsoleW discards them and waits for a key. This is the sole
            // input reader: consume only an already-peeked resize record.
            if count == 1 && u32::from(record.EventType) == WINDOW_BUFFER_SIZE_EVENT {
                let mut read = 0;
                if unsafe { ReadConsoleInputW(self.console as _, &mut record, 1, &mut read) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                if read != 1 || u32::from(record.EventType) != WINDOW_BUFFER_SIZE_EVENT {
                    return Err(io::Error::other(
                        "Console resize record changed while reading",
                    ));
                }
                let size = unsafe { record.Event.WindowBufferSizeEvent.dwSize };
                return Ok(Some(Event::Resize(
                    size.X.max(1) as u16,
                    size.Y.max(1) as u16,
                )));
            }
            if count > 0 {
                let mut buffer = [0u16; 128];
                let mut read = 0;
                if unsafe {
                    ReadConsoleW(
                        self.console as _,
                        buffer.as_mut_ptr().cast(),
                        buffer.len() as u32,
                        &mut read,
                        std::ptr::null(),
                    )
                } == 0
                {
                    return Err(io::Error::last_os_error());
                }
                let mut text = String::new();
                for unit in &buffer[..read as usize] {
                    let unit = *unit;
                    if (0xd800..=0xdbff).contains(&unit) {
                        if let Some(previous) = self.surrogate.replace(unit) {
                            text.push_str(&String::from_utf16_lossy(&[previous]));
                        }
                        continue;
                    }
                    if let Some(high) = self.surrogate.take() {
                        text.push_str(&String::from_utf16_lossy(&[high, unit]));
                    } else {
                        text.push_str(&String::from_utf16_lossy(&[unit]));
                    }
                }
                if !text.is_empty() {
                    self.escape = escape_deadline(&text);
                    self.parse(text.as_bytes(), true);
                }
            }
            if self
                .escape
                .is_some_and(|time| time.elapsed() >= Duration::from_millis(40))
            {
                self.escape = None;
                self.parse(&[], false);
            }
            if started.elapsed() >= timeout {
                return Ok(self.queue.pop_front());
            }
            if self.queue.is_empty() {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

impl Drop for InputEvents {
    fn drop(&mut self) {
        unsafe { SetConsoleMode(self.console as _, self.saved_mode) };
    }
}

fn convert(event: InputEvent) -> Option<Event> {
    match event {
        InputEvent::Paste(text) => Some(Event::Paste(text)),
        InputEvent::Key(key) => {
            let mut modifiers = KeyModifiers::empty();
            for (source, target) in [
                (Modifiers::CTRL, KeyModifiers::CONTROL),
                (Modifiers::ALT, KeyModifiers::ALT),
                (Modifiers::SHIFT, KeyModifiers::SHIFT),
            ] {
                if key.modifiers.contains(source) {
                    modifiers |= target;
                }
            }
            let code = match key.key {
                NativeKey::Char('\r') | NativeKey::Enter => KeyCode::Enter,
                NativeKey::Char('\n') => {
                    modifiers |= KeyModifiers::CONTROL;
                    KeyCode::Char('j')
                }
                NativeKey::Char(ch) => KeyCode::Char(ch),
                NativeKey::Escape => KeyCode::Esc,
                NativeKey::Backspace => KeyCode::Backspace,
                NativeKey::Delete => KeyCode::Delete,
                NativeKey::Tab => KeyCode::Tab,
                NativeKey::Home | NativeKey::KeyPadHome => KeyCode::Home,
                NativeKey::End | NativeKey::KeyPadEnd => KeyCode::End,
                NativeKey::UpArrow | NativeKey::ApplicationUpArrow => KeyCode::Up,
                NativeKey::DownArrow | NativeKey::ApplicationDownArrow => KeyCode::Down,
                NativeKey::LeftArrow | NativeKey::ApplicationLeftArrow => KeyCode::Left,
                NativeKey::RightArrow | NativeKey::ApplicationRightArrow => KeyCode::Right,
                NativeKey::PageUp => KeyCode::PageUp,
                NativeKey::PageDown => KeyCode::PageDown,
                NativeKey::Function(number) => KeyCode::F(number),
                _ => return None,
            };
            Some(Event::Key(KeyEvent::new(code, modifiers)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_chunks_with_idle(chunks: &[&str]) -> Vec<Event> {
        let mut parser = InputParser::new();
        let mut events = Vec::new();
        for text in chunks {
            events.extend(parser.parse_as_vec(text.as_bytes(), true));
            if escape_deadline(text).is_some() {
                events.extend(parser.parse_as_vec(&[], false));
            }
        }
        events.into_iter().filter_map(convert).collect()
    }

    #[test]
    fn vt_read_idle_delivers_escape_after_a_paste_in_the_same_console_batch() {
        let events = read_chunks_with_idle(&["\x1b[20", "0~first0~中文😀\x1b[201~\x1b"]);
        assert_eq!(
            events,
            [
                Event::Paste("first0~中文😀".into()),
                Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::empty()))
            ]
        );
    }

    #[test]
    fn vt_read_idle_does_not_finish_an_open_paste_or_strip_literal_escape_text() {
        let events = read_chunks_with_idle(&["\x1b[200~start0~\x1b", "中文😀\x1b[201~"]);
        assert_eq!(events, [Event::Paste("start0~\x1b中文😀".into())]);
    }

    #[test]
    fn vt_paste_keeps_fragmented_boundaries_newlines_and_control_text_out_of_key_actions() {
        let mut parser = InputParser::new();
        let chunks: &[&[u8]] = &[
            b"\x1b[20",
            b"0~first\r\n",
            "中文😀\x03\x1b".as_bytes(),
            b"[201",
            b"~\r",
        ];
        let events = chunks
            .iter()
            .flat_map(|bytes| parser.parse_as_vec(bytes, true))
            .filter_map(convert)
            .collect::<Vec<_>>();
        assert_eq!(
            events,
            [
                Event::Paste("first\r\n中文😀\x03".into()),
                Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()))
            ]
        );
    }
}
