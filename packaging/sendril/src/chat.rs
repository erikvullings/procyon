//! `sendril chat`: messages typed one by one, answered in one saved conversation.

use std::sync::{Arc, PoisonError};

use async_trait::async_trait;
use sendril_agent::Message;

use crate::input::{SharedLines, Typed};
use crate::session::Dialogue;
use crate::sessions::{Session, Sessions};

/// What a chat understands besides messages.
const HELP: &str = "/exit or Ctrl-D ends the chat; Ctrl-C stops the running turn; a line ending in \\ \
                    goes on in the next.";

/// The person typing, and the session their conversation is saved in.
pub struct Chat {
    sessions: Sessions,
    session: Session,
    model: String,
    first: Option<String>,
    lines: SharedLines,
}

impl Chat {
    /// A chat that goes on in `session`, starting with `first` when the command line gave one.
    pub fn new(
        sessions: Sessions,
        session: Session,
        model: String,
        first: Option<String>,
        lines: SharedLines,
    ) -> Self {
        eprintln!("· session {} - {HELP}", session.id);
        Self {
            sessions,
            session,
            model,
            first,
            lines,
        }
    }
}

/// What a typed line means.
#[derive(Debug, PartialEq, Eq)]
enum Line<'a> {
    Message(&'a str),
    Help,
    Exit,
    Nothing,
}

fn meaning(line: &str) -> Line<'_> {
    match line.trim() {
        "" => Line::Nothing,
        "/exit" | "/quit" => Line::Exit,
        "/help" => Line::Help,
        message => Line::Message(message),
    }
}

/// The next message typed; `None` when the person leaves.
fn typed(lines: &SharedLines) -> Option<String> {
    let mut lines = lines.lock().unwrap_or_else(PoisonError::into_inner);
    let mut output = std::io::stderr();
    let mut message = String::new();
    let mut leaving = false;
    loop {
        let prompt = if message.is_empty() { "> " } else { ". " };
        let line = match lines.read(prompt, &mut output) {
            Typed::Line(line) => line,
            Typed::Interrupted if message.is_empty() && leaving => return None,
            Typed::Interrupted => {
                leaving = message.is_empty();
                message.clear();
                if leaving {
                    eprintln!("· Ctrl-C again, Ctrl-D or /exit to leave");
                }
                continue;
            }
            Typed::End => return None,
        };
        leaving = false;
        if let Some(begun) = line.strip_suffix('\\') {
            message.push_str(begun);
            message.push('\n');
            continue;
        }
        message.push_str(&line);
        match meaning(&message) {
            Line::Message(text) => {
                let text = text.to_owned();
                lines.remember(&text);
                return Some(text);
            }
            Line::Help => eprintln!("· {HELP}"),
            Line::Exit => return None,
            Line::Nothing => {}
        }
        message.clear();
    }
}

#[async_trait]
impl Dialogue for Chat {
    fn earlier(&self) -> Vec<Message> {
        self.session.messages.clone()
    }

    async fn next(&mut self) -> Option<String> {
        match self.first.take() {
            Some(first) => Some(first),
            None => {
                // A thread of its own: the runtime would wait at exit for a read it cannot end.
                let (sender, receiver) = tokio::sync::oneshot::channel();
                let lines = Arc::clone(&self.lines);
                std::thread::spawn(move || sender.send(typed(&lines)));
                receiver.await.ok().flatten()
            }
        }
    }

    fn survives_stop(&self) -> bool {
        true
    }

    fn turn_done(&mut self, messages: &[Message], problem: Option<&str>) {
        if let Some(problem) = problem {
            eprintln!("sendril: {problem}");
        }
        self.session.record(messages, &self.model);
        if let Err(error) = self.sessions.save(&self.session) {
            eprintln!("sendril: the chat is not saved: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Lines;

    #[test]
    fn a_line_is_a_message_unless_it_is_a_command() {
        assert_eq!(meaning(" hello \n"), Line::Message("hello"));
        assert_eq!(meaning("/quit\n"), Line::Exit);
        assert_eq!(meaning("\n"), Line::Nothing);
        assert_eq!(meaning("/help"), Line::Help);
        assert_eq!(
            meaning("/etc is a folder"),
            Line::Message("/etc is a folder")
        );
    }

    /// Lines given in order, as a person would type them.
    struct Script(std::collections::VecDeque<Typed>);

    impl Lines for Script {
        fn read(&mut self, _prompt: &str, _output: &mut dyn std::io::Write) -> Typed {
            self.0.pop_front().unwrap_or(Typed::End)
        }
    }

    fn script(lines: Vec<Typed>) -> SharedLines {
        Arc::new(std::sync::Mutex::new(Box::new(Script(lines.into()))))
    }

    fn line(text: &str) -> Typed {
        Typed::Line(text.to_owned())
    }

    #[test]
    fn a_backslash_at_the_end_of_a_line_goes_on_in_the_next() {
        let lines = script(vec![line("first \\"), line("second"), line("third")]);
        assert_eq!(typed(&lines).as_deref(), Some("first \nsecond"));
        assert_eq!(typed(&lines).as_deref(), Some("third"));
        assert_eq!(typed(&lines), None);
    }

    #[test]
    fn ctrl_c_drops_what_was_typed_and_twice_at_an_empty_prompt_leaves() {
        let lines = script(vec![
            line("half \\"),
            Typed::Interrupted,
            line("whole"),
            Typed::Interrupted,
            line("again"),
            Typed::Interrupted,
            Typed::Interrupted,
            line("never read"),
        ]);
        assert_eq!(typed(&lines).as_deref(), Some("whole"));
        assert_eq!(typed(&lines).as_deref(), Some("again"));
        assert_eq!(typed(&lines), None);
    }
}
