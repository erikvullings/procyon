//! What a run works with, made once before its first turn: the tools, the prompt, the team and the
//! model.

use super::*;

/// Everything the turns of a run share and do not change.
pub(super) struct Desk<'o, T: LlmProbeTransport> {
    pub(super) options: &'o RunOptions,
    pub(super) approver: Arc<dyn Approver>,
    pub(super) console: Arc<dyn Console>,
    pub(super) stop: Stop,
    pub(super) background: Option<Arc<Background>>,
    pub(super) live: Arc<Live>,
    pub(super) registry: ToolRegistry<Question>,
    /// Whether the tools of other programs are offered.
    pub(super) outside: bool,
    pub(super) skills: SkillCatalogue,
    /// The commands and agents of the workspace.
    pub(super) custom: Vec<CustomEntry>,
    pub(super) crew: Option<Arc<Crew<Limited<T>>>>,
    /// Whether the run leads a team.
    pub(super) leads: bool,
    pub(super) board: Arc<PlanBoard>,
    pub(super) endpoint: Endpoint,
    pub(super) window: ContextWindow,
    /// What every model call carries besides the conversation.
    fixed_bytes: usize,
    pub(super) commands: LocalCommands,
    files: LocalFiles,
    changes: LocalChanges,
    gate: ApprovalGate,
    web: Option<Arc<dyn WebAccess>>,
    search: Option<Arc<dyn WebSearch>>,
}

impl<T: LlmProbeTransport> Desk<'_, T> {
    /// What the tools work with.
    pub(super) fn context(&self) -> ToolContext<'_> {
        ToolContext {
            files: Some(&self.files),
            changes: self
                .options
                .allow_edits
                .then_some(&self.changes as &dyn sendril_agent::FileChanges),
            commands: self
                .options
                .allow_exec
                .then_some(&self.commands as &dyn sendril_agent::CommandRunner),
            permission_gate: Some(&self.gate),
            source_gate: Some(&self.gate),
            plan: Some(&self.board),
            web: self.web.as_deref(),
            web_search: self.search.as_deref(),
            ..ToolContext::new(&self.skills)
        }
    }

    /// The policy of a turn.
    pub(super) fn policy(&self) -> Policy {
        policy_for(self.options, self.outside)
    }

    /// What a conversation may take of `window`.
    pub(super) fn room(&self, window: &ContextWindow) -> Room {
        room_in(window, self.fixed_bytes)
    }
}

fn room_in(window: &ContextWindow, fixed_bytes: usize) -> Room {
    Room {
        conversation_bytes: window.conversation_budget(fixed_bytes),
        side_input_bytes: window.side_input_bytes(),
    }
}

/// The keys no command may see, those of the team's members too.
fn keys_of(options: &RunOptions, team: Option<&Team>) -> Keys {
    let seats = || team.iter().flat_map(|team| team.members.values().flatten());
    let mut keys = Keys {
        envs: options.api_key_envs.clone(),
        files: options.api_key_files.clone(),
    };
    keys.envs
        .extend(seats().filter_map(|seat| seat.api_key_env.clone()));
    keys.files
        .extend(seats().filter_map(|seat| seat.api_key_file.clone()));
    keys.envs.sort();
    keys.envs.dedup();
    keys.files.sort();
    keys.files.dedup();
    keys
}

/// What else the system prompt says, after the part on the tools.
struct Extras<'a> {
    /// What the lead of a team is told of it.
    team: Option<String>,
    /// Whether tools of other programs are offered.
    outside: bool,
    /// The `AGENTS.md` text.
    instructions: &'a str,
}

