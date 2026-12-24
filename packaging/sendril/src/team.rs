//! Teams: who takes part, and on which model and machine each of them runs. They come from the
//! person's config only; nothing in the workspace can add an endpoint or pick one.

use std::collections::BTreeMap;

use sendril_agent::ToolCalling;
use sendril_llm::{LlmProbeRequest, LlmProbeTransport};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::config::{self, ConfigFile, Environment, ModelFlags};
use crate::endpoint;
use crate::error::ConfigError;
use crate::limit::Server;

/// Calls at once per machine when the config does not say.
pub const CALLS_PER_MACHINE: usize = 1;

/// One place a member can run: a profile of the config, resolved.
#[derive(Debug, Clone)]
pub struct Seat {
    /// The profile's name.
    pub profile: String,
    /// The endpoint and model.
    pub request: LlmProbeRequest,
    /// How the endpoint calls tools.
    pub calling: ToolCalling,
    /// The context window in tokens the config gives, else the endpoint is asked.
    pub context_window: Option<u64>,
    /// The variable that holds its key, which commands are not given.
    pub api_key_env: Option<String>,
    /// The file that holds its key, which commands cannot read.
    pub api_key_file: Option<std::path::PathBuf>,
}

impl Seat {
    /// What a saved session and `team show` say about it: no key.
    fn record(&self) -> SeatRecord {
        SeatRecord {
            profile: self.profile.clone(),
            model: self.request.model.clone(),
            endpoint: public_url(&self.request.url),
            protocol: format!("{:?}", self.request.protocol),
            native_tools: self.calling == ToolCalling::Native,
            context_window: self.context_window,
        }
    }
}

/// `url` without its query and any user and password.
pub fn public_url(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = authority.rsplit('@').next().unwrap_or_default();
            format!("{scheme}://{host}{path}")
        }
        None => url.to_owned(),
    }
}

/// A team with every profile resolved.
#[derive(Debug, Clone)]
pub struct Team {
    /// Its name.
    pub name: String,
    /// Where the coordinator's profile runs.
    pub lead: Seat,
    /// Its members and the places each may run, never empty.
    pub members: BTreeMap<String, Vec<Seat>>,
    /// Calls at once per machine.
    pub calls_per_machine: usize,
    /// What the config's endpoints say about their machines.
    pub servers: Vec<Server>,
}

impl Team {
    /// The team as it is saved and shown: no keys.
    pub fn record(&self) -> TeamRecord {
        TeamRecord {
            name: self.name.clone(),
            lead: self.lead.record(),
            members: self
                .members
                .iter()
                .map(|(name, seats)| (name.clone(), seats.iter().map(Seat::record).collect()))
                .collect(),
        }
    }
}

/// A [`Seat`] without what is secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRecord {
    /// The profile.
    pub profile: String,
    /// The model.
    pub model: String,
    /// The address it is asked at.
    pub endpoint: String,
    /// The wire protocol.
    #[serde(default)]
    pub protocol: String,
    /// Native tool calls rather than the text protocol.
    #[serde(default)]
    pub native_tools: bool,
    /// The context window the config gives.
    #[serde(default)]
    pub context_window: Option<u64>,
}

/// A team as resolved, as a session keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamRecord {
    /// Its name.
    pub name: String,
    /// The coordinator.
    pub lead: SeatRecord,
    /// The members.
    pub members: BTreeMap<String, Vec<SeatRecord>>,
}

impl TeamRecord {
    /// One line per member and place: member, profile, model, endpoint.
    pub fn lines(&self) -> Vec<String> {
        let line = |member: &str, seat: &SeatRecord| {
            format!(
                "{member}  {}  {}  {}",
                seat.profile, seat.model, seat.endpoint
            )
        };
        std::iter::once(line("lead", &self.lead))
            .chain(
                self.members
                    .iter()
                    .flat_map(|(name, seats)| seats.iter().map(move |seat| line(name, seat))),
            )
            .collect()
    }
}

/// Nothing from the environment picks a member's endpoint or model.
struct NoEnv;

