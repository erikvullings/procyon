//! What model families support for thinking (task 0361). The catalogue and chat-template analysis
//! live in [`sendril_llm::model_thinking`]; this module adds the per-endpoint learned entries, which
//! persist through the settings store.

pub use sendril_llm::model_thinking::*;

pub mod learned;
