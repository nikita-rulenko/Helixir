//! MCP handler regressions with a local, graph-backed-policy response fixture.

use super::*;
use crate::core::{HelixirClient, HelixirConfig};
use std::time::Duration;

#[tokio::test]
async fn invalid_indices_return_mcp_errors_without_changing_session() {
    let policy = json!({
        "config": {"enabled": 1, "migration_state": "active"},
        "groups": [], "assignments": [], "dedup_groups": [], "links": []
    });
    let fixture = axum::Router::new()
        .route(
            "/getRbacConfig",
            axum::routing::post({
                let policy = policy.clone();
                move || {
                    let policy = policy.clone();
                    async move { axum::Json(policy) }
                }
            }),
        )
        .route(
            "/getRbacPolicySnapshot",
            axum::routing::post(move || {
                let policy = policy.clone();
                async move { axum::Json(policy) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let fixture_task = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let server = HelixirMcpServer::new(
        HelixirClient::new(HelixirConfig {
            host: "127.0.0.1".to_string(),
            port: address.port(),
            ..Default::default()
        })
        .unwrap(),
    );
    let sid = "invalid-indices-mcp";
    let actor = Some("codex".to_string());
    server
        .think_start(Parameters(StartThinkingParams {
            actor_id: actor.clone(),
            session_id: sid.to_string(),
            initial_thought: "root".to_string(),
        }))
        .await
        .unwrap();

    for invalid in [1, 999] {
        let error = tokio::time::timeout(
            Duration::from_secs(2),
            server.think_add(Parameters(AddThoughtParams {
                actor_id: actor.clone(),
                session_id: sid.to_string(),
                content: "bad parent".to_string(),
                thought_type: None,
                parent_idx: Some(invalid),
            })),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        for supports in [vec![invalid], vec![0, invalid]] {
            let error = tokio::time::timeout(
                Duration::from_secs(2),
                server.think_conclude(Parameters(ThinkConcludeParams {
                    actor_id: actor.clone(),
                    session_id: sid.to_string(),
                    conclusion: "bad support".to_string(),
                    supporting_idx: Some(supports),
                })),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert_eq!(error.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        }
        let error = server
            .think_recall(Parameters(ThinkRecallParams {
                actor_id: actor.clone(),
                session_id: sid.to_string(),
                parent_idx: invalid,
                user_id: Some("Codex".to_string()),
                query: "must not reach search".to_string(),
            }))
            .await
            .unwrap_err();
        assert_eq!(error.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        let status = server
            .fast_think
            .get_session_status(sid, Some("codex"))
            .unwrap();
        assert_eq!(status.thought_count, 1);
        assert_eq!(
            status.status,
            crate::toolkit::fast_think::SessionStatus::Thinking
        );
    }

    server
        .think_add(Parameters(AddThoughtParams {
            actor_id: actor.clone(),
            session_id: sid.to_string(),
            content: "valid next request".to_string(),
            thought_type: None,
            parent_idx: Some(0),
        }))
        .await
        .unwrap();
    server
        .think_conclude(Parameters(ThinkConcludeParams {
            actor_id: actor,
            session_id: sid.to_string(),
            conclusion: "still responsive".to_string(),
            supporting_idx: Some(vec![0, 1]),
        }))
        .await
        .unwrap();
    let status = server
        .fast_think
        .get_session_status(sid, Some("codex"))
        .unwrap();
    assert_eq!(status.thought_count, 3);
    assert!(status.has_conclusion);
    fixture_task.abort();
}
