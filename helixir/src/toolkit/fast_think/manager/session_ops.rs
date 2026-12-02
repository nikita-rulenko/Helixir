//! FastThink session lifecycle and scratchpad operations.

use super::*;

impl FastThinkManager {
    pub(crate) fn new(main_memory: Arc<HelixirClient>, limits: FastThinkLimits) -> Self {
        Self {
            sessions: RwLock::new(HashMap::new()),
            current: arc_swap::ArcSwap::from_pointee(FastThinkRuntime {
                limits,
                main_memory,
            }),
        }
    }

    /// Publish a new runtime generation for sessions started after a hot
    /// reload. Existing sessions retain the client and limits they began
    /// with, so their reasoning remains internally consistent.
    pub fn update_runtime(&self, main_memory: Arc<HelixirClient>, limits: FastThinkLimits) {
        self.current.store(Arc::new(FastThinkRuntime {
            limits,
            main_memory,
        }));
    }

    pub fn start_thinking(
        &self,
        session_id: &str,
        initial_thought: &str,
        actor_id: Option<&str>,
    ) -> Result<NodeIndex, FastThinkError> {
        let mut sessions = self.sessions.write();

        if sessions.contains_key(session_id) {
            return Err(FastThinkError::SessionAlreadyExists);
        }

        let runtime = self.current.load_full();
        let mut session = ThinkingSession::new(session_id, actor_id);
        let node = session.add_thought(
            initial_thought,
            ThoughtType::Initial,
            None,
            None,
            &runtime.limits,
        )?;

        info!(
            session_id = session_id,
            thought = initial_thought,
            "Started thinking session"
        );

        sessions.insert(
            session_id.to_string(),
            ManagedSession {
                state: session,
                runtime,
            },
        );
        Ok(node)
    }

    pub fn add_thought(
        &self,
        session_id: &str,
        actor_id: Option<&str>,
        content: &str,
        thought_type: ThoughtType,
        parent: Option<NodeIndex>,
        edge_type: Option<ThoughtEdge>,
    ) -> Result<NodeIndex, FastThinkError> {
        let mut sessions = self.sessions.write();
        let session = sessions
            .get_mut(session_id)
            .ok_or(FastThinkError::SessionNotFound)?;
        session.authorize_actor(actor_id)?;

        let runtime = Arc::clone(&session.runtime);
        let node =
            session.add_thought(content, thought_type, parent, edge_type, &runtime.limits)?;

        debug!(
            session_id = session_id,
            thought_count = session.thought_count(),
            depth = session.current_depth,
            "Added thought"
        );

        Ok(node)
    }

    pub async fn recall(
        &self,
        session_id: &str,
        query: &str,
        parent_thought: NodeIndex,
        user_id: &str,
    ) -> Result<Vec<NodeIndex>, FastThinkError> {
        self.recall_as(session_id, query, parent_thought, None, user_id, user_id)
            .await
    }

    pub async fn recall_as(
        &self,
        session_id: &str,
        query: &str,
        parent_thought: NodeIndex,
        session_actor: Option<&str>,
        actor_id: &str,
        user_id: &str,
    ) -> Result<Vec<NodeIndex>, FastThinkError> {
        Ok(self
            .recall_with_evidence_as(
                session_id,
                query,
                parent_thought,
                session_actor,
                actor_id,
                user_id,
            )
            .await?
            .into_iter()
            .map(|fact| NodeIndex::new(fact.thought_idx))
            .collect())
    }

