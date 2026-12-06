# 0406 Compaction: one "summarised N messages" wording and one count

Status: done
Priority: low
Subsystem: backend, agent
Depends on: 0402

## Context
Candidate 1 of the 2026-12-14 architecture review. Most of it is done by 0402 (decision, outcome,
progress and failure texts live in `fm-agent`). What is left:

- the success step is still formatted in each host: chat reports saved messages summarised since
  the previous summary (`covered` delta over `ChatConversation.messages`), the terminal reports
  `compaction.covered` (agent messages, including an earlier summary note). The same words count
  different things.
- the review's larger proposal, a conversation-window module with a store adapter, was judged in
  0402 to share too little: chat maps a cut back to saved messages through `origins`, the terminal
  replaces a prefix in place.

## Acceptance Criteria
- One function in `fm-agent` produces the success step text from a count, used by both hosts
- Both hosts count the same thing: messages the person would recognise (their questions and the
  replies), not internal parts such as tool results or the summary note
- Tests in both hosts assert the step text for a known history

## Implementation Notes
- `chat.rs` `compact_if_needed` and `terminal_assist/mod.rs` `compact_if_needed`; counts come from
  `history_messages` origins (chat) and `sessions.messages` (terminal).
- If counting person-visible messages needs the origin mapping in the terminal too, the cost may
  outweigh the gain; then settle on documenting the difference in the step text ("N earlier
  messages" vs "N earlier exchanges") and record that in Agent Notes.

## Agent Notes
- Done. `fm_agent::summarised_step(n)` words the success step ("Summarised 1 earlier message" /
  "Summarised N earlier messages") for both hosts; `fm_agent::visible_messages` counts what the
  person would recognise (their messages and the assistant's replies, not calls, results or the
  summary note). The terminal counts `visible_messages(&messages[..covered])`; chat keeps its
  exact count over saved messages (which are the same thing there) because its history parts
  flatten earlier tool lookups into replies and would be over-counted.
