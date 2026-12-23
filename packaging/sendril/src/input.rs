//! Where typed lines come from. `chat` at a terminal edits them with history; everything else reads
//! plain lines. Messages and the answers to approval questions come from the same place, so that no
//! line is taken by the wrong one.

use std::io::{BufRead, Write};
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
    /// Keeps a message in the history.
    fn remember(&mut self, _message: &str) {}
    /// The words Tab completes at the start of a line, such as `/help`.
    fn complete_with(&mut self, _words: Vec<String>) {}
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
        let _ = write!(output, "{prompt}");
        let _ = output.flush();
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) | Err(_) => Typed::End,
            Ok(_) => Typed::Line(line.trim_end_matches(['\n', '\r']).to_owned()),
        }
    }
}

/// The plain lines of standard input.
pub fn stdin_lines() -> SharedLines {
    Arc::new(Mutex::new(Box::new(PlainLines(std::io::BufReader::new(
        std::io::stdin(),
    )))))
}

/// Completes the first word of a line from a list.
#[derive(Default)]
struct Words(Vec<String>);

impl Words {
    fn matching(&self, typed: &str) -> Vec<String> {
        if !typed.starts_with('/') || typed.contains(char::is_whitespace) {
            return Vec::new();
        }
        self.0
            .iter()
            .filter(|word| word.starts_with(typed))
            // With the space, what is typed next is the argument.
            .map(|word| format!("{word} "))
            .collect()
    }
}

impl Completer for Words {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        Ok((0, self.matching(line.get(..pos).unwrap_or_default())))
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
        })
    }
}

impl Lines for EditedLines {
    fn read(&mut self, prompt: &str, _output: &mut dyn Write) -> Typed {
        match self.editor.readline(prompt) {
            Ok(line) => Typed::Line(line),
            Err(ReadlineError::Interrupted) => Typed::Interrupted,
            Err(_) => Typed::End,
        }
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
            helper.0 = words;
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
        let words = Words(vec!["/help".into(), "/history".into(), "/exit".into()]);
        assert_eq!(words.matching("/h"), ["/help ", "/history "]);
        assert!(words.matching("say /h").is_empty());
        assert!(words.matching("/help me").is_empty());
    }
}
