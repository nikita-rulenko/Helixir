pub(crate) mod engine;
pub(crate) mod models;
pub(crate) mod prompt;

use std::str::FromStr;

/// Gray-zone decision mode: generative LLM (default) or the Jev
/// typed-Decisions classifier with generative escalation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecisionMode {
    /// Classify with the configured generative provider (today's behavior).
    #[default]
    Llm,
    /// Classify with the Jev typed-Decisions route; generative operations
    /// (UPDATE / SUPERSEDE) and Jev transport failures escalate to the
    /// generative primary.
    Jev,
}

impl DecisionMode {
    /// Unknown or unset values stay on the generative mode (safe default).
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "jev" => Self::Jev,
            _ => Self::Llm,
        }
    }
}

impl FromStr for DecisionMode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::parse(s))
    }
}

pub use engine::LLMDecisionEngine;
pub use engine::JEV_NEEDS_GENERATION;
pub use models::{MemoryDecision, MemoryOperation, SimilarMemory};
