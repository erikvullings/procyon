//! The turns of a run: what the person asks becomes a message for the lead or a job for a member.

use super::log::Log;
use super::*;

/// A message on its way to the lead's model.
#[derive(Default)]
struct Request {
    message: String,
    /// What the person said themself, for the skills it may match.
    asked: Option<String>,
    /// The rules of an invoked agent.
    limit: Vec<PermissionRule>,
    /// The tools it needs besides those every turn does.
    requires: Vec<String>,
}

/// `message`, with what the person said after a command.
fn with_arguments(mut message: String, arguments: &str) -> String {
    if !arguments.is_empty() {
        message.push_str("\n\n");
        message.push_str(arguments);
    }
    message
}

/// A conversation with the lead and its members.
pub(super) struct Talk<'a, T: LlmProbeTransport> {
    desk: &'a Desk<'a, T>,
    ctx: ToolContext<'a>,
    host: EndpointHost<Limited<T>>,
    turn: TurnOptions,
    /// The policy an approved plan leads to, for what a turn is offered.
    after_plan: Option<Policy>,
    log: Log,
    /// How the last turn ended.
    ran: Option<Ended>,
}

impl<'a, T: LlmProbeTransport + 'static> Talk<'a, T> {
    /// A conversation at `desk` with the model of `host`, which is called `model_name`.
    pub(super) fn new(
        desk: &'a Desk<'a, T>,
        host: EndpointHost<Limited<T>>,
        model_name: &str,
    ) -> Self {
        let options = desk.options;
        Self {
            desk,
            ctx: desk.context(),
            host,
            turn: TurnOptions {
                max_steps: options.max_steps.unwrap_or(usize::MAX),
                policy: Some(desk.policy()),
                after_plan_mode: options.plan.then(|| working_mode(options)),
                context_window: Some(desk.window.tokens),
                filter_result: Some(ResultFilter::new(redact_secrets)),
                ..TurnOptions::default()
            },
            after_plan: policy_after_plan(options, desk.outside, &*desk.approver),
            log: Log::new(Arc::clone(&desk.console), model_name),
            ran: None,
        }
    }

    /// Does what the person wants next.
    pub(super) async fn take(
        &mut self,
        input: Input,
        dialogue: &mut dyn Dialogue,
    ) -> Result<(), CliError> {
        let desk = self.desk;
        let request = match input {
            Input::Message(message) => Request {
                asked: Some(message.clone()),
                message,
                ..Request::default()
            },
            Input::Agent { name, arguments } => {
                let crew = desk.crew.as_deref();
                let result = match crew.and_then(|crew| Some((crew, crew.members().get(&name)?))) {
                    Some((crew, member)) => match crew.offer(&member.persona) {
                        Ok(offer) => {
                            let job = (name.as_str(), arguments);
                            self.member_turn(crew, member, &offer, job, dialogue).await;
                            return Ok(());
                        }
                        Err(reason) => Err(reason.to_string()),
                    },
                    None => self.as_agent(&name, arguments),
                };
                match result {
                    Ok(request) => request,
                    Err(reason) if dialogue.survives_stop() => {
                        desk.console.info(&format!("agent {name}: {reason}"));
                        return Ok(());
                    }
                    Err(reason) => return Err(CliError::Agent { name, reason }),
                }
            }
            Input::Skill { name, arguments } => match self.with_skill(&name, &arguments).await {
                Some(request) => request,
                None => {
                    desk.console
                        .info(&format!("the skill {name} cannot be read"));
                    return Ok(());
                }
            },
            Input::Clear => {
                self.host.clear();
                // The plan belonged to what was forgotten.
                desk.board.begin_turn();
                return Ok(());
            }
            Input::Compact => {
                match self.host.summarise().await {
                    Ok(true) => {
                        desk.console.info("the earlier messages are summarised");
                        dialogue.turn_done(self.host.conversation(), None);
                    }
                    Ok(false) => desk.console.info("there is nothing to summarise yet"),
                    Err(error) => desk.console.info(&format!("not summarised: {error}")),
                }
                return Ok(());
            }
            Input::Model(name) => {
                self.switch_model(&name).await;
                return Ok(());
            }
        };
        self.turn(request, dialogue).await;
        Ok(())
    }

    /// The request that gives the lead the agent `name`'s prompt and limits, or why it cannot.
    fn as_agent(&self, name: &str, arguments: String) -> Result<Request, String> {
        let desk = self.desk;
        let agent = desk
            .custom
            .iter()
            .find(|entry| entry.kind == CustomKind::Agent && entry.name == name)
            .ok_or("there is no such agent")?;
        let (limit, unknown) = agent_limit(agent.tools.as_deref(), &desk.registry)
            .map_err(|reason| reason.to_string())?;
        if !unknown.is_empty() {
            desk.console.info(&format!(
                "agent {name}: not tools of this run: {}",
                unknown.join(", ")
            ));
        }
        Ok(Request {
            message: with_arguments(agent_prompt(agent), &arguments),
            asked: limit.is_empty().then_some(arguments),
            limit,
            requires: agent.requires.clone(),
        })
    }

    /// The request that gives the lead the skill `name`; `None` when it cannot be read.
    async fn with_skill(&self, name: &str, arguments: &str) -> Option<Request> {
        let skills = &self.desk.skills;
        let body = skills.find(name)?.read_body().await?.ok()?;
        skills.invoke(name);
        Some(Request {
            message: with_arguments(skill_prompt(name, &body), arguments),
            ..Request::default()
        })
    }

    async fn switch_model(&mut self, name: &str) {
        let desk = self.desk;
        desk.endpoint.set_model(name);
        let window = context_window(
            desk.options.context_window,
            &*self.host.transport(),
            &desk.endpoint.request(),
            &desk.stop.token(),
        )
        .await;
        desk.endpoint.set_window(window.tokens);
        self.host.set_room(desk.room(&window));
        self.turn.context_window = Some(window.tokens);
        desk.console
            .info(&format!("model: {name}; {}", window.describe()));
    }

    /// Whether the turn that asks `message` has every tool it needs; without one it ends here, and
    /// no model is asked.
    fn may_start(
        &mut self,
        offer: &Offer,
        required: &[String],
        message: &str,
        dialogue: &mut dyn Dialogue,
    ) -> bool {
        let Some(missing) = offer.missing(required) else {
            return true;
        };
        self.log.recorder.user_message(message);
        offer.record(required, &mut self.log.recorder);
        let ended = Ended::failed(
            format!("no model was asked, because this turn needs a tool it lacks: {missing}"),
            Exit::Unfinished,
        );
        dialogue.turn_done(self.host.conversation(), ended.problem.as_deref());
        self.ran = Some(ended);
        false
    }

    /// The tools this turn needs: those of the run and `more`.
    fn required(&self, more: &[String]) -> Vec<String> {
        [&self.desk.options.requires, more].concat()
    }

    /// The reports of background tasks that finished.
    fn reports(&mut self) -> Vec<String> {
        let finished = self
            .desk
            .background
            .as_ref()
            .map(|board| board.take_finished())
            .unwrap_or_default();
        self.log.changes(changed_by(&finished));
        finished.iter().map(Finished::message).collect()
    }

    /// Ends the turn in the record and tells the person where its time went.
    fn close(&mut self) {
        self.log.end_turn();
        for line in self.desk.live.end_turn() {
            self.desk.console.info(&line);
        }
    }

    /// One `job` (who, and what) for a member, asked by the person and not by the lead.
    async fn member_turn(
        &mut self,
        crew: &Crew<Limited<T>>,
        member: &Member,
        offer: &Offer,
        (name, arguments): (&str, String),
        dialogue: &mut dyn Dialogue,
    ) {
        let desk = self.desk;
        // A plan approved for an earlier message does not cover this one.
        desk.board.begin_turn();
        let asked = format!("/{name} {arguments}");
        let required = self.required(&member.persona.requires);
        if !self.may_start(offer, &required, &asked, dialogue) {
            return;
        }
        let asked = with_reports(self.reports(), asked);
        self.log.recorder.user_message(&asked);
        offer.record(&required, &mut self.log.recorder);
        let job = Job {
            agent: Some(name.to_owned()),
            description: arguments.chars().take(60).collect(),
            prompt: if arguments.is_empty() {
                "Do your job on the current state of the folder.".to_owned()
            } else {
                arguments
            },
        };
        let work = crew.run(&self.ctx, &job, &desk.stop, Arc::clone(&desk.approver));
        let output = serving(
            stoppable(work, &desk.stop),
            desk.background.as_deref(),
            &*desk.approver,
        )
        .await
        .unwrap_or_else(|| ToolOutput::error(format!("{name} was stopped"), desk.stop.reason()));
        // It had what was typed meanwhile, so that starts no turn of its own; the lead reads it
        // here.
        let asked = desk
            .live
            .taken_by_members()
            .into_iter()
            .fold(asked, |asked, note| format!("{asked}\n\n{}", said(&note)));
        self.log.event(TurnEvent::Step(output.step));
        self.log.changes(output.changes.into_iter());
        for line in output.text.lines() {
            desk.console.answer(line);
        }
        self.host.push_user(asked);
        self.host.push_assistant(&output.text, &[], None);
        self.close();
        // A failure was told as the answer.
        dialogue.turn_done(self.host.conversation(), None);
        self.ran = Some(if output.kind == CallOutcome::Ok {
            Ended::answered(output.text)
        } else {
            Ended::failed(output.text, Exit::Unfinished)
        });
    }

    /// One turn of the lead.
    async fn turn(&mut self, request: Request, dialogue: &mut dyn Dialogue) {
        let desk = self.desk;
        let required = self.required(&request.requires);
        let offer = Offer::of(
            &desk.registry,
            &Terms {
                options: desk.options,
                policy: &desk.policy(),
                after_plan: self.after_plan.as_ref(),
                limit: &request.limit,
                host: Host::of(&self.ctx, &*desk.approver),
                who: Who::Run,
            },
        );
        // Before anything waiting to be told is taken: it is for a turn that reaches the model.
        if !self.may_start(&offer, &required, &request.message, dialogue) {
            return;
        }
        // An approved plan covers the message it was given for, not those that follow.
        desk.board.begin_turn();
        let mut reports = self.reports();
        // The turn loop would tell of these too, but in a message of its own after the person's,
        // and some local chat templates refuse two in a row.
        for process in desk.commands.finished().await {
            self.log.event(TurnEvent::Step(process.step()));
            reports.push(process.message());
        }
        let message = with_reports(reports, request.message);
        self.log.recorder.user_message(&message);
        offer.record(&required, &mut self.log.recorder);
        self.turn.prompt = Some(message.clone());
        let mut policy = desk.policy();
        policy.rules.extend(request.limit);
        self.turn.policy = Some(policy);
        // Part of the message rather than one of its own: some local chat templates refuse two
        // messages of the person in a row. Being last, it leaves the history as it was read.
        let hint = request
            .asked
            .and_then(|asked| desk.skills.ranked_hint(&asked));
        self.host.push_user(match hint {
            Some(hint) => format!("{message}\n\n{hint}"),
            None => message,
        });
        // What was said before is summarised while there is room to, not dropped when there is none.
        if let Some(made) = self.host.make_room().await {
            self.log.event(TurnEvent::Compacted {
                before: made.before,
                after: made.after,
            });
        }
        let result = self.ask().await;
        let ended = match result {
            Ok(TurnEnd::Answer(text)) => Ended::answered(text),
            Ok(end) => {
                let reason = unfinished(&end, &desk.stop);
                Ended::without_answer(TrajectoryEnd::of_turn(&end), reason, Exit::Unfinished)
            }
            Err(ModelError::Llm(sendril_llm::LlmError::Cancelled)) if desk.stop.is_stopped() => {
                Ended::stopped(&desk.stop)
            }
            Err(error) => Ended::failed(error.to_string(), Exit::Endpoint),
        };
        self.host.settle();
        self.close();
        dialogue.turn_done(self.host.conversation(), ended.problem.as_deref());
        self.ran = Some(ended);
    }

    /// Asks the model. A turn that stops at a question goes on once the person has answered it.
    async fn ask(&mut self) -> Result<TurnEnd<Question>, ModelError> {
        let desk = self.desk;
        loop {
            let log = &mut self.log;
            let mut on_event = |event: TurnEvent| log.event(event);
            let work = run_turn(
                &mut self.host,
                &desk.registry,
                &self.ctx,
                &self.turn,
                &mut on_event,
            );
            let result = serving(
                stoppable(work, &desk.stop),
                desk.background.as_deref(),
                &*desk.approver,
            )
            .await
            .unwrap_or(Ok(TurnEnd::Cancelled));
            let Ok(TurnEnd::Interrupted { call, interrupt }) = &result else {
                return result;
            };
            self.host.push_result(call, &interrupt.result_text());
            let prose = interrupt.as_prose();
            let answer = desk.stop.unless(desk.approver.answer(&prose)).await;
            let Some(answer) = answer.flatten() else {
                return result;
            };
            // Not a message of its own: the task stays the message the turn is about.
            self.host.push_note(&format!(
                "The person answers: {}",
                chosen(interrupt, answer)
            ));
        }
    }

    /// Stops what still works and gives the outcome. A run stopped before its task reached the
    /// model says so; a chat left before its first message has none.
    pub(super) async fn leave(mut self, chatting: bool) -> Result<RunOutcome, CliError> {
        let desk = self.desk;
        if let Some(board) = &desk.background {
            board.stop_all().await;
            // A report not yet delivered stays for the run that follows `/team`.
            self.log.changes(changed_by(&board.undelivered()));
        }
        let stopped = || (desk.stop.is_stopped() && !chatting).then(|| Ended::stopped(&desk.stop));
        let ended = self.ran.or_else(stopped).ok_or(CliError::EmptyTask)?;
        let used = desk.crew.as_ref().map(|crew| crew.spent());
        Ok(self.log.finish(ended, used.unwrap_or_default(), desk.leads))
    }
}
