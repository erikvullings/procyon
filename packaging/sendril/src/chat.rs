//! `sendril chat`: messages typed one by one, answered in one saved conversation.

use std::io::IsTerminal as _;
use std::sync::{Arc, PoisonError};

use async_trait::async_trait;
use sendril_agent::Message;
use sendril_agent::custom::{CustomEntry, CustomKind, command_prompt};

use crate::approval::Approver;
use crate::background::Background;
use crate::input::{SharedLines, Typed};
use crate::session::{Dialogue, Input};
use crate::sessions::{Saved, Session, Sessions};
use crate::steer::{Listening, Live};
use crate::team::TeamRecord;

/// The person typing, and the session their conversation is saved in.
pub struct Chat {
    sessions: Sessions,
    session: Session,
    model: String,
    first: Option<String>,
    lines: SharedLines,
    catalogue: Catalogue,
    /// The teams of the config, by name.
    teams: Vec<String>,
    /// The team asked for with `/team NAME`.
    switch: Option<String>,
    /// What is typed while a turn runs.
    live: Arc<Live>,
    listening: Option<Listening>,
    /// Who answers what background tasks ask.
    tasks: Option<(Arc<Background>, Arc<dyn Approver>)>,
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
            teams: Vec::new(),
            switch: None,
            live: Arc::default(),
            listening: None,
            tasks: None,
        }
    }

    /// Readies the chat for a run with these: the first, or the one after `/team NAME`.
    pub fn run_with(
        &mut self,
        model: String,
        team: Option<TeamRecord>,
        teams: Vec<String>,
        background: Arc<Background>,
        approver: Arc<dyn Approver>,
    ) {
        match (&self.session.team, &team) {
            (Some(saved), Some(now)) if saved.name == now.name && saved != now => eprintln!(
                "· the team {} has changed in the config since this chat was saved",
                now.name
            ),
            // A switch is asked for, so it needs no word.
            (Some(saved), None) => eprintln!(
                "· this chat was held with the team {}; it goes on without one (--team {0})",
                saved.name
            ),
            _ => {}
        }
        self.session.team = team;
        self.model = model;
        self.teams = teams;
        self.tasks = Some((background, approver));
    }

    /// The team the person asked to switch to.
    pub fn take_switch(&mut self) -> Option<String> {
        self.switch.take()
    }

    /// `/team`: what the team is, or that another was asked for (`true`).
    fn team(&mut self, name: &str) -> bool {
        if name.is_empty() {
            match &self.session.team {
                Some(team) => {
                    eprintln!("· team {}:", team.name);
                    for line in team.lines() {
                        eprintln!("·   {line}");
                    }
                }
                None => eprintln!("· no team; /team NAME takes one of the config"),
            }
        }
        if !name.is_empty() && self.teams.iter().any(|team| team == name) {
            self.switch = Some(name.to_owned());
            return true;
        }
        if !self.teams.is_empty() {
            eprintln!("· teams: {}", self.teams.join(", "));
        }
        false
    }

    /// `/tasks`: the running ones, or `stop N`.
    fn show_tasks(&self, arguments: &str) {
        let Some((background, _)) = &self.tasks else {
            return;
        };
        match arguments
            .strip_prefix("stop ")
            .map(|id| id.trim().parse::<usize>())
        {
            Some(Ok(id)) if background.stop(id) => eprintln!("· stopping task {id}"),
            Some(_) => eprintln!("· no such task; /tasks lists them"),
            None => {
                let running = background.list();
                if running.is_empty() {
                    eprintln!("· no tasks are running");
                }
                for line in running {
                    eprintln!("· task {line}");
                }
            }
        }
    }

    /// The next line, with what background tasks ask put to the person first.
    async fn line(&mut self) -> Option<String> {
        if let Some((background, approver)) = &self.tasks {
            while let Some(ask) = background.queued_question().await {
                Background::answer(ask, &**approver).await;
            }
            let printer = self
                .lines
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .printer();
            background.at_prompt(printer);
        }
        // A thread of its own: the runtime would wait at exit for a read it cannot end.
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let lines = Arc::clone(&self.lines);
        std::thread::spawn(move || sender.send(typed(&lines)));
        let line = receiver.await.ok().flatten();
        if let Some((background, _)) = &self.tasks {
            background.at_prompt(None);
        }
        line
    }
}

