# 0403 ChatGenerator seam moved out of the chat pipeline

Status: done
Priority: low
Subsystem: backend, agent
Depends on: 0382

## Context
Issue 3 of the 2026-12-06 architecture review. `ChatGenerator`, the model-call seam used by the
agent session, terminal, sub-agents, note drafters and the chat, lived in `agent/chat.rs`, so
reading `AgentSession` meant searching a 2,500-line chat module.

## Acceptance Criteria
- The trait and its `LlmProfileService` impl live in `agent/chat_generator.rs`
- Every user imports it from there; no behaviour change

## Agent Notes
- Pure relocation (86 lines out of `chat.rs`). The name `ChatGenerator` is unchanged; renaming it
  would touch every test fake for no gain.
