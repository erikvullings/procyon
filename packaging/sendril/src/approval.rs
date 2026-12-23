//! Asking the person. A change or a command the policy does not allow unasked becomes a
//! [`Question`]; an [`Approver`] answers it: the person at a terminal, always yes
//! (`--auto-approve`), or always no (no terminal to ask at).

#[cfg(test)]
use std::io::BufRead;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use sendril_agent::command_effects::{CommandSite, DangerKind, danger_of};
use sendril_agent::{PermissionGate, PermissionRequest, SourceCall, SourceGate, ToolContext};

#[cfg(test)]
use crate::input::PlainLines;
use crate::input::{SharedLines, Typed};
use crate::stop::Stop;

/// What is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionKind {
    /// A change to an existing file.
    Edit,
    /// A new file.
    Create,
    /// A file removed.
    Delete,
    /// A command line.
    Command,
    /// Any other call.
    Other,
}

impl QuestionKind {
    /// Whether "all" may cover this kind for the rest of the run: file changes, never commands.
    fn can_be_granted(self) -> bool {
        matches!(self, Self::Edit | Self::Create)
    }
}

/// One thing the person is asked to allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// What kind of thing.
    pub kind: QuestionKind,
    /// One line: "Edit src/main.rs (+3 -1)".
    pub title: String,
    /// The diff, the command line, the arguments.
    pub body: String,
    /// Why this must be asked even with `--auto-approve`, when it must.
    pub danger: Option<String>,
}

/// Whoever answers questions.
#[async_trait]
pub trait Approver: Send + Sync {
    /// Whether the person allows it.
    async fn ask(&self, question: &Question) -> bool;

    /// Whether this approver says yes without asking a person: dangerous commands are then
    /// refused instead.
    fn automatic(&self) -> bool {
        false
    }

    /// Whether a person is there to answer the model's own questions.
    fn interactive(&self) -> bool {
        false
    }

    /// What the person says to `question`; `None` when they say nothing.
    async fn answer(&self, _question: &str) -> Option<String> {
        None
    }
}

/// `--auto-approve`: everything the allow flags offered is allowed.
#[derive(Debug, Clone, Copy, Default)]
pub struct AutoApprove;

#[async_trait]
impl Approver for AutoApprove {
    async fn ask(&self, question: &Question) -> bool {
        question.danger.is_none()
    }

    fn automatic(&self) -> bool {
        true
    }
}

/// No terminal and no `--auto-approve`: every question is declined, so a run never waits.
#[derive(Debug, Clone, Copy, Default)]
pub struct Decline;

#[async_trait]
impl Approver for Decline {
    async fn ask(&self, question: &Question) -> bool {
        eprintln!(
            "sendril: declined: {} (no terminal to ask at; use --auto-approve to allow)",
            question.title
        );
        false
    }
}

/// The person at a terminal: the question goes to one stream, the answer comes from the lines
/// they type.
pub struct Terminal {
    lines: SharedLines,
    output: Arc<Mutex<Box<dyn Write + Send>>>,
    all_changes: AtomicBool,
    stop: Stop,
}

impl Terminal {
    /// Questions on `output`, answers from `input`.
    #[cfg(test)]
    pub fn new(input: impl BufRead + Send + 'static, output: impl Write + Send + 'static) -> Self {
        Self::with_lines(
            Arc::new(Mutex::new(Box::new(PlainLines(input)))),
            output,
            Stop::default(),
        )
    }

    /// Questions on `output`, answers from `lines`; Ctrl-C at a question stops `stop`.
    pub fn with_lines(lines: SharedLines, output: impl Write + Send + 'static, stop: Stop) -> Self {
        Self {
            lines,
            output: Arc::new(Mutex::new(Box::new(output))),
            all_changes: AtomicBool::new(false),
            stop,
        }
    }

    /// Writes the question and reads one line.
    fn prompt(
        lines: &SharedLines,
        output: &Mutex<Box<dyn Write + Send>>,
        stop: &Stop,
        question: &Question,
        offer_all: bool,
    ) -> Answer {
        let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writeln!(
            output,
            "\n── {} ──\n{}",
            question.title,
            question.body.trim_end()
        );
        if let Some(danger) = &question.danger {
            let _ = writeln!(output, "WARNING: {danger}");
        }
        let prompt = if offer_all {
            "Allow? [y]es / [n]o / [a]ll changes from now on: "
        } else {
            "Allow? [y]es / [n]o: "
        };
        let read = lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .read(prompt, &mut **output);
        let line = match read {
            Typed::Line(line) => line,
            Typed::Interrupted => {
                stop.stop();
                return Answer::No;
            }
            Typed::End => {
                let _ = writeln!(output, "(no answer: declined)");
                return Answer::No;
            }
        };
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => Answer::Yes,
            "a" | "all" if offer_all => Answer::All,
            _ => Answer::No,
        }
    }
}

