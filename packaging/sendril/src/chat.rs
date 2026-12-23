//! `sendril chat`: messages typed one by one, answered in one saved conversation.

use std::sync::{Arc, PoisonError};

use async_trait::async_trait;
use sendril_agent::Message;
use sendril_agent::custom::{CustomEntry, CustomKind, command_prompt};

use crate::input::{SharedLines, Typed};
use crate::session::{Dialogue, Input};
use crate::sessions::{Session, Sessions};

/// The person typing, and the session their conversation is saved in.
pub struct Chat {
    sessions: Sessions,
    session: Session,
    model: String,
    first: Option<String>,
    lines: SharedLines,
    catalogue: Catalogue,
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
        eprintln!("· session {} - /help lists the commands", session.id);
        Self {
            sessions,
            session,
            model,
            first,
            lines,
            catalogue: Catalogue::default(),
        }
    }
}

/// The commands every chat has.
const BUILTINS: [(&str, &str); 6] = [
    ("/help", "show this"),
    ("/clear", "start a new chat"),
    ("/compact", "summarise the earlier messages now"),
    ("/model", "show the model, or switch: /model NAME"),
    ("/exit", "leave (or Ctrl-D)"),
    ("/quit", "leave"),
];

/// Longest description shown by `/help`, in characters.
const DESCRIPTION_CHARS: usize = 70;

/// A skill the person can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillName {
    /// Its name.
    pub name: String,
    /// When to use it.
    pub description: String,
}

/// What `/name` can stand for in this workspace.
#[derive(Debug, Clone, Default)]
pub struct Catalogue {
    /// Commands (`commands/<name>.md`) and agents (`agents/<name>.md`), the first of a name
    /// winning.
    pub custom: Vec<CustomEntry>,
    /// Skills from `skills/<name>/SKILL.md`.
    pub skills: Vec<SkillName>,
}

impl Catalogue {
    /// Every word Tab completes.
    fn words(&self) -> Vec<String> {
        let custom = self.custom.iter().map(|entry| &entry.name);
        let mut words: Vec<String> = BUILTINS
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .chain(
                custom
                    .chain(self.skills.iter().map(|skill| &skill.name))
                    .map(|name| format!("/{name}")),
            )
            .collect();
        words.sort();
        words.dedup();
        words
    }

    /// What `/help` prints.
    fn help(&self) -> String {
        let entry = |name: &str, description: &str| {
            let first: String = description
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(DESCRIPTION_CHARS)
                .collect();
            format!("  {name}  {first}")
        };
        let mut lines: Vec<String> = BUILTINS
            .iter()
            .filter(|(name, _)| *name != "/quit")
            .map(|(name, description)| entry(name, description))
            .collect();
        for (kind, title) in [
            (CustomKind::Command, "Your commands:"),
            (CustomKind::Agent, "Agents:"),
        ] {
            let mut of_kind = self
                .custom
                .iter()
                .filter(|found| found.kind == kind)
                .peekable();
            if of_kind.peek().is_some() {
                lines.push(title.to_owned());
                lines.extend(
                    of_kind.map(|found| entry(&format!("/{}", found.name), &found.description)),
                );
            }
        }
        if !self.skills.is_empty() {
            lines.push("Skills:".to_owned());
            lines.extend(
                self.skills
                    .iter()
                    .map(|skill| entry(&format!("/{}", skill.name), &skill.description)),
            );
        }
        lines.push(
            "Ctrl-C stops the running turn; a line ending in \\ goes on in the next.".to_owned(),
        );
        lines.join("\n")
    }
}

/// What a typed line means.
#[derive(Debug, PartialEq, Eq)]
enum Meaning {
    /// Something for the run to do.
    Input(Input),
    /// Something to tell the person.
    Say(String),
    Exit,
    Nothing,
}

fn meaning(line: &str, catalogue: &Catalogue, model: &str) -> Meaning {
    let line = line.trim();
    if line.is_empty() {
        return Meaning::Nothing;
    }
    let message = |text: String| Meaning::Input(Input::Message(text));
    let Some(command) = line.strip_prefix('/') else {
        return message(line.to_owned());
    };
    let (name, arguments) = command
        .split_once(char::is_whitespace)
        .map_or((command, ""), |(name, rest)| (name, rest.trim()));
    match name {
        "exit" | "quit" => Meaning::Exit,
        "help" => Meaning::Say(catalogue.help()),
        "clear" => Meaning::Input(Input::Clear),
        "compact" => Meaning::Input(Input::Compact),
        "model" if arguments.is_empty() => Meaning::Say(format!("model: {model}")),
        "model" => Meaning::Input(Input::Model(arguments.to_owned())),
        // A path, not a command.
        _ if name.contains(['/', '.']) => message(line.to_owned()),
        _ => {
            if let Some(found) = catalogue.custom.iter().find(|entry| entry.name == name) {
                match found.kind {
                    CustomKind::Command => message(command_prompt(found, arguments)),
                    CustomKind::Agent => Meaning::Input(Input::Agent {
                        name: name.to_owned(),
                        arguments: arguments.to_owned(),
                    }),
                }
            } else if catalogue.skills.iter().any(|skill| skill.name == name) {
                Meaning::Input(Input::Skill {
                    name: name.to_owned(),
                    arguments: arguments.to_owned(),
                })
            } else {
                Meaning::Say(format!("no command /{name}; /help lists them"))
            }
        }
    }
}

