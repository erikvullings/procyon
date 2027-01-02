//! Where typed lines come from. `chat` at a terminal edits them with history; everything else reads
//! plain lines. Messages and the answers to approval questions come from the same place, so that no
//! line is taken by the wrong one.

use std::io::{BufRead, IsTerminal as _, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rustyline::completion::Completer;
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::DefaultHistory;
use rustyline::validate::Validator;
use rustyline::{Behavior, CompletionType, Config, Context, Editor, ExternalPrinter as _, Helper};

use crate::background::Printer;
use crate::files::walker;

/// What one read gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// A line, without its end.
    Line(String),
    /// Ctrl-C while the line was edited.
    Interrupted,
    /// The input is over.
    End,
}

/// A source of typed lines.
pub trait Lines: Send {
    /// Shows `prompt` (on `output`, unless the source draws its own) and reads one line.
    fn read(&mut self, prompt: &str, output: &mut dyn Write) -> Typed;
    /// Drops what was typed before now, so that it does not answer a question not yet seen.
    fn discard_typed(&mut self) {}
    /// Starts the next line read with `text`, begun while nothing was read.
    fn prefill(&mut self, _text: String) {}
    /// Keeps a message in the history.
    fn remember(&mut self, _message: &str) {}
    /// The words Tab completes at the start of a line, such as `/help`.
    fn complete_with(&mut self, _words: Vec<String>) {}
    /// The folder whose files Tab completes after an `@`.
    fn complete_files(&mut self, _root: PathBuf) {}
    /// Writes above the line being typed; `None` when the source cannot.
    fn printer(&mut self) -> Option<Printer> {
        None
    }
}

/// Lines shared by the chat and the approval questions.
pub type SharedLines = Arc<Mutex<Box<dyn Lines>>>;

/// Lines of a plain reader.
pub struct PlainLines<R>(pub R);

impl<R: BufRead + Send> Lines for PlainLines<R> {
    fn read(&mut self, prompt: &str, output: &mut dyn Write) -> Typed {
        crate::notebar::lower();
        let _ = write!(output, "{prompt}");
        let _ = output.flush();
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) | Err(_) => Typed::End,
            Ok(_) => Typed::Line(line.trim_end_matches(['\n', '\r']).to_owned()),
        }
    }
}

/// The lines of standard input.
struct StdinLines(PlainLines<std::io::BufReader<std::io::Stdin>>);

impl Lines for StdinLines {
    fn read(&mut self, prompt: &str, output: &mut dyn Write) -> Typed {
        self.0.read(prompt, output)
    }

    fn discard_typed(&mut self) {
        // Lines of a pipe were not typed too early: they are all there is.
        if std::io::stdin().is_terminal() {
            let read_ahead = self.0.0.buffer().len();
            self.0.0.consume(read_ahead);
            flush_terminal();
        }
    }
}

/// Puts the terminal back as it was when dropped: a prompt that is still open when the program is
/// told to end leaves it without echo.
#[derive(Debug)]
pub struct Terminal {
    #[cfg(unix)]
    before: Option<rustix::termios::Termios>,
}

impl Terminal {
    /// Remembers how the terminal is now.
    pub fn kept() -> Self {
        Self {
            #[cfg(unix)]
            before: rustix::termios::tcgetattr(rustix::stdio::stdin()).ok(),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(before) = &self.before {
            let _ = rustix::termios::tcsetattr(
                rustix::stdio::stdin(),
                rustix::termios::OptionalActions::Now,
                before,
            );
        }
    }
}

/// Drops what the terminal holds that nobody has read.
#[cfg(unix)]
fn flush_terminal() {
    // Without a terminal there is nothing to drop.
    let _ = rustix::termios::tcflush(
        rustix::stdio::stdin(),
        rustix::termios::QueueSelector::IFlush,
    );
}

#[cfg(not(unix))]
fn flush_terminal() {}

/// The plain lines of standard input.
pub fn stdin_lines() -> SharedLines {
    Arc::new(Mutex::new(Box::new(StdinLines(PlainLines(
        std::io::BufReader::new(std::io::stdin()),
    )))))
}

/// Most files Tab offers at once, and most entries it looks through for them.
const OFFERED_FILES: usize = 50;
const SEARCHED_ENTRIES: usize = 50_000;

/// Completes a command at the start of a line, and a file after an `@` anywhere in it.
#[derive(Default)]
struct Words {
    commands: Vec<String>,
    root: Option<PathBuf>,
}

impl Words {
    /// What Tab puts in place of the text from the returned position to the end of `typed`.
    fn completed(&self, typed: &str) -> (usize, Vec<String>) {
        let start = typed
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(0, |(index, c)| index + c.len_utf8());
        match (typed[start..].strip_prefix('@'), &self.root) {
            // The `@` goes too: the model gets the plain path.
            (Some(part), Some(root)) => (start, files_matching(root, part)),
            _ => (0, self.matching(typed)),
        }
    }