/// The system prompt of the run.
fn prompt_for(
    options: &RunOptions,
    attended: bool,
    registry: &ToolRegistry<Question>,
    calling: ToolCalling,
    skills: &SkillCatalogue,
    extras: Extras<'_>,
) -> String {
    let about = format!(
        "{INTRO}{}{}",
        if attended { ATTENDED } else { ALONE },
        capabilities(options)
    );
    let mut prompt = compose_system_prompt(&about, registry, calling, skills);
    let note = extras.outside.then_some(UNTRUSTED_RESULTS_NOTE);
    let instructions = Some(extras.instructions).filter(|text| !text.is_empty());
    for part in [extras.team.as_deref(), note, instructions]
        .into_iter()
        .flatten()
    {
        prompt.push_str("\n\n");
        prompt.push_str(part);
    }
    prompt
}

/// What the person can name in a chat. Members without a file of their own are agents too.
fn catalogue(
    custom: &[CustomEntry],
    members: Option<&BTreeMap<String, Member>>,
    skills: &SkillCatalogue,
) -> Catalogue {
    let mut offered = custom.to_vec();
    for (name, member) in members.into_iter().flatten() {
        if !offered
            .iter()
            .any(|entry| entry.kind == CustomKind::Agent && &entry.name == name)
        {
            offered.push(CustomEntry {
                name: name.clone(),
                kind: CustomKind::Agent,
                description: member.persona.description.clone(),
                argument_hint: None,
                tools: None,
                requires: Vec::new(),
                body: member.persona.prompt.clone(),
                source: SkillSource::User,
            });
        }
    }
    Catalogue {
        custom: offered,
        skills: skills
            .skills()
            .iter()
            .map(|skill| SkillName {
                name: skill.name.clone(),
                description: skill.description.clone(),
            })
            .collect(),
    }
}

