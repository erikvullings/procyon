# 0426 Photo captions with the vision LLM

Status: open
Priority: medium
Subsystem: backend, semantic
Depends on: 0424, 0425

## Context
Child (c) of 0422. A local vision model describes each photo that has no description yet. Captions,
embedded with the existing text model (E5), search better on specifics than image embeddings.
`fm-llm` already sends images (`LlmImageAttachment`, `crates/fm-llm/src/request.rs`) to Ollama and
OpenAI-style endpoints.

## Acceptance Criteria
- **Stage 3: caption** by the configured vision LLM role, optional and separately resumable. Input
  is the reduced image from 0424, in memory. The prompt includes the date and location from the
  Graph photo facet and the labelled names of detected faces when 0427 has them. The model is
  never asked who someone is.
- **Gap filling.** A photo whose description was imported from XMP (0425) is skipped; no model call.
  A generated caption never overwrites an `xmp` one; source is recorded as `generated`.
- **Prioritisation.** Favourites first, then newest.
- **Search.** Captions are searchable through the existing knowledge search (embedded with E5, plus
  text match).
- **Budgets.** Bounded concurrency and one model call at a time per configured role limit; bytes
  per photo bounded; progress counts captions and shows estimated remaining time.
- **Hosts.** Stage toggle, progress and results exposed by HTTP, Tauri and mock; generated code
  regenerated, `pnpm api:check` clean.
- Tests with a fake LLM and fake Graph server; `pnpm run lint` and relevant tests pass.

## Implementation Notes
- Use `fm-knowledge`'s `KnowledgeLlm` seam; do not call providers directly.
- No default caption model before measuring on a sample set; record the licence.

## Agent Notes
- 2026-12-09 claude: split from 0422.