impl Environment for NoEnv {
    fn get(&self, _: &str) -> Option<String> {
        None
    }
}

/// The seat a profile stands for: the profile over the file's defaults, the key from `env`.
fn seat(file: &ConfigFile, profile: &str, env: &dyn Environment) -> Result<Seat, ConfigError> {
    let flags = ModelFlags {
        profile: Some(profile.to_owned()),
        ..ModelFlags::default()
    };
    let settings = config::resolve(&flags, &NoEnv, file)?;
    let key = config::api_key(&settings, env)?;
    Ok(Seat {
        profile: profile.to_owned(),
        request: endpoint::request(&settings, key.as_deref())?,
        calling: if settings.native_tools {
            ToolCalling::Native
        } else {
            ToolCalling::Text
        },
        context_window: settings.context_window,
        api_key_env: settings.api_key_env,
        api_key_file: settings
            .api_key_file
            .as_deref()
            .map(|written| config::key_path(written, env))
            .transpose()?,
    })
}

/// The team called `name`, refused when a profile it names cannot be used.
pub fn resolve(file: &ConfigFile, name: &str, env: &dyn Environment) -> Result<Team, ConfigError> {
    let table = config::team_table(file, name)?;
    let refused = |reason: String| ConfigError::Team {
        team: name.to_owned(),
        reason,
    };
    let resolved = |member: &str, profile: &str| {
        seat(file, profile, env)
            .map_err(|error| refused(format!("{member}, profile {profile}: {error}")))
    };
    let mut members = BTreeMap::new();
    for (member, profiles) in &table.members {
        if member == "lead" {
            return Err(refused("`lead` is not a member's name".to_owned()));
        }
        if profiles.names().is_empty() {
            return Err(refused(format!("{member} has no profile")));
        }
        let mut names: Vec<String> = Vec::new();
        for written in profiles.names() {
            let matches = config::team_profiles(file, written);
            if matches.is_empty() {
                return Err(refused(format!("{member}: no profile matches {written:?}")));
            }
            for name in matches {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let seats = names
            .iter()
            .map(|profile| resolved(member, profile))
            .collect::<Result<Vec<_>, _>>()?;
        members.insert(member.clone(), seats);
    }
    Ok(Team {
        name: name.to_owned(),
        lead: resolved("lead", &config::lead_profile(file, name)?)?,
        members,
        calls_per_machine: file.calls_per_machine.unwrap_or(CALLS_PER_MACHINE).max(1),
        servers: file
            .endpoints
            .iter()
            .map(|endpoint| Server {
                url: endpoint.base_url.clone(),
                machine: endpoint.machine.clone(),
                calls: endpoint.calls_per_machine,
            })
            .collect(),
    })
}

/// One line per member and place of `team`, saying whether its endpoint answers and serves the
/// model; `false` when one does not.
pub async fn check(team: &Team, transport: &dyn LlmProbeTransport) -> (Vec<String>, bool) {
    let cancellation = CancellationToken::new();
    let seats = std::iter::once(("lead", &team.lead)).chain(
        team.members
            .iter()
            .flat_map(|(name, seats)| seats.iter().map(move |seat| (name.as_str(), seat))),
    );
    let mut lines = Vec::new();
    let mut all = true;
    for (member, seat) in seats {
        let model = &seat.request.model;
        let (state, good) = match transport
            .discover_models(&seat.request, &cancellation)
            .await
        {
            Ok(Some(models)) if models.contains(model) => ("ok".to_owned(), true),
            Ok(Some(_)) => (format!("does not serve {model}"), false),
            Ok(None) => ("answers, but has no model list to check".to_owned(), true),
            Err(error) => (format!("does not answer ({error})"), false),
        };
        all &= good;
        lines.push(format!("{member}  {}  {state}", seat.profile));
    }
    (lines, all)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    struct Keys;

    impl Environment for Keys {
        fn get(&self, name: &str) -> Option<String> {
            match name {
                "KEY" => Some("secret".to_owned()),
                // Nothing of the environment may pick a member's model.
                config::vars::MODEL => Some("from-env".to_owned()),
                _ => None,
            }
        }
    }

    const FILE: &str = r#"
        [teams.balanced]
        lead = "a/glm"
        [teams.balanced.members]
        reviewer = "b/qwen"
        executor = ["a/glm", "b/qwen"]
        [teams.broken]
        lead = "a/glm"
        [teams.broken.members]
        tester = "half"
        [profiles."a/glm"]
        base_url = "http://spark1:8000/v1"
        model = "glm"
        [profiles."b/qwen"]
        base_url = "http://127.0.0.1:8001/v1"
        model = "qwen"
        api_key_env = "KEY"
        native_tools = true
        [profiles.half]
        model = "m"
    "#;

    fn file() -> ConfigFile {
        ConfigFile::parse(FILE, Path::new("c.toml")).expect("valid")
    }

    #[test]
    fn a_team_resolves_each_member_to_its_profiles() {
        let team = resolve(&file(), "balanced", &Keys).expect("team");
        assert_eq!(team.lead.request.model, "glm");
        let executor = &team.members["executor"];
        assert_eq!(executor.len(), 2);
        assert_eq!(executor[1].calling, ToolCalling::Native);
        assert_eq!(team.members["reviewer"][0].request.model, "qwen");
        assert_eq!(team.calls_per_machine, 1);
        let record = team.record();
        let text = format!("{record:?}");
        assert!(!text.contains("secret"), "{text}");
        assert_eq!(
            record.lines()[0],
            "lead  a/glm  glm  http://spark1:8000/v1/chat/completions"
        );
    }

    #[test]
    fn a_profile_without_an_endpoint_refuses_the_team_and_says_which() {
        let error = resolve(&file(), "broken", &Keys).unwrap_err().to_string();
        assert!(
            error.starts_with("team broken: tester, profile half: no endpoint"),
            "{error}"
        );
        assert!(matches!(
            resolve(&file(), "none", &Keys),
            Err(ConfigError::UnknownTeam { .. })
        ));
    }

    #[tokio::test]
    async fn check_says_of_each_place_whether_it_serves_its_model() {
        use crate::testing::{Asked, Playback};
        let team = resolve(&file(), "balanced", &Keys).expect("team");
        let (lines, all) = check(&team, &Playback::new(Vec::new(), Asked::default())).await;
        assert!(all);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("lead  a/glm  answers"), "{lines:?}");
    }

    #[test]
    fn a_url_is_shown_without_what_is_secret_in_it() {
        assert_eq!(
            public_url("https://me:pw@host:1/v1?key=k"),
            "https://host:1/v1"
        );
    }

    #[test]
    fn a_pattern_stands_for_the_profiles_it_matches() {
        let profile = |name: &str| {
            format!("[profiles.\"{name}\"]\nbase_url = \"http://127.0.0.1:1/v1\"\nmodel = \"m\"\n")
        };
        let text = format!(
            "{}{}{}[teams.t]\nlead = \"big/*\"\n[teams.t.members]\n\
             executor = [\"spark-*/small\", \"spark-0/*\"]\n",
            profile("big/model"),
            profile("spark-0/small"),
            profile("spark-2/small"),
        );
        let file = ConfigFile::parse(&text, Path::new("c.toml")).expect("a valid file");
        let env = NoEnv;
        let team = resolve(&file, "t", &env).expect("a team");
        assert_eq!(team.lead.profile, "big/model");
        let executors: Vec<&str> = team.members["executor"]
            .iter()
            .map(|seat| seat.profile.as_str())
            .collect();
        assert_eq!(executors, ["spark-0/small", "spark-2/small"]);

        for broken in [
            text.replace("big/*", "spark-*"),
            text.replace("spark-0/*", "gone/*"),
        ] {
            let file = ConfigFile::parse(&broken, Path::new("c.toml")).expect("a valid file");
            assert!(resolve(&file, "t", &env).is_err(), "{broken}");
        }
    }
}
