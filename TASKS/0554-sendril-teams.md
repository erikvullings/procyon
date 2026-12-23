# 0554 sendril: named teams

Status: done
Priority: medium
Subsystem: agent, cli
Depends on: 0551

## Context
The maintainer wants to name teams in the config: who takes part, and which model on which machine
each runs. Three things stay apart, two of which exist:
- where a model runs: a `[profiles.NAME]` table, which is one endpoint and one model (with its
  protocol, key variable, window and tool style);
- who someone is: an agent file (0551: prompt and tools);
- a team: a leader's profile, and a profile or profiles per member (new).

```toml
[teams.balanced]
lead = "spark1-vllm/glm"   # profiles; the coordinator, who also plans

[teams.balanced.members]
reviewer = "omlx/qwen3-coder"   # an agent file or built-in role -> a profile
executor = ["spark2-sglang/qwen3-coder", "ollama/devstral"]   # any free one
```

The leader delegates; there is no scripted workflow.

## Acceptance Criteria
- `--team NAME` (and `team = "NAME"` as a default) on `run` and `chat`; `/team [NAME]` shows or
  switches. Without a team, behaviour is as now, and one profile for every member works.
- The leader is told the members and their descriptions; `task` takes an optional `agent` naming
  one, which runs with that prompt, tool limit and profile, in a fresh context (read-only until
  0549).
- In a team chat `/reviewer question` runs that member the same way; its answer joins the
  conversation.
- `sendril team list` and `team show NAME` print member, profile, model and endpoint;
  `team check NAME` says which endpoints answer and serve the model.
- `[[endpoints]]` take an optional `name` and `protocol`. `config refresh` names the profiles
  `name/model` and writes the protocol; today every added server is `endpoint/model`, so two
  machines cannot be told apart, and its protocol can only be guessed from the address.
- A team is refused with a clear message when a profile it names lacks an endpoint or a model
  after the defaults apply.
- At most N calls at once per machine (the URL's host; a config value, default 1), since two
  servers on one machine, such as Ollama and oMLX, share its memory. `localhost` and `127.0.0.1`
  are one machine.
- A member that cannot be reached is said so; the call goes to another of its profiles, else it
  fails. No silent move to the leader's model: it may send text to a machine not meant for it.
- Each member's model, endpoint and tokens are in the report and trajectory, and a saved session
  records the team as resolved (no keys), saying when the config has changed since.
- Teams and profiles come from the person's config only; nothing in the workspace can add an
  endpoint or pick one.

## Implementation Notes
- `packaging/sendril/src/config.rs`, `subagents.rs` (`Sidekicks` holds one request), `chat.rs`,
  `crates/fm-agent/src/subagent.rs`.
- Left out on purpose (2026-12-23): a `providers` layer and `[agents.*]` tables (profiles and agent
  files already are these), workflow definitions and structured verdicts, automatic routing, a
  session folder in the workspace (sessions stay in the state folder), a team TUI (0543).

## Agent Notes
- 2026-12-23 claude: done. `packaging/sendril/src/{team,limit,subagents,roles}.rs`. A member's
  profile resolves over the file's defaults only (nothing of the environment); the lead's follows
  flags > env > profile. Failover only before a member's first reply, so no work is done twice.
  `/team NAME` restarts the run on the same saved chat. A team turns `task` on.
