use super::*;
use crate::core::config::HelixirConfig;

#[test]
fn hot_reload_pins_existing_sessions_and_updates_new_sessions() {
    let client =
        Arc::new(HelixirClient::new(HelixirConfig::default()).expect("test client constructs"));
    let old_limits = FastThinkLimits {
        max_thoughts: 11,
        ..FastThinkLimits::default()
    };
    let manager = FastThinkManager::new(Arc::clone(&client), old_limits);
    manager
        .start_thinking("old", "before reload", None)
        .expect("old session starts");

    let new_limits = FastThinkLimits {
        max_thoughts: 23,
        ..FastThinkLimits::default()
    };
    manager.update_runtime(client, new_limits);
    manager
        .start_thinking("new", "after reload", None)
        .expect("new session starts");

    assert_eq!(manager.session_max_thoughts("old", None).unwrap(), 11);
    assert_eq!(manager.session_max_thoughts("new", None).unwrap(), 23);
    assert_eq!(manager.max_thoughts(), 23);
}

#[test]
fn bound_session_rejects_cross_principal_lifecycle_operations() {
    let client =
        Arc::new(HelixirClient::new(HelixirConfig::default()).expect("test client constructs"));
    let manager = FastThinkManager::new(client, FastThinkLimits::default());
    manager
        .start_thinking("private", "secret analysis", Some("alice"))
        .expect("session starts");

    assert!(matches!(
        manager.get_session_status("private", Some("mallory")),
        Err(FastThinkError::Unauthorized)
    ));
    assert!(matches!(
        manager.add_thought(
            "private",
            Some("mallory"),
            "tamper",
            ThoughtType::Reasoning,
            None,
            None,
        ),
        Err(FastThinkError::Unauthorized)
    ));
    assert!(matches!(
        manager.discard("private", Some("mallory")),
        Err(FastThinkError::Unauthorized)
    ));

    let status = manager
        .get_session_status("private", Some("alice"))
        .expect("owner still retains session");
    assert_eq!(status.thought_count, 1);
}

#[test]
fn recalled_entries_match_inserted_thoughts_and_allow_selective_evidence() {
    let limits = FastThinkLimits::default();
    let mut session = ThinkingSession::new("mapping", Some("codex"));
    let root = session
        .add_thought("root", ThoughtType::Initial, None, None, &limits)
        .unwrap();
    let memory = |id: &str, text: &str| crate::core::helixir_client::SearchResult {
        id: id.into(),
        content: text.into(),
        score: 0.9,
        created_at: "2026-11-05T00:00:00Z".into(),
        metadata: HashMap::from([
            ("superseded".into(), serde_json::json!(true)),
            ("user_id".into(), serde_json::json!("Codex")),
        ]),
    };
    let facts = session_ops::insert_recalled_facts(
        &mut session,
        vec![
            memory("zephyr", "Zephyr pool result"),
            memory("kestrel", "Kestrel migration"),
        ],
        root,
        &limits,
        false,
    )
    .unwrap();
    for fact in &facts {
        let thought = session
            .get_thought(NodeIndex::new(fact.thought_idx))
            .unwrap();
        assert_eq!(
            thought.source_memory_id.as_deref(),
            Some(fact.memory_id.as_str())
        );
        assert_eq!(thought.content, fact.content);
        assert_eq!(fact.metadata["superseded"], true);
        assert!(!fact.weak_evidence && !fact.content_truncated);
        assert_eq!(
            serde_json::to_value(fact).unwrap()["thought_idx"],
            fact.thought_idx
        );
    }
    session
        .add_conclusion(
            "pool policy",
            &[NodeIndex::new(facts[0].thought_idx)],
            &limits,
        )
        .unwrap();
    assert_eq!(session.get_conclusion_evidence_ids(), vec!["zephyr"]);
}

#[test]
fn recall_response_bounds_unicode_content_reserves_space_and_labels_weakness() {
    let limits = FastThinkLimits {
        max_thoughts: 4,
        conclude_reserve: 2,
        ..Default::default()
    };
    let mut session = ThinkingSession::new("bounded", Some("codex"));
    let root = session
        .add_thought("root", ThoughtType::Initial, None, None, &limits)
        .unwrap();
    let memory = crate::core::helixir_client::SearchResult {
        id: "source".into(),
        content: "я".repeat(5000),
        score: 0.5,
        created_at: String::new(),
        metadata: HashMap::new(),
    };
    let facts = session_ops::insert_recalled_facts(
        &mut session,
        vec![memory.clone(), memory],
        root,
        &limits,
        true,
    )
    .unwrap();
    assert_eq!(facts.len(), 1);
    assert!(facts[0].content_truncated && facts[0].weak_evidence);
    assert!(facts[0].content.starts_with("[weak recall"));
    assert_eq!(facts[0].content.chars().filter(|c| *c == 'я').count(), 4096);
    assert_eq!(session.thought_count(), 2);
}

#[tokio::test]
async fn detailed_recall_rejects_another_actor_before_search() {
    let client = Arc::new(HelixirClient::new(HelixirConfig::default()).unwrap());
    let manager = FastThinkManager::new(client, FastThinkLimits::default());
    let root = manager
        .start_thinking("owned", "private", Some("codex"))
        .unwrap();
    assert!(matches!(
        manager
            .recall_with_evidence_as("owned", "query", root, Some("mallory"), "mallory", "Codex")
            .await,
        Err(FastThinkError::Unauthorized)
    ));
    assert_eq!(
        manager
            .get_session_status("owned", Some("codex"))
            .unwrap()
            .thought_count,
        1
    );
}