/// Makes ready what the turns need, and the model with the conversation so far.
pub(super) async fn prepare<'o, T: LlmProbeTransport + 'static>(
    options: &'o RunOptions,
    services: Services<T>,
    dialogue: &mut dyn Dialogue,
) -> Result<(Desk<'o, T>, EndpointHost<Limited<T>>), CliError> {
    if options.plan && !options.allow_edits && !options.allow_exec {
        return Err(CliError::PlanWithoutChanges);
    }
    let workspace = Workspace::open(&options.workspace).map_err(|error| CliError::Workspace {
        path: options.workspace.clone(),
        reason: error.to_string(),
    })?;
    let Services {
        transport,
        request,
        calling,
        approver,
        console,
        home,
        web,
        search,
        sources,
        stop,
        team,
        background,
    } = services;
    let sandbox = sandbox_for(options, &workspace, home.as_deref())?;
    if !options.rules.is_empty() {
        console.info(&format!(
            "{} permission rules from the config file",
            options.rules.len()
        ));
    }
    if options.allow_exec {
        console.info(&match &sandbox {
            Some(sandbox) => sandbox.describe(),
            None => "warning: commands run on this machine with your rights, outside any sandbox \
                     (--unsandboxed)"
                .to_owned(),
        });
    }

    let store = StoreHandle::local();
    // Windows' canonical `\\?\` form does not take the `/` these paths are joined with.
    let root = os_sandbox::plain_path(workspace.root());
    let roots = SkillRoots::standard(Some(&root), home.as_deref(), &[]);
    let mut skills = SkillIndex::new().discover(&store, &roots).await;
    if !options.skill_list {
        skills.set_unlisted();
    }
    let machines = team
        .as_ref()
        .map(|team| Arc::new(Machines::new(team.calls_per_machine).with(&team.servers)));
    let live = dialogue.live();
    live.timed(options.timing);
    let transport = Arc::new(Limited::new(transport, machines.clone()).watched(Arc::clone(&live)));
    let window = context_window(options.context_window, &*transport, &request, &stop.token()).await;
    console.info(&window.describe());
    let endpoint = Endpoint::new(request, window.tokens);
    let custom = discover_custom(&store, &roots).await;
    let instructions = instructions_for(&store, &root, home.as_deref()).await;
    let keys = keys_of(options, team.as_ref());
    let team_name = team.as_ref().map(|team| team.name.clone());
    let staff = match team {
        Some(team) => members(team.members, &custom).map_err(|reason| {
            CliError::Config(ConfigError::Team {
                team: team.name,
                reason: reason.to_string(),
            })
        })?,
        None => BTreeMap::new(),
    };
    let board = Arc::new(PlanBoard::new());
    let crew = (options.sub_agents || team_name.is_some()).then(|| {
        Arc::new(Crew::new(
            Arc::clone(&transport),
            endpoint.clone(),
            calling,
            Shop {
                workspace: workspace.clone(),
                options: options.clone(),
                approver: Arc::clone(&approver),
                home: home.clone(),
                instructions: instructions.clone(),
                keys: keys.clone(),
                board: Arc::clone(&board),
                console: Arc::clone(&console),
                scratch: worktree_folder(home.as_deref()),
                live: Arc::clone(&live),
            },
            staff,
            machines,
        ))
    });
    let attended = approver.interactive();
    let mut registry = registry_for(options, attended, sources.is_some());
    registry.set_hidden("web_search", search.is_none());
    // A coordinator keeps the list of who does what.
    if team_name.is_some() {
        registry.set_hidden("todo", false);
    }
    let outside = sources
        .as_ref()
        .map(|sources| sources.install(&mut registry));
    for note in outside.iter().flat_map(|installed| &installed.notes) {
        console.info(note);
    }
    offer_skill_search(&mut registry, &skills);
    if let Some(crew) = &crew {
        registry.register(Typed(Delegate {
            crew: Arc::clone(crew),
            stop: stop.clone(),
            background: background.clone(),
        }));
    }
    let system_prompt = prompt_for(
        options,
        attended,
        &registry,
        calling,
        &skills,
        Extras {
            team: team_name
                .as_ref()
                .zip(crew.as_ref())
                .map(|(name, crew)| lead_section(name, crew.members())),
            outside: outside.is_some_and(|installed| installed.tools > 0),
            instructions: &instructions,
        },
    );
    let tools = registry.specs_for(calling);
    let fixed_bytes = system_prompt.len()
        + tools
            .iter()
            .map(|tool| tool.name.len() + tool.description.len() + tool.schema.to_string().len())
            .sum::<usize>();
    let images = match (options.vision, calling) {
        (false, _) => Images::Unseen,
        (true, ToolCalling::Native) => Images::Attached,
        (true, _) => Images::Described(Arc::new(Looker {
            transport: Arc::clone(&transport),
            endpoint: endpoint.clone(),
            stop: stop.clone(),
        })),
    };
    dialogue.offer(catalogue(
        &custom,
        crew.as_ref().map(|crew| crew.members()),
        &skills,
    ));
    let mut host = EndpointHost::new(
        transport,
        endpoint.clone(),
        Setup {
            system_prompt,
            tools,
            calling,
            room: Some(room_in(&window, fixed_bytes)),
        },
        "",
        stop.clone(),
        Arc::new(ConsoleNotices(Arc::clone(&console))),
    );
    host.listen(Arc::clone(&live));
    host.clear();
    host.remember(Arc::clone(&board));
    host.resume(dialogue.earlier());

    let files = LocalFiles::new(workspace.clone()).with_images(images);
    let changes = LocalChanges::new(workspace.clone(), Arc::clone(&approver));
    let commands = commands_for(
        options,
        &workspace,
        &approver,
        home.as_deref(),
        sandbox,
        &keys,
    );
    let gate = ApprovalGate::new(Arc::clone(&approver), site(&workspace, home.as_deref()));
    let desk = Desk {
        options,
        approver,
        console,
        stop,
        background,
        live,
        registry,
        outside: sources.is_some(),
        skills,
        custom,
        crew,
        leads: team_name.is_some(),
        board,
        endpoint,
        window,
        fixed_bytes,
        commands,
        files,
        changes,
        gate,
        web,
        search,
    };
    Ok((desk, host))
}
