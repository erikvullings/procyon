//! What model families support for thinking (task 0361). The catalogue and chat-template analysis
//! live in [`fm_llm::model_thinking`]; this module adds the per-endpoint learned entries, which
//! persist through the settings store.

pub use fm_llm::model_thinking::*;

pub mod learned;