/// The commands every chat has.
const BUILTINS: [(&str, &str); 8] = [
    ("/help", "show this"),
    ("/clear", "start a new chat"),
    ("/compact", "summarise the earlier messages now"),
    ("/model", "show the model, or switch: /model NAME"),
    ("/team", "show the team, or switch: /team NAME"),
    ("/tasks", "list background tasks, or end one: /tasks stop N"),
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
        lines.push("@part then Tab puts in the path of a file.".to_owned());
        lines.push(
            "While a turn runs, type a note and Enter: the model gets it at its next step."
                .to_owned(),
        );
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
    /// `/team`, with what follows it.
    Team(String),
    /// `/tasks`, with what follows it.
    Tasks(String),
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
        "team" => Meaning::Team(arguments.to_owned()),
        "tasks" => Meaning::Tasks(arguments.to_owned()),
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
    // A note begun at the bar and not entered goes on here.
    lines.prefill(crate::notebar::take_unsent());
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
        } else {
            message.clear();
        }
        return Some(message);
    }
}

#[async_trait]
impl Dialogue for Chat {
    fn earlier(&self) -> Vec<Message> {
        self.session.messages.clone()
    }

    async fn next(&mut self) -> Option<Input> {
        self.listening = None;
        if let Some(line) = self.live.left_over() {
            eprintln!("· taking what you typed meanwhile: {line}");
            self.first = Some(line);
        }
        loop {
            // An empty line is read too: it is how a waiting approval is answered.
            let line = match self.first.take() {
                Some(first) => first,
                None => self.line().await?,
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
                    if std::io::stdin().is_terminal() {
                        self.listening = Some(Listening::start(
                            Arc::clone(&self.lines),
                            Arc::clone(&self.live),
                        ));
                    }
                    return Some(input);
                }
                Meaning::Say(text) => eprintln!("· {text}"),
                Meaning::Team(name) => {
                    if self.team(&name) {
                        return None;
                    }
                }
                Meaning::Tasks(arguments) => self.show_tasks(&arguments),
                Meaning::Exit => return None,
                Meaning::Nothing => {}
            }
        }
    }

    fn offer(&mut self, catalogue: Catalogue) {
        {
            let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
            lines.complete_with(catalogue.words());
            lines.complete_files(self.session.workspace.clone());
        }
        self.catalogue = catalogue;
    }

    fn survives_stop(&self) -> bool {
        true
    }

    fn live(&self) -> Arc<Live> {
        Arc::clone(&self.live)
    }

    fn turn_done(&mut self, messages: &[Message], problem: Option<&str>) {
        self.listening = None;
        if let Some(problem) = problem {
            eprintln!("sendril: {problem}");
        }
        self.session.record(messages, &self.model);
        match self.sessions.save(&mut self.session) {
            Ok(Saved::Here) => {}
            Ok(Saved::Apart) => eprintln!(
                "· another chat goes on with this session, so this one is now session {}",
                self.session.id
            ),
            Err(error) => eprintln!("sendril: the chat is not saved: {error}"),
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
                    tools: None,
                    requires: Vec::new(),
                    body: "Fix issue $1.".to_owned(),
                    source: SkillSource::Project,
                },
                CustomEntry {
                    name: "reviewer".to_owned(),
                    kind: CustomKind::Agent,
                    description: "Reviews".to_owned(),
                    argument_hint: None,
                    tools: None,
                    requires: Vec::new(),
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

    #[test]
    fn team_and_tasks_are_commands_of_the_chat() {
        assert_eq!(said("/team"), Meaning::Team(String::new()));
        assert_eq!(said("/team fast"), Meaning::Team("fast".to_owned()));
        assert_eq!(said("/tasks stop 2"), Meaning::Tasks("stop 2".to_owned()));
        let Meaning::Say(help) = said("/help") else {
            panic!("help");
        };
        assert!(help.contains("/tasks"), "{help}");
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
