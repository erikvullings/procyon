//! What a turn can use, decided before its model is asked: which tools it is offered and can run,
//! what withholds the others, and whether those it requires (`--require`, an agent's `requires`)
//! are among them. A turn that lacks one ends with that answer rather than with a guess.

use std::collections::BTreeMap;

use sendril_agent::custom::canonical_tool;
use sendril_agent::trajectory::{TrajectoryRecorder, WithheldTool};
use sendril_agent::{
    CallFacts, Permission, PermissionRule, Policy, ToolContext, ToolRegistry, Verdict,
};

use crate::approval::Approver;
use crate::session::{RunOptions, policy_for};

/// What keeps a tool from a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The agent's or member's own limits.
    Agent,
    /// A flag that was not given.
    Flags,
    /// The permission policy.
    Policy,
    /// Something this run does not have: a search engine, a person to ask.
    Host,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Flags => "flags",
            Self::Policy => "policy",
            Self::Host => "host",
        }
    }
}

#[derive(Debug, Clone)]
struct Withheld {
    source: Source,
    reason: String,
}

impl Withheld {
    fn new(source: Source, reason: impl Into<String>) -> Self {
        Self {
            source,
            reason: reason.into(),
        }
    }
}

/// What the tools need of the program that runs them.
#[derive(Debug, Clone, Copy)]
pub struct Host {
    /// Files can be changed.
    pub changes: bool,
    /// Commands can be run.
    pub commands: bool,
    /// Web pages can be read.
    pub web: bool,
    /// The web can be searched.
    pub search: bool,
    /// Someone, or `--auto-approve`, answers approvals.
    pub answers: bool,
}

impl Host {
    /// What `ctx` holds and `approver` does.
    pub fn of(ctx: &ToolContext<'_>, approver: &dyn Approver) -> Self {
        Self {
            changes: ctx.changes.is_some(),
            commands: ctx.commands.is_some(),
            web: ctx.web.is_some(),
            search: ctx.web_search.is_some(),
            answers: answers(approver),
        }
    }

    /// Why `tool` cannot run here.
    fn lacks(&self, tool: &str) -> Option<&'static str> {
        match flag_of(tool)? {
            Flag::Web if tool == "web_search" => {
                (!self.search).then_some("no search engine is set up (--search-url)")
            }
            Flag::Web => (!self.web).then_some("this run cannot read web pages"),
            Flag::Exec => (!self.commands).then_some("this run cannot run commands"),
            Flag::Edits => (!self.changes).then_some("this run cannot change files"),
            Flag::SubAgents | Flag::Plan => None,
        }
    }
}

/// Whether approvals get an answer other than no.
pub fn answers(approver: &dyn Approver) -> bool {
    approver.interactive() || approver.automatic()
}

/// A flag of a run that brings tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flag {
    Edits,
    Exec,
    Web,
    SubAgents,
    Plan,
}

impl Flag {
    fn name(self) -> &'static str {
        match self {
            Self::Edits => "--allow-edits",
            Self::Exec => "--allow-exec",
            Self::Web => "--web",
            Self::SubAgents => "--sub-agents",
            Self::Plan => "--plan",
        }
    }

    fn given(self, options: &RunOptions) -> bool {
        match self {
            Self::Edits => options.allow_edits,
            Self::Exec => options.allow_exec,
            Self::Web => options.web,
            Self::SubAgents => options.sub_agents,
            Self::Plan => options.plan,
        }
    }

    /// Whether members and sub-agents get its tools too.
    fn reaches_members(self) -> bool {
        matches!(self, Self::Edits | Self::Exec)
    }
}

/// The tools of `sendril` that a flag brings.
const FLAGGED: [(&str, Flag); 14] = [
    ("write_file", Flag::Edits),
    ("edit_file", Flag::Edits),
    ("multi_edit", Flag::Edits),
    ("apply_patch", Flag::Edits),
    ("move_file", Flag::Edits),
    ("copy_file", Flag::Edits),
    ("delete_file", Flag::Edits),
    ("exec", Flag::Exec),
    ("process_output", Flag::Exec),
    ("process_stop", Flag::Exec),
    ("web_fetch", Flag::Web),
    ("web_search", Flag::Web),
    ("task", Flag::SubAgents),
    ("exit_plan_mode", Flag::Plan),
];

/// The flag that brings `tool`.
fn flag_of(tool: &str) -> Option<Flag> {
    FLAGGED
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, flag)| *flag)
}

/// Who a turn is for.
pub enum Who {
    /// The run itself, or an agent file it acts as.
    Run,
    /// A member or sub-agent, which gets files and commands at most.
    Member,
}

/// What decides which tools a turn has, besides the registry.
pub struct Terms<'a> {
    /// The flags of the run.
    pub options: &'a RunOptions,
    /// The policy its calls are judged by, without the limits of an agent.
    pub policy: &'a Policy,
    /// The policy once its plan is approved, when it makes one and someone can approve it.
    pub after_plan: Option<&'a Policy>,
    /// The rules that hold the turn to an agent's tools.
    pub limit: &'a [PermissionRule],
    /// What the program provides.
    pub host: Host,
    /// Whose turn it is.
    pub who: Who,
}

