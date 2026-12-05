//! The server kinds and API dialects an endpoint can speak.

use serde::{Deserialize, Serialize};

/// Built-in safe configuration starting points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmPreset {
    /// Ollama, reached through its native `/api` endpoints.
    Ollama,
    /// LM Studio's OpenAI-compatible server.
    LmStudio,
    /// vLLM's OpenAI-compatible server.
    Vllm,
    /// SGLang's OpenAI-compatible server.
    Sglang,
    /// oMLX, an MLX server whose model folders hold their chat templates.
    Omlx,
    /// `mlx_lm.server`.
    MlxServe,
    /// Unsloth Studio: a local app whose OpenAI-compatible API answers on the Studio port (8888 by
    /// default). Whether its server takes the thinking-off switches is not documented, so it is left
    /// with none.
    Unsloth,
    /// Any other OpenAI-compatible endpoint, local or cloud.
    OpenAiCompatible,
    /// Azure OpenAI: deployment URLs, an `api-version` and the `api-key` header.
    AzureOpenAi,
    /// Alibaba Cloud Model Studio: `qwen-image` and the `wan*` image models. Its images API is an
    /// asynchronous task API rather than the OpenAI-style one.
    ModelStudio,
    /// Model Studio's Qwen-Image model, offered on its own so the image role can be filled without
    /// knowing which model id to type. `wan2.1` and the other Model Studio image models are reached
    /// by typing their id into the same profile.
    QwenImage,
}
