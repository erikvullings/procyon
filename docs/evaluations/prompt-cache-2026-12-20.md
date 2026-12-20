# Prompt cache stability (task 0465)

## What changed

- The system prompt no longer depends on the request. `compose_system_prompt` takes the base text,
  the tools (sorted by name, schema keys sorted) and the skills catalogue in a fixed order.
- The skills a request matches (`SkillCatalogue::ranked_hint`) are added as a note after the
  history at the start of the turn, not to the system prompt.
- Inside a turn the conversation is sent append-only (`StablePrefix`): it is bounded once, and the
  result kept. Only when it outgrows the bound does the prefix change, once, to 50 % of the bound,
  so a long turn changes it every many steps, not every step.
- The turn's usage line shows the cache hit rate when the endpoint reports cached tokens
  (`Tokens: 12,340 in (5,000 cached, cache hit 40 %), ...`).

## Tests

- `fm-agent` `turn::tests::the_prompt_of_each_step_extends_the_last_*`: call N+1 starts with call N's
  conversation, byte for byte, with the text protocol and with native calls.
- `fm-application` `stable_prefix::tests`: within the bound the conversation only grows; past it the
  prefix changes a few times in 40 steps, not at every one, and the task message stays.

## Measurements

Not taken. They need a local model server (llama.cpp, LM Studio or Ollama) and a hosted endpoint
that reports `cached_tokens`; neither was available when this was written. To take them: run the
same multi-step chat turn on the commit before this change and on this one, with
`FM_AGENT_EVAL_RECORD` or the endpoint's own timing, and compare time to first token per step and
the `cache hit` figure of the usage line. Expect the first step to be the same and later steps to
be faster here, because the prompt they send starts with everything the previous step sent.
