//! Top-level facade `HelixirClient` — the single object that consumers create.
//!
//! Layout:
//! - `error`   — [`HelixirClientError`] (one variant per failure boundary).
//! - `types`   — public DTOs returned by client methods.
//! - `client`  — [`HelixirClient`] struct, constructor, lifecycle, accessors.
//! - `memory`  — `add` / `search` / `update` / `delete` methods.
//! - `graph`   — `get_graph`.
//! - `concepts` — `search_by_concept` / `search_reasoning_chain`.
//!
//! Every method on `HelixirClient` lives in one of the four feature modules
//! (`memory`, `graph`, `concepts`) as `impl HelixirClient { ... }`; the public
//! API surface is identical to the pre-split file.

mod client;
mod concepts;
mod contradictions;
mod error;
mod graph;
mod memory;
mod types;

pub use client::{HelixirAdmin, HelixirClient};
pub use error::HelixirClientError;
pub use memory::SearchParams;
pub use types::{
    AddMemoryResult, ChainNode, ContradictionResolutionResult, GraphEdge, GraphNode, GraphResult,
    ReasoningChain, ReasoningChainResult, SearchResult, UpdateResult,
};

pub(crate) use contradictions::contradiction_strategy;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::HelixirConfig;

    #[test]
    fn test_client_creation() {
        let config = HelixirConfig::default();
        let client = HelixirClient::new(config);
        assert!(client.is_ok());
    }

    #[test]
    fn test_client_from_env() {
        temp_env::with_vars(
            [
                ("HELIX_HOST", Some("localhost")),
                ("HELIX_PORT", Some("6969")),
            ],
            || {
                let client = HelixirClient::from_env();
                assert!(client.is_ok());
            },
        );
    }

    #[test]
    fn test_config_access() {
        let config = HelixirConfig::default();
        let client = HelixirClient::new(config).unwrap();

        assert_eq!(client.config().host, "localhost");
        assert_eq!(client.config().port, 6969);
    }

    #[test]
    fn cerebras_model_is_normalized_to_gpt_oss() {
        let config = HelixirConfig {
            llm_provider: "cerebras".to_string(),
            llm_model: "unexpected-model".to_string(),
            ..HelixirConfig::default()
        };
        let client = HelixirClient::new(config).unwrap();

        assert_eq!(client.config().llm_model, crate::DEFAULT_LLM_MODEL);
        assert_eq!(client.llm_provider().model_name(), crate::DEFAULT_LLM_MODEL);
    }
}