impl Terms<'_> {
    /// Why a tool the model is not told about is not there.
    fn absent(&self, tool: &str) -> Withheld {
        let Some(flag) = flag_of(tool) else {
            return Withheld::new(
                Source::Host,
                match tool {
                    "ask_person" => "nobody is there to ask",
                    _ => "this run does not use it",
                },
            );
        };
        let member = matches!(self.who, Who::Member);
        if !flag.given(self.options) && (!member || flag.reaches_members()) {
            Withheld::new(Source::Flags, format!("give {}", flag.name()))
        } else if member {
            Withheld::new(Source::Agent, "it is not given to this member")
        } else {
            Withheld::new(
                Source::Host,
                self.host.lacks(tool).unwrap_or("this run does not use it"),
            )
        }
    }

    /// Why no call of a tool the model is told about would run under `policy`.
    fn refused<I>(
        &self,
        registry: &ToolRegistry<I>,
        policy: &Policy,
        name: &str,
    ) -> Option<Withheld> {
        if covers_all(self.limit, Permission::Deny, name) {
            return Some(Withheld::new(
                Source::Agent,
                "the agent's own tools leave it out",
            ));
        }
        if let Some(reason) = self.host.lacks(name) {
            return Some(Withheld::new(Source::Host, reason));
        }
        // The policy sees single calls; a rule for all of them decides without one.
        if covers_all(&policy.rules, Permission::Deny, name) {
            return Some(Withheld::new(Source::Policy, "a permission rule denies it"));
        }
        let tool = registry.tool(name)?;
        let verdict = policy.decide(CallFacts {
            tool: name,
            class: tool.class(),
            effect: tool.effect(),
            subjects: &[],
            sandboxed: false,
        });
        match verdict {
            Verdict::Deny(reason) => Some(Withheld::new(Source::Policy, reason)),
            Verdict::Ask if !self.host.answers && !allows_some(&policy.rules, name) => {
                Some(Withheld::new(
                    Source::Host,
                    "nobody is there to approve it; give --auto-approve",
                ))
            }
            Verdict::Ask | Verdict::Allow => None,
        }
    }
}

/// Whether a rule with `permission` is about `tool`, whichever calls of it.
fn names_tool(rule: &PermissionRule, permission: Permission, tool: &str) -> bool {
    let any_call = PermissionRule {
        pattern: None,
        ..rule.clone()
    };
    rule.permission == permission && any_call.matches(tool, &[])
}

/// Whether one of `rules` gives `permission` to every call of `tool`.
fn covers_all(rules: &[PermissionRule], permission: Permission, tool: &str) -> bool {
    rules.iter().any(|rule| {
        let every = matches!(
            rule.pattern.as_deref().map(str::trim),
            None | Some("" | "*")
        );
        every && names_tool(rule, permission, tool)
    })
}

/// Whether `rules` let some calls of `tool` run unasked: an `ask` rule wins over `allow`.
fn allows_some(rules: &[PermissionRule], tool: &str) -> bool {
    !covers_all(rules, Permission::Ask, tool)
        && rules
            .iter()
            .any(|rule| names_tool(rule, Permission::Allow, tool))
}

/// The policy of a run once its plan is approved; `None` when it makes none or `approver` cannot
/// approve it.
pub fn policy_after_plan(
    options: &RunOptions,
    outside_tools: bool,
    approver: &dyn Approver,
) -> Option<Policy> {
    (options.plan && answers(approver)).then(|| {
        let working = RunOptions {
            plan: false,
            ..options.clone()
        };
        policy_for(&working, outside_tools)
    })
}

/// The tools of one turn.
#[derive(Debug, Clone)]
pub struct Offer {
    offered: Vec<String>,
    withheld: BTreeMap<String, Withheld>,
    /// The withheld tools it gets once its plan is approved.
    after_plan: Vec<String>,
}

impl Offer {
    /// The tools of `registry` under `terms`, and those `sendril` has that are not in it.
    pub fn of<I>(registry: &ToolRegistry<I>, terms: &Terms<'_>) -> Self {
        let mut offered = Vec::new();
        let mut withheld = BTreeMap::new();
        let mut after_plan = Vec::new();
        for name in registry.offered() {
            match terms.refused(registry, terms.policy, name) {
                Some(why) => {
                    if terms
                        .after_plan
                        .is_some_and(|policy| terms.refused(registry, policy, name).is_none())
                    {
                        after_plan.push(name.to_owned());
                    }
                    withheld.insert(name.to_owned(), why);
                }
                None => offered.push(name.to_owned()),
            }
        }
        let absent = registry
            .names()
            .chain(FLAGGED.iter().map(|(tool, _)| *tool))
            .chain(["ask_person"]);
        for name in absent {
            if !withheld.contains_key(name) && !offered.iter().any(|tool| tool == name) {
                withheld.insert(name.to_owned(), terms.absent(name));
            }
        }
        Self {
            offered,
            withheld,
            after_plan,
        }
    }

    /// `required` under the names of the tools, each once.
    fn named(&self, required: &[String]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for written in required {
            let name = canonical_tool(written);
            let name = self
                .offered
                .iter()
                .chain(self.withheld.keys())
                .find(|tool| tool.eq_ignore_ascii_case(name))
                .map_or(name, String::as_str);
            if !name.is_empty() && !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        }
        names
    }

    /// The tools of `required` the turn does not have, each with why; `None` when it has all
    /// or gets them with its plan.
    pub fn missing(&self, required: &[String]) -> Option<String> {
        let missing: Vec<String> = self
            .named(required)
            .into_iter()
            .filter(|name| !self.offered.contains(name) && !self.after_plan.contains(name))
            .map(|name| {
                let why = self
                    .withheld
                    .get(&name)
                    .map_or("this run has no such tool", |held| held.reason.as_str());
                format!("{name}: {why}")
            })
            .collect();
        (!missing.is_empty()).then(|| missing.join("; "))
    }

    /// Writes it down for the turn that starts.
    pub fn record(&self, required: &[String], recorder: &mut TrajectoryRecorder) {
        let withheld = self
            .withheld
            .iter()
            .map(|(tool, held)| WithheldTool {
                tool: tool.clone(),
                source: held.source.name().to_owned(),
                reason: held.reason.clone(),
            })
            .collect();
        recorder.tools(self.named(required), self.offered.clone(), withheld);
    }
}
