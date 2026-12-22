//! `sendril chat`: messages typed one by one, answered in one saved conversation.

use std::io::{BufRead as _, Write as _};

use async_trait::async_trait;
use sendril_agent::Message;

use crate::session::Dialogue;
use crate::sessions::{Session, Sessions};

/// What a chat understands besides messages.
const HELP: &str = "/exit or Ctrl-D ends the chat; Ctrl-C stops the running turn and ends it.";

/// The person typing, and the session their conversation is saved in.
pub struct Chat {
    sessions: Sessions,
    session: Session,
    model: String,
    first: Option<String>,
}

impl Chat {
    /// A chat that goes on in `session`, starting with `first` when the command line gave one.
    pub fn new(sessions: Sessions, session: Session, model: String, first: Option<String>) -> Self {
        eprintln!("· session {} - {HELP}", session.id);
        Self {
            sessions,
            session,
            model,
            first,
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

/// The next message typed at standard input.
fn typed() -> Option<String> {
    loop {
        eprint!("\n> ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line).ok()? == 0 {
            return None;
        }
        match meaning(&line) {
            Line::Message(message) => return Some(message.to_owned()),
            Line::Help => eprintln!("· {HELP}"),
            Line::Exit => return None,
            Line::Nothing => {}
        }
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
                std::thread::spawn(move || sender.send(typed()));
                receiver.await.ok().flatten()
            }
        }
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
}
