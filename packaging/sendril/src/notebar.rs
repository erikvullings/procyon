//! The line a note is typed on while a turn runs: pinned to the bottom of the terminal, with
//! everything else scrolling above it, so that what arrives does not cut into what is typed.

/// The note being typed.
#[derive(Debug, Default)]
struct Editor {
    text: String,
    /// The first bytes of a character still arriving.
    partial: Vec<u8>,
    /// Inside an escape sequence, such as an arrow key.
    escape: Escape,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Escape {
    #[default]
    No,
    Started,
    Arguments,
}

impl Editor {
    /// Takes what the terminal sent; returns the lines that were entered.
    fn keys(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut entered = Vec::new();
        for &byte in bytes {
            match (self.escape, byte) {
                (Escape::Started, b'[' | b'O') => self.escape = Escape::Arguments,
                (Escape::Started, _) | (Escape::Arguments, 0x40..=0x7e) => {
                    self.escape = Escape::No;
                }
                (Escape::Arguments, _) => {}
                (Escape::No, 0x1b) => self.escape = Escape::Started,
                (Escape::No, b'\r' | b'\n') => {
                    let line = std::mem::take(&mut self.text);
                    if !line.trim().is_empty() {
                        entered.push(line);
                    }
                }
                // Backspace.
                (Escape::No, 0x08 | 0x7f) => {
                    self.text.pop();
                }
                // Ctrl-U.
                (Escape::No, 0x15) => self.text.clear(),
                // Ctrl-W.
                (Escape::No, 0x17) => {
                    let kept = self.text.trim_end().rfind(' ').map_or(0, |space| space + 1);
                    self.text.truncate(kept);
                }
                (Escape::No, b'\t') => self.text.push(' '),
                (Escape::No, 0..0x20) => {}
                (Escape::No, _) => self.character(byte),
            }
        }
        entered
    }

    fn character(&mut self, byte: u8) {
        self.partial.push(byte);
        match std::str::from_utf8(&self.partial) {
            Ok(character) => {
                self.text.push_str(character);
                self.partial.clear();
            }
            // Not all of it has arrived.
            Err(error) if error.error_len().is_none() => {}
            Err(_) => self.partial.clear(),
        }
    }

    /// The bar as shown in `width` columns: the end of a long note, then the cursor.
    fn shown(&self, width: usize) -> String {
        const LABEL: &str = "note> ";
        if self.text.is_empty() {
            let hint = "type to steer, Enter sends";
            let room = width.saturating_sub(LABEL.len() + 1);
            let hint: String = hint.chars().take(room).collect();
            return format!("{LABEL}\x1b[7m \x1b[0m\x1b[2m{hint}\x1b[0m");
        }
        let room = width.saturating_sub(LABEL.len() + 1);
        let skipped = self.text.chars().count().saturating_sub(room);
        let end: String = self.text.chars().skip(skipped).collect();
        format!("{LABEL}{end}\x1b[7m \x1b[0m")
    }
}

#[cfg(unix)]
pub use terminal::{keys, lower, raise, status, take_unsent};

/// Elsewhere there is no bar.
#[cfg(not(unix))]
pub fn lower() {}

/// Elsewhere there is no bar, so nothing is left unsent.
#[cfg(not(unix))]
pub fn take_unsent() -> String {
    String::new()
}

#[cfg(unix)]
mod terminal {
    use std::io::{IsTerminal as _, Write as _};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use rustix::termios::{
        LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcgetwinsize, tcsetattr,
    };

    use super::Editor;

    /// Fewer rows leave no room worth splitting.
    const FEWEST_ROWS: u16 = 5;

    /// The terminal as it was, and the size the bar was drawn for.
    struct Raised {
        before: Termios,
        rows: u16,
        columns: u16,
    }

    #[derive(Default)]
    struct Screen {
        raised: Option<Raised>,
        editor: Editor,
        /// Shown at the right end, when there is room.
        status: String,
    }

    static SCREEN: Mutex<Option<Screen>> = Mutex::new(None);

    fn screen() -> MutexGuard<'static, Option<Screen>> {
        SCREEN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes `text` to the terminal in one piece, between other writers' lines.
    fn write(text: &str) {
        let mut output = std::io::stdout().lock();
        let _ = output.flush();
        let _ = std::io::stderr().lock().write_all(text.as_bytes());
    }

    fn draw(editor: &Editor, status: &str, rows: u16, columns: u16) {
        let columns = usize::from(columns);
        let length = status.chars().count();
        // Never more than half the line, so that the note stays readable.
        let status = (length > 0 && length + 1 < columns / 2).then(|| {
            let column = columns - length;
            format!("\x1b[{rows};{column}H\x1b[2m{status}\x1b[0m")
        });
        let room = columns - status.as_ref().map_or(0, |_| length + 2);
        write(&format!(
            "\x1b7\x1b[{rows};1H\x1b[2K{}{}\x1b8",
            editor.shown(room),
            status.unwrap_or_default()
        ));
    }