/// What the person typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    All,
}

#[async_trait]
impl Approver for Terminal {
    async fn ask(&self, question: &Question) -> bool {
        let grantable = question.kind.can_be_granted() && question.danger.is_none();
        if grantable && self.all_changes.load(Ordering::SeqCst) {
            return true;
        }
        let (lines, output) = (Arc::clone(&self.lines), Arc::clone(&self.output));
        let (asked, stop) = (question.clone(), self.stop.clone());
        let answer = tokio::task::spawn_blocking(move || {
            Self::prompt(&lines, &output, &stop, &asked, grantable)
        })
        .await
        .unwrap_or(Answer::No);
        if answer == Answer::All {
            self.all_changes.store(true, Ordering::SeqCst);
        }
        answer != Answer::No
    }

    fn interactive(&self) -> bool {
        true
    }

    async fn answer(&self, question: &str) -> Option<String> {
        let (lines, output) = (Arc::clone(&self.lines), Arc::clone(&self.output));
        let (question, stop) = (question.to_owned(), self.stop.clone());
        tokio::task::spawn_blocking(move || {
            let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = writeln!(output, "\n── Question ──\n{question}");
            let read = lines
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .read("> ", &mut **output);
            match read {
                Typed::Line(line) => Some(line.trim().to_owned()).filter(|line| !line.is_empty()),
                Typed::Interrupted => {
                    stop.stop();
                    None
                }
                Typed::End => None,
            }
        })
        .await
        .ok()
        .flatten()
    }
}

/// Why a command is dangerous, in words for the person.
pub fn describe_danger(danger: DangerKind) -> &'static str {
    match danger {
        DangerKind::Home => "it changes the home folder, the root or a folder above it",
        DangerKind::System => "it changes a system folder",
        DangerKind::WorkingFolder => "it deletes or moves the working folder itself",
        DangerKind::Unresolved => "it changes a path that cannot be worked out before it runs",
        DangerKind::Disk => "it writes to or formats a disk",
        DangerKind::Privilege => "it runs as another user",
        DangerKind::Power => "it shuts down or restarts the machine",
        DangerKind::RemoteScript => "it pipes a download into a shell",
        DangerKind::ForkBomb => "it is a fork bomb",
        DangerKind::Unparsed => "it could not be read as a command",
    }
}

/// The danger of `command` run at `site`, in words, or `None`.
pub fn danger_text(command: &str, site: &CommandSite) -> Option<String> {
    danger_of(command, site).map(|danger| describe_danger(danger).to_owned())
}

/// Asks about the calls the policy sends to the person that no tool asks about itself: `exec`.
pub struct ApprovalGate {
    approver: Arc<dyn Approver>,
    site: CommandSite,
}

impl ApprovalGate {
    /// A gate that asks `approver` about commands run at `site`.
    pub fn new(approver: Arc<dyn Approver>, site: CommandSite) -> Self {
        Self { approver, site }
    }
}

#[async_trait]
impl PermissionGate for ApprovalGate {
    async fn allow(&self, _ctx: &ToolContext<'_>, request: PermissionRequest<'_>) -> bool {
        let question = if request.tool == "exit_plan_mode" {
            Question {
                kind: QuestionKind::Other,
                title: "Approve this plan".to_owned(),
                body: request.arguments.as_str().unwrap_or_default().to_owned(),
                danger: None,
            }
        } else if request.tool == "exec" {
            let command = request.subjects.first().cloned().unwrap_or_default();
            let explanation = request
                .arguments
                .get("explanation")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            Question {
                kind: QuestionKind::Command,
                title: "Run a command".to_owned(),
                body: format!("$ {command}\n{explanation}"),
                danger: danger_text(&command, &self.site),
            }
        } else {
            Question {
                kind: QuestionKind::Other,
                title: format!("Call {}", request.tool),
                body: request.arguments.to_string(),
                danger: None,
            }
        };
        self.approver.ask(&question).await
    }
}

