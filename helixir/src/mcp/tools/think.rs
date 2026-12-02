//! FastThink MCP tools — ephemeral working-memory sessions.
//!
//! These tools never touch HelixDB directly. They drive the in-process
//! `petgraph` scratchpad in [`crate::toolkit::fast_think::FastThinkManager`].
//! `think_recall` reads persistent sources; only `think_commit` persists a
//! conclusion under permanent RBAC. Timeouts require explicit discard.

use rmcp::{
    ErrorData as McpError, handler::server::wrapper::Parameters, model::*, tool, tool_router,
};
use serde_json::json;
use tracing::{info, warn};

use crate::mcp::params::*;
use crate::mcp::server::HelixirMcpServer;
use crate::toolkit::fast_think::{FastThinkError, ThoughtType};

#[cfg(test)]
#[path = "think_tests.rs"]
mod tests;

#[tool_router(router = think_router, vis = "pub(super)")]
impl HelixirMcpServer {
    #[tool(
        description = "Begin a FastThink session — a reasoning scratchpad wired into long-term memory. OPEN ONE WHEN: you are weighing options, diagnosing a cause, or making a decision that rests on facts you would have to recall — i.e. whenever your next move would be search_memory followed by a judgement. Why not just think silently: think_recall lands stored facts INSIDE your reasoning tree, and think_commit persists ONE conclusion with SUPPORTS provenance edges from that evidence (fast — a few seconds), so the next agent inherits the WHY, not just the answer. For storing a plain fact, add_memory is enough. Flow: think_start -> think_add steps -> think_recall -> think_conclude -> think_commit (or think_discard). YOU choose the session_id and reuse it on every call. Repeat the same actor_id on every lifecycle call; the session id is not a credential. Returns {session_id, root_thought_idx}."
    )]
    async fn think_start(
        &self,
        Parameters(params): Parameters<StartThinkingParams>,
    ) -> Result<CallToolResult, McpError> {
        info!("Starting thinking session: {}", params.session_id);
        let actor_id = self.session_actor(params.actor_id.as_deref()).await?;

        let result = self
            .fast_think
            .start_thinking(
                &params.session_id,
                &params.initial_thought,
                actor_id.as_deref(),
            )
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let json = Self::result_to_json(json!({
            "session_id": params.session_id,
            "root_thought_idx": result.index(),
            "status": "thinking"
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Add a thought node to an active FastThink session (from think_start). actor_id must match the principal that started it. Attach it under parent_idx (a previous thought's index) to build a reasoning tree, or omit to attach to the root. thought_type defaults to 'reasoning'. Returns {thought_idx, thought_count, depth} — keep thought_idx to use as a parent for later thoughts."
    )]
    async fn think_add(
        &self,
        Parameters(params): Parameters<AddThoughtParams>,
    ) -> Result<CallToolResult, McpError> {
        let actor_id = self.session_actor(params.actor_id.as_deref()).await?;
        let thought_type = match params.thought_type {
            Some(ThoughtTypeArg::Hypothesis) => ThoughtType::Hypothesis,
            Some(ThoughtTypeArg::Observation) => ThoughtType::Observation,
            Some(ThoughtTypeArg::Question) => ThoughtType::Question,
            _ => ThoughtType::Reasoning,
        };

        let parent = params
            .parent_idx
            .map(|idx| petgraph::stable_graph::NodeIndex::new(idx as usize));

        let result = self.fast_think.add_thought(
            &params.session_id,
            actor_id.as_deref(),
            &params.content,
            thought_type,
            parent,
            None,
        );

        match result {
            Ok(node) => {
                let status = self
                    .fast_think
                    .get_session_status(&params.session_id, actor_id.as_deref())
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;

                let json = Self::result_to_json(json!({
                    "thought_idx": node.index(),
                    "thought_count": status.thought_count,
                    "depth": status.current_depth
                }))?;
                Ok(CallToolResult::success(vec![Content::text(json)]))
            }
            Err(FastThinkError::Timeout) => {
                if actor_id.is_some() {
                    return Err(McpError::invalid_request(
                        "FastThink session timed out; discard it explicitly. RBAC mode cannot auto-commit without an explicit owner/group context.",
                        None,
                    ));
                }
                warn!("FastThink timeout - committing partial results in trusted mode");
                let commit_result = self
                    .fast_think
                    .commit_partial(&params.session_id, "claude", "timeout")
                    .await;

                match commit_result {
                    Ok(cr) => {
                        let json = Self::result_to_json(json!({
                            "status": "timeout_committed",
                            "memory_id": cr.memory_id,
                            "thoughts_saved": cr.thoughts_processed,
                            "message": "Thinking timed out. Partial thoughts saved to memory for future research."
                        }))?;
                        Ok(CallToolResult::success(vec![Content::text(json)]))
                    }
                    Err(e) => Err(McpError::internal_error(
                        format!("Timeout and commit failed: {}", e),
                        None,
                    )),
                }
            }
            Err(FastThinkError::ThoughtNotFound) => Err(McpError::invalid_params(
                "FastThink parent_idx does not identify an existing thought",
                None,
            )),
            Err(e) => Err(McpError::internal_error(e.to_string(), None)),
        }
    }

    #[tool(
        description = "Pull relevant facts from MAIN memory into the current FastThink session as child thoughts under parent_idx. READ-ONLY — it never modifies main memory. Returns {recalled_count, thought_indices, recalled_facts}; each fact includes thought_idx, memory_id, bounded content, content_truncated, score, weak_evidence and search metadata. Inspect these facts and select only relevant thought indices for think_conclude."
    )]
    async fn think_recall(
        &self,
        Parameters(params): Parameters<ThinkRecallParams>,
    ) -> Result<CallToolResult, McpError> {
        info!("Recalling from main memory: '{}'", params.query);

        let parent = petgraph::stable_graph::NodeIndex::new(params.parent_idx as usize);
        let user_id = params.user_id.as_deref().unwrap_or("default");
        let actor_id = self.actor_id(params.actor_id.as_deref(), user_id).await?;
        let bound_actor = self.session_actor(params.actor_id.as_deref()).await?;
        if bound_actor.as_deref() != Some(actor_id.as_str()) && bound_actor.is_some() {
            return Err(McpError::invalid_request(
                "FastThink actor context does not match the authenticated principal",
                None,
            ));
        }

        let results = self
            .fast_think
            .recall_with_evidence_as(
                &params.session_id,
                &params.query,
                parent,
                bound_actor.as_deref(),
                &actor_id,
                user_id,
            )
            .await
            .map_err(|e| match e {
                FastThinkError::ThoughtNotFound => McpError::invalid_params(
                    "FastThink parent_idx does not identify an existing thought",
                    None,
                ),
                _ => McpError::internal_error(e.to_string(), None),
            })?;

        let indices: Vec<usize> = results.iter().map(|fact| fact.thought_idx).collect();

        info!("Recalled {} facts", results.len());

        let json = Self::result_to_json(json!({
            "recalled_count": results.len(),
            "thought_indices": indices,
            "recalled_facts": results
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Record the conclusion of the actor's FastThink session — REQUIRED before think_commit. actor_id must match the principal that started it. Inspect think_recall.recalled_facts and pass only relevant existing thought indices in supporting_idx, not all recall results. A selected recall does not include its siblings; an empty selection does not attach every recalled source. Invalid indices return INVALID_PARAMS without changing the session. Returns {conclusion_idx, status:'decided'}."
    )]
    async fn think_conclude(
        &self,
        Parameters(params): Parameters<ThinkConcludeParams>,
    ) -> Result<CallToolResult, McpError> {
        info!("Concluding thinking session: {}", params.session_id);
        let actor_id = self.session_actor(params.actor_id.as_deref()).await?;

        let supporting: Vec<petgraph::stable_graph::NodeIndex> = params
            .supporting_idx
            .unwrap_or_default()
            .iter()
            .map(|&idx| petgraph::stable_graph::NodeIndex::new(idx as usize))
            .collect();

        let result = self
            .fast_think
            .conclude(
                &params.session_id,
                actor_id.as_deref(),
                &params.conclusion,
                &supporting,
            )
            .map_err(|e| match e {
                FastThinkError::ThoughtNotFound => McpError::invalid_params(
                    "FastThink supporting_idx contains a nonexistent thought",
                    None,
                ),
                _ => McpError::internal_error(e.to_string(), None),
            })?;

        let json = Self::result_to_json(json!({
            "conclusion_idx": result.index(),
            "status": "decided"
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Persist a concluded FastThink session into main memory. Call think_conclude first. The conclusion is stored as-is (fast path, typically a few seconds): selected recalled evidence becomes SUPPORTS provenance edges and entity discovery finishes in the background — only a very long conclusion falls back to full LLM extraction. Unselected sibling recalls are not automatically evidence. Call it ONCE at the end. Returns {memory_id, thoughts_processed, elapsed_ms}."
    )]
    async fn think_commit(
        &self,
        Parameters(params): Parameters<ThinkCommitParams>,
    ) -> Result<CallToolResult, McpError> {
        info!("Committing thinking session: {}", params.session_id);
        let session_actor = self.session_actor(params.actor_id.as_deref()).await?;

        let result = self
            .fast_think
            .commit_as_in_group(
                &params.session_id,
                session_actor.as_deref(),
                &self
                    .actor_id(params.actor_id.as_deref(), &params.user_id)
                    .await?,
                &params.user_id,
                params.group_id.as_deref(),
            )
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        info!(
            "Committed: {} thoughts -> memory {}",
            result.thoughts_processed, result.memory_id
        );

        let json = Self::result_to_json(json!({
            "memory_id": result.memory_id,
            "thoughts_processed": result.thoughts_processed,
            "entities_extracted": result.entities_extracted,
            "concepts_mapped": result.concepts_mapped,
            "elapsed_ms": result.elapsed.as_millis()
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Throw away the actor's FastThink session without persisting anything (clears the scratchpad). actor_id must match the principal that started it. After this the session_id no longer exists. Returns {discarded_thoughts, elapsed_ms}."
    )]
    async fn think_discard(
        &self,
        Parameters(params): Parameters<ThinkDiscardParams>,
    ) -> Result<CallToolResult, McpError> {
        info!("Discarding thinking session: {}", params.session_id);
        let actor_id = self.session_actor(params.actor_id.as_deref()).await?;

        let result = self
            .fast_think
            .discard(&params.session_id, actor_id.as_deref())
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let json = Self::result_to_json(json!({
            "discarded_thoughts": result.thoughts_discarded,
            "elapsed_ms": result.elapsed.as_millis()
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Inspect the actor's FastThink session without changing it. actor_id must match the principal that started it. Returns {status, thought_count, thoughts_left, depth, has_conclusion, elapsed_ms}; thoughts_left is your headroom before the session's thought cap — and think_conclude STILL works at 0 (the conclusion is the exit, not another thought). Errors if the session_id does not exist (e.g. after think_discard or think_commit)."
    )]
    async fn think_status(
        &self,
        Parameters(params): Parameters<ThinkStatusParams>,
    ) -> Result<CallToolResult, McpError> {
        let actor_id = self.session_actor(params.actor_id.as_deref()).await?;
        let status = self
            .fast_think
            .get_session_status(&params.session_id, actor_id.as_deref())
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let max_thoughts = self
            .fast_think
            .session_max_thoughts(&params.session_id, actor_id.as_deref())
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let json = Self::result_to_json(json!({
            "session_id": status.id,
            "status": status.status.to_string(),
            "thought_count": status.thought_count,
            // #78: headroom before the thought cap — think_conclude still
            // works at 0 (the conclusion is the exit, not another thought).
            "thoughts_left": max_thoughts.saturating_sub(status.thought_count),
            "entity_count": status.entity_count,
            "concept_count": status.concept_count,
            "current_depth": status.current_depth,
            "has_conclusion": status.has_conclusion,
            "elapsed_ms": status.elapsed.as_millis()
        }))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }
}
