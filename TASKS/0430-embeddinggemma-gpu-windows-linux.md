# 0430 EmbeddingGemma 2 on the GPU on Windows and Linux

Status: open
Priority: low
Subsystem: semantic, release
Depends on: 0425

## Context
EmbeddingGemma 2 uses the GPU only on macOS ARM, through the optional `gemma-metal` feature
(Lattice Metal GEMM; see `docs/evaluations/embeddinggemma-metal-image.md`). On Windows and Linux
the worker runs on the CPU. For text that is acceptable. For photo libraries (0425: every photo
gets an image embedding) it is slow enough to matter. Captions (0426) skip photos that already
have XMP descriptions; embeddings cannot be skipped.

## Acceptance Criteria
- Choose a GPU backend for Windows and Linux (for example Vulkan or wgpu compute, CUDA, DirectML)
  after measuring on real hardware. Record the measurements and the reason for the choice.
- The backend offloads the same parts that Metal offloads (encoder, vision tower, projection
  GEMMs). Results match the CPU reference within the existing tolerances (cosine ≥ 0.99999,
  max coordinate error ≤ 5e-5).
- It is optional and opt-in like `gemma-metal`. A missing or failing device falls back to the CPU
  with an explicit backend report.
- The release gate and the signed-component flow cover the new build (see CLAUDE.md "Release
  process" and `docs/semantic-operations.md`); the E5 default bundle is unchanged.
- Photos per hour before and after, on the 0425 sample set, are recorded in Agent Notes.

## Implementation Notes
- Start from how `gemma-metal` plugs into the worker; keep the backend behind the same seam.
- Changing the worker closure triggers the Gemma candidate re-qualification (CLAUDE.md); plan the
  release accordingly.

## Agent Notes
- 2026-12-09 claude: noted for later at the user's request while planning 0425.
