use super::*;
use crate::toolkit::fast_think::limits::FastThinkLimits;
use crate::toolkit::fast_think::models::{ThoughtEdge, ThoughtType};

/// Only recalls in the conclusion's supporting subtree are evidence — a
/// broad exploratory recall on an unrelated branch must NOT become
/// SUPPORTS provenance (the inflation observed live: ~105 edges).
#[test]
fn evidence_excludes_unrelated_recalls() {
    let limits = FastThinkLimits::default();
    let mut s = ThinkingSession::new("t", None);
    let root = s
        .add_thought("pick a policy", ThoughtType::Initial, None, None, &limits)
        .unwrap();
    let obs = s
        .add_thought(
            "outages are short",
            ThoughtType::Observation,
            Some(root),
            Some(ThoughtEdge::LeadsTo),
            &limits,
        )
        .unwrap();
    let used = s
        .add_recalled_thought("queue fact", "mem_used", 0.9, obs, &limits)
        .unwrap();
    let _ = used;
    // Unrelated branch with its own recall.
    let side = s
        .add_thought(
            "tangent",
            ThoughtType::Question,
            Some(root),
            Some(ThoughtEdge::LeadsTo),
            &limits,
        )
        .unwrap();
    s.add_recalled_thought("noise fact", "mem_noise", 0.9, side, &limits)
        .unwrap();

    s.add_conclusion("backoff with jitter", &[obs], &limits)
        .unwrap();

    let ev = s.get_conclusion_evidence_ids();
    assert!(
        ev.contains(&"mem_used".to_string()),
        "supporting recall kept: {ev:?}"
    );
    assert!(
        !ev.contains(&"mem_noise".to_string()),
        "unrelated recall must be excluded: {ev:?}"
    );
}

#[test]
fn selected_recall_does_not_pull_in_siblings_or_fall_back_to_all() {
    let limits = FastThinkLimits::default();
    for selected in [true, false] {
        let mut s = ThinkingSession::new("selective", None);
        let root = s
            .add_thought("root", ThoughtType::Initial, None, None, &limits)
            .unwrap();
        let used = s
            .add_recalled_thought("Zephyr measurement", "used", 0.9, root, &limits)
            .unwrap();
        s.add_recalled_thought("unrelated Kestrel fact", "noise", 0.9, root, &limits)
            .unwrap();
        let supports = if selected { vec![used] } else { vec![] };
        s.add_conclusion("conclusion", &supports, &limits).unwrap();
        assert_eq!(
            s.get_conclusion_evidence_ids(),
            if selected {
                vec!["used".to_string()]
            } else {
                vec![]
            }
        );
    }
}

#[test]
fn bound_session_rejects_a_different_actor() {
    let s = ThinkingSession::new("secured", Some("alice"));
    assert!(s.authorize_actor(Some("alice")).is_ok());
    assert!(matches!(
        s.authorize_actor(Some("mallory")),
        Err(FastThinkError::Unauthorized)
    ));
    assert!(matches!(
        s.authorize_actor(None),
        Err(FastThinkError::Unauthorized)
    ));

    let legacy = ThinkingSession::new("legacy", None);
    assert!(legacy.authorize_actor(None).is_ok());
    assert!(matches!(
        legacy.authorize_actor(Some("alice")),
        Err(FastThinkError::Unauthorized)
    ));
}

#[test]
fn invalid_indices_leave_session_unchanged_and_allow_recovery() {
    let limits = FastThinkLimits::default();
    let mut session = ThinkingSession::new("invalid-indices", Some("codex"));
    let root = session
        .add_thought("root", ThoughtType::Initial, None, None, &limits)
        .unwrap();
    // The next vacant slot is particularly dangerous: inserting the new
    // thought first would make this invalid input refer to itself.
    let vacant = NodeIndex::new(session.graph.node_count());
    let missing = NodeIndex::new(999);
    let last_activity = session.last_activity;

    for invalid in [vacant, missing] {
        let result = session.add_thought(
            "invalid parent",
            ThoughtType::Reasoning,
            Some(invalid),
            None,
            &limits,
        );
        assert!(matches!(result, Err(FastThinkError::ThoughtNotFound)));
        for supports in [vec![invalid], vec![root, invalid]] {
            assert!(matches!(
                session.add_conclusion("invalid support", &supports, &limits),
                Err(FastThinkError::ThoughtNotFound)
            ));
        }
        assert_eq!(session.graph.node_count(), 1);
        assert_eq!(session.graph.edge_count(), 0);
        assert_eq!(session.status, SessionStatus::Thinking);
        assert_eq!(session.last_activity, last_activity);
        assert_eq!(session.current_depth, 0);
    }

    let thought = session
        .add_thought("valid", ThoughtType::Reasoning, Some(root), None, &limits)
        .unwrap();
    session
        .add_conclusion("recovered", &[root, thought], &limits)
        .unwrap();
    assert_eq!(session.status, SessionStatus::Decided);
    assert_eq!(session.graph.node_count(), 3);
    assert_eq!(session.graph.edge_count(), 3);
}