/// The next line typed, continuations joined; `None` when the person leaves.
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
        if !message.trim().is_empty() {
            lines.remember(&message);
            return Some(message);
        }
        message.clear();
    }
}

#[async_trait]
impl Dialogue for Chat {
    fn earlier(&self) -> Vec<Message> {
        self.session.messages.clone()
    }

    async fn next(&mut self) -> Option<Input> {
        loop {
            let line = match self.first.take() {
                Some(first) => first,
                None => {
                    // A thread of its own: the runtime would wait at exit for a read it cannot
                    // end.
                    let (sender, receiver) = tokio::sync::oneshot::channel();
                    let lines = Arc::clone(&self.lines);
                    std::thread::spawn(move || sender.send(typed(&lines)));
                    receiver.await.ok().flatten()?
                }
            };
            match meaning(&line, &self.catalogue, &self.model) {
                Meaning::Input(input) => {
                    match &input {
                        Input::Clear => {
                            let workspace = self.session.workspace.clone();
                            self.session = Session::new(&workspace, &self.model);
                            eprintln!("· new session {}", self.session.id);
                        }
                        Input::Model(name) => self.model.clone_from(name),
                        Input::Message(_)
                        | Input::Agent { .. }
                        | Input::Skill { .. }
                        | Input::Compact => {}
                    }
                    return Some(input);
                }
                Meaning::Say(text) => eprintln!("· {text}"),
                Meaning::Exit => return None,
                Meaning::Nothing => {}
            }
        }
    }

    fn offer(&mut self, catalogue: Catalogue) {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .complete_with(catalogue.words());
        self.catalogue = catalogue;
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
    use sendril_agent::SkillSource;
    use sendril_agent::custom::CustomKind;

    use super::*;
    use crate::input::Lines;

    fn catalogue() -> Catalogue {
        Catalogue {
            custom: vec![
                CustomEntry {
                    name: "fix".to_owned(),
                    kind: CustomKind::Command,
                    description: "Fix an issue".to_owned(),
                    argument_hint: None,
                    tools: Vec::new(),
                    body: "Fix issue $1.".to_owned(),
                    source: SkillSource::Project,
                },
                CustomEntry {
                    name: "reviewer".to_owned(),
                    kind: CustomKind::Agent,
                    description: "Reviews".to_owned(),
                    argument_hint: None,
                    tools: Vec::new(),
                    body: "Review.".to_owned(),
                    source: SkillSource::Project,
                },
            ],
            skills: vec![SkillName {
                name: "tdd".to_owned(),
                description: "Test first".to_owned(),
            }],
        }
    }

    fn said(line: &str) -> Meaning {
        meaning(line, &catalogue(), "m")
    }

    fn sent(text: &str) -> Meaning {
        Meaning::Input(Input::Message(text.to_owned()))
    }

    #[test]
    fn a_line_is_a_message_unless_it_is_a_command() {
        assert_eq!(said(" hello \n"), sent("hello"));
        assert_eq!(said("/quit"), Meaning::Exit);
        assert_eq!(said("\n"), Meaning::Nothing);
        assert_eq!(
            said("/reviewer the diff"),
            Meaning::Input(Input::Agent {
                name: "reviewer".to_owned(),
                arguments: "the diff".to_owned()
            })
        );
        assert_eq!(said("/etc/hosts is a file"), sent("/etc/hosts is a file"));
        assert_eq!(said("/clear"), Meaning::Input(Input::Clear));
        assert_eq!(said("/compact"), Meaning::Input(Input::Compact));
        assert_eq!(said("/model"), Meaning::Say("model: m".to_owned()));
        assert_eq!(
            said("/model  big"),
            Meaning::Input(Input::Model("big".to_owned()))
        );
        assert_eq!(
            said("/nothing"),
            Meaning::Say("no command /nothing; /help lists them".to_owned())
        );
    }

    #[test]
    fn a_custom_command_is_expanded_and_a_skill_is_named_to_the_model() {
        assert_eq!(
            said("/fix 12"),
            sent("The person ran the command `/fix`; carry it out:\nFix issue 12.")
        );
        assert_eq!(
            said("/tdd the parser"),
            Meaning::Input(Input::Skill {
                name: "tdd".to_owned(),
                arguments: "the parser".to_owned(),
            })
        );
        let Meaning::Say(help) = said("/help") else {
            panic!("help");
        };
        for name in ["/model", "/fix  Fix an issue", "/tdd  Test first"] {
            assert!(help.contains(name), "{help}");
        }
        for word in ["/compact", "/fix", "/tdd"] {
            assert!(catalogue().words().contains(&word.to_owned()));
        }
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