#[async_trait]
impl SourceGate for ApprovalGate {
    async fn allow(&self, _ctx: &ToolContext<'_>, call: SourceCall<'_>) -> bool {
        self.approver
            .ask(&Question {
                kind: QuestionKind::Other,
                title: format!("Call {} of {}", call.tool, call.source),
                body: call.arguments.to_string(),
                danger: None,
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// A writer the test can read back.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("capture").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Capture {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().expect("capture")).into_owned()
        }
    }

    fn edit(title: &str) -> Question {
        Question {
            kind: QuestionKind::Edit,
            title: title.to_owned(),
            body: "-a\n+b\n".to_owned(),
            danger: None,
        }
    }

    fn command(danger: Option<&str>) -> Question {
        Question {
            kind: QuestionKind::Command,
            title: "Run a command".to_owned(),
            body: "$ ls".to_owned(),
            danger: danger.map(str::to_owned),
        }
    }

    fn terminal(answers: &str) -> (Terminal, Capture) {
        let capture = Capture::default();
        (
            Terminal::new(
                Cursor::new(answers.to_owned().into_bytes()),
                capture.clone(),
            ),
            capture,
        )
    }

    #[tokio::test]
    async fn the_terminal_shows_the_diff_and_takes_yes_and_no() {
        let (terminal, shown) = terminal("y\nn\nwhat\n");
        assert!(terminal.ask(&edit("Edit a.txt")).await);
        assert!(!terminal.ask(&edit("Edit b.txt")).await);
        assert!(
            !terminal.ask(&edit("Edit c.txt")).await,
            "anything else is no"
        );
        let shown = shown.text();
        assert!(
            shown.contains("Edit a.txt") && shown.contains("+b"),
            "{shown}"
        );
    }

    #[tokio::test]
    async fn no_input_declines() {
        let (terminal, shown) = terminal("");
        assert!(!terminal.ask(&edit("Edit a.txt")).await);
        assert!(shown.text().contains("declined"));
    }

    #[tokio::test]
    async fn all_covers_later_changes_but_never_commands() {
        let (terminal, _) = terminal("a\nn\n");
        assert!(terminal.ask(&edit("Edit a.txt")).await);
        assert!(
            terminal.ask(&edit("Edit b.txt")).await,
            "no second question"
        );
        assert!(
            !terminal.ask(&command(None)).await,
            "commands are asked each time"
        );
    }

    #[tokio::test]
    async fn all_is_not_offered_for_commands_or_dangers() {
        let (terminal, shown) = terminal("a\n");
        assert!(
            !terminal.ask(&command(None)).await,
            "a is not an answer there"
        );
        assert!(!shown.text().contains("[a]ll"));
    }

    #[tokio::test]
    async fn a_danger_is_shown_as_a_warning() {
        let (terminal, shown) = terminal("y\n");
        assert!(
            terminal
                .ask(&command(Some("it shuts down the machine")))
                .await
        );
        assert!(shown.text().contains("WARNING: it shuts down"));
    }

    #[tokio::test]
    async fn auto_approve_refuses_only_the_dangerous() {
        assert!(AutoApprove.ask(&command(None)).await);
        assert!(!AutoApprove.ask(&command(Some("x"))).await);
        assert!(AutoApprove.automatic());
        assert!(!Decline.ask(&command(None)).await);
        assert!(!Decline.automatic());
    }

    #[tokio::test]
    async fn the_terminal_takes_an_answer_in_words() {
        let (terminal, shown) = terminal("the second\n\n");
        assert!(terminal.interactive() && !Decline.interactive());
        assert_eq!(
            terminal.answer("Which file?").await.as_deref(),
            Some("the second")
        );
        assert_eq!(terminal.answer("Which file?").await, None);
        assert!(shown.text().contains("Which file?"));
    }

    #[test]
    fn dangerous_commands_are_named() {
        let site = CommandSite::default();
        assert!(danger_text("sudo rm -rf /", &site).is_some());
        assert!(danger_text("cargo test", &site).is_none());
    }

    #[tokio::test]
    async fn ctrl_c_at_a_question_declines_and_stops_the_turn() {
        struct Interrupt;
        impl crate::input::Lines for Interrupt {
            fn read(&mut self, _prompt: &str, _output: &mut dyn Write) -> Typed {
                Typed::Interrupted
            }
        }
        let stop = Stop::default();
        let terminal = Terminal::with_lines(
            Arc::new(Mutex::new(Box::new(Interrupt))),
            Capture::default(),
            stop.clone(),
        );
        assert!(!terminal.ask(&edit("Edit a.txt")).await);
        assert!(stop.is_stopped());
    }
}
