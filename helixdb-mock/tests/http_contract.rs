use axum::body::Body;
use axum::body::to_bytes;
use helixdb_mock::config::Config;
use helixdb_mock::server::{AppState, data_router};
use http::{Request, StatusCode};
use tower::ServiceExt;

fn state() -> AppState {
    AppState::new(&Config {
        listen: "127.0.0.1:16969".parse().unwrap(),
        profile: helixdb_mock::profile::Profile::Fast,
        scenario: helixdb_mock::profile::Scenario::Baseline5k,
        seed: 17,
        max_response_bytes: 262_144,
        max_records: 4096,
        trace_path: None,
        admin_listen: None,
    })
    .unwrap()
}

#[tokio::test]
async fn edge_write_requires_both_endpoint_nodes() {
    let state = state();
    let request = Request::post("/addMemoryRelation")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{
                "source_id":"mock-memory-0",
                "target_id":"absent",
                "relation_type":"SUPPORTS",
                "strength":80,
                "created_at":"2026-01-01T00:00:00Z",
                "metadata":"{}"
            }"#,
        ))
        .unwrap();
    let response = data_router(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let request = Request::post("/addMemoryRelation")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{
                "source_id":"mock-memory-0",
                "target_id":"mock-memory-1",
                "relation_type":"SUPPORTS",
                "strength":80,
                "created_at":"2026-01-01T00:00:00Z",
                "metadata":"{}"
            }"#,
        ))
        .unwrap();
    let response = data_router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(body["relation"]["from_node"].is_string());
    assert!(body["relation"]["to_node"].is_string());
    assert!(body["relation"].get("properties").is_none());
}

#[tokio::test]
async fn node_rows_match_flat_v235_transport() {
    let response = data_router(state())
        .oneshot(
            Request::post("/getAllConcepts")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 16_384).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let concept = &body["concepts"][0];
    for field in [
        "id",
        "label",
        "concept_id",
        "name",
        "level",
        "description",
        "parent_id",
    ] {
        assert!(concept.get(field).is_some(), "missing flat field {field}");
    }
    assert!(concept["properties"].is_string());
}

async fn post_pair_request(
    router: &axum::Router,
    query: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let response = router
        .clone()
        .oneshot(
            Request::post(format!("/{query}"))
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 16_384).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn pair_resolution_returns_only_requested_open_edges_and_is_idempotent() {
    use serde_json::json;
    let router = data_router(state());
    for (from, to, resolved) in [(0, 1, 0), (0, 2, 0), (1, 0, 0), (0, 1, 1)] {
        let (status, _) = post_pair_request(
            &router,
            "addMemoryContradiction",
            json!({
                "from_id":format!("mock-memory-{from}"), "to_id":format!("mock-memory-{to}"),
                "resolution":"", "resolved":resolved, "resolution_strategy":""
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    for (from, to) in [(0, 1), (0, 2), (1, 0)] {
        let params = json!({"from_id":format!("mock-memory-{from}"),
            "to_id":format!("mock-memory-{to}"), "strategy":"owner_confirmed"});
        let (status, result) =
            post_pair_request(&router, "resolveMemoryContradictionPair", params.clone()).await;
        assert_eq!(status, StatusCode::OK);
        let updated = result["updated"].as_array().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0]["from_id"], params["from_id"]);
        assert_eq!(updated[0]["to_id"], params["to_id"]);
        assert_eq!(updated[0]["resolved"], 1);
        assert_eq!(updated[0]["resolution_strategy"], "owner_confirmed");
        assert!(updated[0]["from_node"].is_string());
        assert!(updated[0]["to_node"].is_string());
        assert!(updated[0].get("properties").is_none());
        let (status, repeated) =
            post_pair_request(&router, "resolveMemoryContradictionPair", params).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(repeated, json!({"updated":[]}));
    }
}

#[tokio::test]
async fn pair_resolution_rejects_missing_source_and_returns_empty_for_absent_edge() {
    use serde_json::json;
    let router = data_router(state());
    let (status, body) = post_pair_request(
        &router,
        "resolveMemoryContradictionPair",
        json!({
            "from_id":"absent", "to_id":"mock-memory-1", "strategy":"owner_confirmed"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "GRAPH_ERROR");
    let (status, body) = post_pair_request(
        &router,
        "resolveMemoryContradictionPair",
        json!({
            "from_id":"mock-memory-0", "to_id":"absent", "strategy":"owner_confirmed"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"updated":[]}));
}
