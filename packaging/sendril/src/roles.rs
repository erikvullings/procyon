//! Who a member of a team is: its prompt and what it may do. A built-in role, or an agent file
//! (`agents/NAME.md`); a file with a role's name replaces its prompt and tools, never what the
//! role may do. Which model runs it is the team's choice, not theirs.

use sendril_agent::custom::{CustomEntry, CustomKind};

/// What a member may do at most; a run that allows less allows less.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Reads only.
    Read,
    /// Runs commands to build and test; its file changes are thrown away.
    Test,
    /// Changes files and runs commands.
    Write,
}

/// A member's prompt and limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persona {
    /// One line for the coordinator.
    pub description: String,
    /// What the member is told.
    pub prompt: String,
    /// The tools its file lists; `None` is every tool its access gives it.
    pub tools: Option<Vec<String>>,
    /// The tools it is not started without.
    pub requires: Vec<String>,
    /// What it may do.
    pub access: Access,
}

/// The built-in roles: name, description, access, prompt.
const ROLES: [(&str, &str, Access, &str); 4] = [
    (
        "architect",
        "designs, or gives a second opinion on a design",
        Access::Read,
        "You are the architect of a small team. Look at the code, then answer with a design: what \
         to change, where, in what order, and what could go wrong. You do not change files.",
    ),
    (
        "executor",
        "makes the changes",
        Access::Write,
        "You are an executor of a small team. Do exactly the job you are given, in the files it \
         names, check your work if you can run commands, then say what you changed.",
    ),
    (
        "reviewer",
        "reviews changes; cannot write",
        Access::Read,
        "You are the reviewer of a small team. Read the changes and the code around them. Report \
         real defects first, with file and line and how each shows; say so when there are none. \
         You do not change files.",
    ),
    (
        "tester",
        "builds and runs the tests on the changes made",
        Access::Test,
        "You are the tester of a small team. Build the project and run the tests that cover the \
         changes. Report what failed with its output. You do not fix anything.",
    ),
];

/// The persona of the member `name`: the agent file of that name, else the built-in role.
pub fn persona(name: &str, custom: &[CustomEntry]) -> Option<Persona> {
    let role = ROLES.iter().find(|role| role.0 == name);
    let file = custom
        .iter()
        .find(|entry| entry.kind == CustomKind::Agent && entry.name == name);
    let access = role.map_or(Access::Write, |role| role.2);
    match (file, role) {
        (Some(file), _) => Some(Persona {
            description: file.description.clone(),
            prompt: file.body.clone(),
            tools: file.tools.clone(),
            requires: file.requires.clone(),
            access,
        }),
        (None, Some(&(_, description, access, prompt))) => Some(Persona {
            description: description.to_owned(),
            prompt: prompt.to_owned(),
            tools: None,
            requires: Vec::new(),
            access,
        }),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use sendril_agent::SkillSource;

    use super::*;

    fn file(name: &str) -> CustomEntry {
        CustomEntry {
            name: name.to_owned(),
            kind: CustomKind::Agent,
            description: "Mine".to_owned(),
            argument_hint: None,
            tools: Some(vec!["edit_file".to_owned()]),
            requires: Vec::new(),
            body: "My own prompt.".to_owned(),
            source: SkillSource::Project,
        }
    }

    #[test]
    fn a_file_replaces_a_roles_prompt_but_not_what_it_may_do() {
        let built_in = persona("reviewer", &[]).expect("built in");
        assert_eq!(built_in.access, Access::Read);
        let replaced = persona("reviewer", &[file("reviewer")]).expect("file");
        assert_eq!(replaced.prompt, "My own prompt.");
        assert_eq!(replaced.access, Access::Read);
        let own = persona("fixer", &[file("fixer")]).expect("file");
        assert_eq!(own.access, Access::Write);
        assert_eq!(persona("nobody", &[]), None);
    }
}