    /// Recall bounded authorized facts and return their stable index/source
    /// mapping from this exact search, rather than running a second search.
    pub async fn recall_with_evidence_as(
        &self,
        session_id: &str,
        query: &str,
        parent_thought: NodeIndex,
        session_actor: Option<&str>,
        actor_id: &str,
        user_id: &str,
    ) -> Result<Vec<RecalledFact>, FastThinkError> {
        let runtime = {
            let mut sessions = self.sessions.write();
            let session = sessions
                .get_mut(session_id)
                .ok_or(FastThinkError::SessionNotFound)?;
            session.authorize_actor(session_actor)?;
            if session.get_thought(parent_thought).is_none() {
                return Err(FastThinkError::ThoughtNotFound);
            }
            session.status = SessionStatus::NeedsRecall;
            session.owner_hint = Some(user_id.to_string());
            Arc::clone(&session.runtime)
        };

        let mut memories = runtime
            .main_memory
            .search_as(
                actor_id,
                query,
                user_id,
                crate::core::helixir_client::SearchParams {
                    limit: Some(runtime.limits.max_recall_results),
                    search_mode: Some("contextual".to_string()),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| FastThinkError::RecallFailed(e.to_string()))?;
        // #81 belt: the limit above bounds the search, but a recall must
        // never exceed max_recall_results regardless of engine behavior —
        // every recalled row becomes a session thought AND a SUPPORTS
        // provenance edge at commit, so an unclamped recall is both a
        // context-window flood for the agent and a slow commit. The score
        // floor guards the THIN-store case where the top-K itself reaches
        // into the flat expansion tail (see recall_min_score in config).
        memories.retain(|m| m.score >= runtime.limits.recall_min_score);
        memories.truncate(runtime.limits.max_recall_results);

        // #90: the belt's failure mode must not be a silent zero. A strong
        // model sharpens its query on an empty recall; a weak one concludes
        // "no evidence exists" and reasons unsupported. One fallback pass:
        // whole store (contextual is 30d — evidence for decisions is often
        // older), relaxed floor, a cap SMALLER than the primary — and every
        // fallback row is annotated as weak evidence, so the tree and the
        // SUPPORTS provenance stay honest about its quality.
        let mut weak_evidence = false;
        if memories.is_empty() && runtime.limits.recall_fallback_max > 0 {
            let mut wide = runtime
                .main_memory
                .search_as(
                    actor_id,
                    query,
                    user_id,
                    crate::core::helixir_client::SearchParams {
                        limit: Some(runtime.limits.recall_fallback_max),
                        search_mode: Some("full".to_string()),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|e| FastThinkError::RecallFailed(e.to_string()))?;
            wide.retain(|m| m.score >= runtime.limits.recall_fallback_min_score);
            wide.truncate(runtime.limits.recall_fallback_max);
            weak_evidence = !wide.is_empty();
            memories = wide;
        }

        info!(
            session_id = session_id,
            query = query,
            results = memories.len(),
            weak_evidence = weak_evidence,
            "Recalled from main memory"
        );

        let recalled_nodes = {
            let mut sessions = self.sessions.write();
            let session = sessions
                .get_mut(session_id)
                .ok_or(FastThinkError::SessionNotFound)?;
            session.authorize_actor(session_actor)?;

            let facts = insert_recalled_facts(
                session,
                memories,
                parent_thought,
                &runtime.limits,
                weak_evidence,
            )?;
            session.status = SessionStatus::Thinking;
            facts
        };

        Ok(recalled_nodes)
    }

    pub fn conclude(
        &self,
        session_id: &str,
        actor_id: Option<&str>,
        conclusion: &str,
        supporting_thoughts: &[NodeIndex],
    ) -> Result<NodeIndex, FastThinkError> {
        let mut sessions = self.sessions.write();
        let session = sessions
            .get_mut(session_id)
            .ok_or(FastThinkError::SessionNotFound)?;
        session.authorize_actor(actor_id)?;

        let runtime = Arc::clone(&session.runtime);
        let node = session.add_conclusion(conclusion, supporting_thoughts, &runtime.limits)?;

        info!(
            session_id = session_id,
            supporting_count = supporting_thoughts.len(),
            "Reached conclusion"
        );

        Ok(node)
    }

    pub async fn commit(
        &self,
        session_id: &str,
        user_id: &str,
    ) -> Result<CommitResult, FastThinkError> {
        self.commit_as_in_group(session_id, None, user_id, user_id, None)
            .await
    }

    pub async fn commit_as(
        &self,
        session_id: &str,
        actor_id: &str,
        user_id: &str,
    ) -> Result<CommitResult, FastThinkError> {
        self.commit_as_in_group(session_id, None, actor_id, user_id, None)
            .await
    }
}

pub(super) fn insert_recalled_facts(
    session: &mut ThinkingSession,
    memories: Vec<crate::core::helixir_client::SearchResult>,
    parent: NodeIndex,
    limits: &FastThinkLimits,
    weak_evidence: bool,
) -> Result<Vec<RecalledFact>, FastThinkError> {
    let mut facts = Vec::new();
    let ceiling = limits.max_thoughts.saturating_sub(limits.conclude_reserve);
    for memory in memories {
        if session.thought_count() >= ceiling {
            break;
        }
        const MAX_RECALLED_CHARS: usize = 4096;
        let content_truncated = memory.content.chars().count() > MAX_RECALLED_CHARS;
        let excerpt: String = memory.content.chars().take(MAX_RECALLED_CHARS).collect();
        let content = if weak_evidence {
            format!(
                "[weak recall, score {:.2} — below the primary evidence bar] {}",
                memory.score, excerpt
            )
        } else {
            excerpt
        };
        let node =
            session.add_recalled_thought(&content, &memory.id, memory.score, parent, limits)?;
        facts.push(RecalledFact {
            thought_idx: node.index(),
            memory_id: memory.id,
            content,
            content_truncated,
            score: memory.score,
            weak_evidence,
            created_at: memory.created_at,
            metadata: memory.metadata,
        });
    }
    Ok(facts)
}
