//! Integration tests of `fm-semantic-worker`, linked as one binary.

mod advanced_capabilities;
mod corpus_theme_ipc;
mod embeddinggemma_audio_decode;
mod embeddinggemma_audio_features_parity;
mod embeddinggemma_audio_parity;
mod embeddinggemma_audio_vector_parity;
mod embeddinggemma_fusion_parity;
mod embeddinggemma_image_parity;
mod embeddinggemma_multimodal_parity;
mod embeddinggemma_parity;
mod embeddinggemma_vision_parity;
// At the crate root because `src/gemma_vision.rs` names it as `crate::gemma_compute`.
mod embeddinggemma_visual_parity;
mod face_models_real;
mod facet_capability_ipc;
#[cfg(feature = "gemma-probe")]
#[allow(dead_code)]
#[path = "../../src/gemma_compute.rs"]
mod gemma_compute;
mod ipc;
mod knowledge_ipc;
mod pdf_text_child;
mod photo_tag_eval;
mod photo_throughput;
mod theme_typed_ipc;
mod windows_security;