    /// Keeps the bottom row out of the scrolling.
    fn reserve(rows: u16) {
        // The new line makes sure the bottom row holds nothing that is wanted.
        write(&format!("\n\x1b[A\x1b7\x1b[1;{}r\x1b8", rows - 1));
    }

    fn size() -> Option<(u16, u16)> {
        let size = tcgetwinsize(rustix::stdio::stderr()).ok()?;
        (size.ws_row >= FEWEST_ROWS).then_some((size.ws_row, size.ws_col))
    }

    /// Pins the bar, or redraws it after a resize; says whether it is there.
    pub fn raise() -> bool {
        if !std::io::stdin().is_terminal()
            || !std::io::stderr().is_terminal()
            || std::env::var_os("TERM").is_some_and(|term| term == "dumb")
        {
            return false;
        }
        let Some((rows, columns)) = size() else {
            lower();
            return false;
        };
        let mut screen = screen();
        let screen = screen.get_or_insert_default();
        match &mut screen.raised {
            Some(raised) if (raised.rows, raised.columns) == (rows, columns) => {}
            Some(raised) => {
                (raised.rows, raised.columns) = (rows, columns);
                reserve(rows);
                draw(&screen.editor, &screen.status, rows, columns);
            }
            None => {
                let stdin = rustix::stdio::stdin();
                let Ok(before) = tcgetattr(stdin) else {
                    return false;
                };
                // Keys arrive one by one, unshown; Ctrl-C still interrupts.
                let mut keys = before.clone();
                keys.local_modes
                    .remove(LocalModes::ICANON | LocalModes::ECHO);
                keys.special_codes[SpecialCodeIndex::VMIN] = 1;
                keys.special_codes[SpecialCodeIndex::VTIME] = 0;
                // A suspended program would leave the terminal split: no Ctrl-Z meanwhile.
                keys.special_codes[SpecialCodeIndex::VSUSP] =
                    if cfg!(target_os = "linux") { 0 } else { 0xff };
                if tcsetattr(stdin, OptionalActions::Now, &keys).is_err() {
                    return false;
                }
                reserve(rows);
                draw(&screen.editor, &screen.status, rows, columns);
                screen.raised = Some(Raised {
                    before,
                    rows,
                    columns,
                });
            }
        }
        true
    }

    /// Gives the terminal back as it was; what was typed is kept.
    pub fn lower() {
        let Some(raised) = screen().as_mut().and_then(|screen| screen.raised.take()) else {
            return;
        };
        write(&format!("\x1b7\x1b[r\x1b[{};1H\x1b[2K\x1b8", raised.rows));
        let _ = tcsetattr(rustix::stdio::stdin(), OptionalActions::Now, &raised.before);
    }

    /// Takes what was typed at the bar; returns the lines that were entered.
    pub fn keys(bytes: &[u8]) -> Vec<String> {
        let mut screen = screen();
        let Some(screen) = screen.as_mut() else {
            return Vec::new();
        };
        let entered = screen.editor.keys(bytes);
        if let Some(raised) = &screen.raised {
            draw(&screen.editor, &screen.status, raised.rows, raised.columns);
        }
        entered
    }

    /// Puts `text` at the right end of the bar.
    pub fn status(text: String) {
        let mut screen = screen();
        let Some(screen) = screen.as_mut() else {
            return;
        };
        if screen.status != text {
            screen.status = text;
            if let Some(raised) = &screen.raised {
                draw(&screen.editor, &screen.status, raised.rows, raised.columns);
            }
        }
    }

    /// The note begun and not entered, which is taken off the bar.
    pub fn take_unsent() -> String {
        screen()
            .as_mut()
            .map(|screen| std::mem::take(&mut screen.editor.text))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_keys_make_lines_with_backspace_and_word_and_line_erase() {
        let mut editor = Editor::default();
        assert!(editor.keys(b"usx\x7fe one").is_empty());
        assert_eq!(
            editor.keys(b"\rand two three\x17four\n"),
            ["use one", "and two four"]
        );
        assert!(editor.keys(b"gone\x15  \r").is_empty());
        assert_eq!(editor.keys(b"a\tb\r"), ["a b"]);
    }

    #[test]
    fn arrow_keys_are_ignored_and_a_split_character_arrives_whole() {
        let mut editor = Editor::default();
        editor.keys(b"a\x1b[D\x1b[1;5C\x1bOAb");
        editor.keys(&[0xc3]);
        editor.keys(&[0xa9]);
        assert_eq!(editor.keys(b"\r"), ["abé"]);
    }

    #[test]
    fn a_long_note_shows_its_end() {
        let mut editor = Editor::default();
        editor.keys(b"abcdefghij");
        assert_eq!(editor.shown(11), "note> ghij\x1b[7m \x1b[0m");
    }
}