    fn matching(&self, typed: &str) -> Vec<String> {
        if !typed.starts_with('/') || typed.contains(char::is_whitespace) {
            return Vec::new();
        }
        self.commands
            .iter()
            .filter(|word| word.starts_with(typed))
            // With the space, what is typed next is the argument.
            .map(|word| format!("{word} "))
            .collect()
    }
}

/// The files below `root` whose path holds `part`, those whose name starts with it first.
fn files_matching(root: &Path, part: &str) -> Vec<String> {
    let part = part.to_lowercase();
    let mut found: Vec<(bool, String)> = walker(root)
        .take(SEARCHED_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?;
            let path = path.to_string_lossy().replace('\\', "/");
            let lower = path.to_lowercase();
            if !lower.contains(&part) {
                return None;
            }
            let name = lower.rsplit('/').next().unwrap_or_default();
            Some((!name.starts_with(&part), path))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .take(OFFERED_FILES)
        .map(|(_, path)| format!("{path} "))
        .collect()
}

impl Completer for Words {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        Ok(self.completed(line.get(..pos).unwrap_or_default()))
    }
}

impl Hinter for Words {
    type Hint = String;
}
impl Highlighter for Words {}
impl Validator for Words {}
impl Helper for Words {}

/// Lines edited at the terminal, with arrow keys and a history kept in a file.
pub struct EditedLines {
    editor: Editor<Words, DefaultHistory>,
    history: Option<PathBuf>,
    begun: String,
}

impl EditedLines {
    /// An editor whose history is loaded from, and saved to, `history`.
    pub fn new(history: Option<&Path>) -> rustyline::Result<Self> {
        let config = Config::builder()
            // The terminal itself, so that standard output stays the answers'.
            .behavior(Behavior::PreferTerm)
            .completion_type(CompletionType::List)
            .auto_add_history(false)
            .build();
        let mut editor = Editor::with_config(config)?;
        editor.set_helper(Some(Words::default()));
        if let Some(path) = history {
            // There is none before the first chat.
            let _ = editor.load_history(path);
        }
        Ok(Self {
            editor,
            history: history.map(Path::to_path_buf),
            begun: String::new(),
        })
    }
}

impl Lines for EditedLines {
    fn read(&mut self, prompt: &str, _output: &mut dyn Write) -> Typed {
        crate::notebar::lower();
        let begun = std::mem::take(&mut self.begun);
        match self.editor.readline_with_initial(prompt, (&begun, "")) {
            Ok(line) => Typed::Line(line),
            Err(ReadlineError::Interrupted) => Typed::Interrupted,
            Err(_) => Typed::End,
        }
    }

    fn discard_typed(&mut self) {
        flush_terminal();
    }

    fn prefill(&mut self, text: String) {
        self.begun = text;
    }

    fn remember(&mut self, message: &str) {
        let _ = self.editor.add_history_entry(message);
        if let Some(path) = &self.history {
            if let Some(folder) = path.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = self.editor.save_history(path);
        }
    }

    fn printer(&mut self) -> Option<Printer> {
        let mut printer = self.editor.create_external_printer().ok()?;
        // A notice that cannot be shown is not worth ending the chat for.
        Some(Box::new(move |text| {
            let _ = printer.print(text);
        }))
    }

    fn complete_with(&mut self, words: Vec<String>) {
        if let Some(helper) = self.editor.helper_mut() {
            helper.commands = words;
        }
    }

    fn complete_files(&mut self, root: PathBuf) {
        if let Some(helper) = self.editor.helper_mut() {
            helper.root = Some(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn plain_lines_show_the_prompt_and_end_with_the_input() {
        let mut lines = PlainLines(Cursor::new(b"one\r\n\n".to_vec()));
        let mut shown = Vec::new();
        assert_eq!(lines.read("> ", &mut shown), Typed::Line("one".into()));
        assert_eq!(lines.read("> ", &mut shown), Typed::Line(String::new()));
        assert_eq!(lines.read("> ", &mut shown), Typed::End);
        assert_eq!(shown, b"> > > ");
    }

    #[test]
    fn tab_completes_a_command_at_the_start_of_a_line_only() {
        let words = Words {
            commands: vec!["/help".into(), "/history".into(), "/exit".into()],
            root: None,
        };
        assert_eq!(words.matching("/h"), ["/help ", "/history "]);
        assert!(words.matching("say /h").is_empty());
        assert!(words.matching("/help me").is_empty());
    }

    #[test]
    fn tab_completes_a_part_of_a_file_name_after_an_at_sign_to_its_path() {
        let folder = tempfile::tempdir().expect("folder");
        for name in ["TASKS/0484-case-file.md", "src/case.rs", ".env"] {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            std::fs::write(path, "x").expect("file");
        }
        let words = Words {
            commands: Vec::new(),
            root: Some(folder.path().to_path_buf()),
        };
        let line = "/feature do @0484";
        assert_eq!(
            words.completed(line),
            (12, vec!["TASKS/0484-case-file.md ".to_owned()])
        );
        // A name that starts with it comes before one that only holds it.
        assert_eq!(
            words.completed("@case").1,
            ["src/case.rs ", "TASKS/0484-case-file.md "]
        );
        assert!(
            words.completed("@env").1.is_empty(),
            "secrets are not offered"
        );
        assert!(words.completed("mail me@case").1.is_empty());
    }
}
