use super::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[test]
fn active_query_filters_both_directions_but_history_remains_unfiltered() {
    let queries = include_str!("../../../../schema/queries.hx");
    let active = queries
        .split("QUERY getMemoryContradictions(memory_id: String)")
        .nth(1)
        .unwrap()
        .split("QUERY ")
        .next()
        .unwrap();
    assert!(active.contains("OutE<CONTRADICTS>::WHERE(_::{resolved}::EQ(0))::ToN"));
    assert!(active.contains("InE<CONTRADICTS>::WHERE(_::{resolved}::EQ(0))::FromN"));
    let history = queries
        .split("QUERY getMemoryContradictionsFull(memory_id: String)")
        .nth(1)
        .unwrap()
        .split("QUERY ")
        .next()
        .unwrap();
    assert!(!history.contains("WHERE(_::{resolved}"));
}

#[tokio::test]
async fn cached_controversy_refresh_removes_settled_but_keeps_another_open_dispute() {
    let resolved = Arc::new(AtomicBool::new(false));
    let fixture=axum::Router::new().route("/getMemoryContradictions",axum::routing::post({
        let resolved=Arc::clone(&resolved);
        move |axum::Json(request):axum::Json<serde_json::Value>| {
            let resolved=resolved.load(Ordering::SeqCst);
            async move {
                let peers=if request["memory_id"]=="mixed" || !resolved {
                    vec![json!({"memory_id":"open-peer","user_id":"other","content":"still disputed"})]
                } else { vec![] };
                axum::Json(json!({"contradicts_in":peers,"contradicts_out":[]}))
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let client = Arc::new(HelixClient::new("127.0.0.1", address.port()).unwrap());
    let stale = SearchEngine::fetch_controversy_static(&client, "settled", "reader")
        .await
        .unwrap();
    assert!(stale.is_some());
    let mut cached: Vec<_> = ["settled", "mixed"]
        .into_iter()
        .map(|id| super::super::types::UnifiedSearchResult {
            memory_id: id.into(),
            internal_id: None,
            content: String::new(),
            score: 0.9,
            method: "fixture".into(),
            metadata: Default::default(),
            created_at: String::new(),
            user_count: Some(1),
            controversy: stale.clone(),
        })
        .collect();
    // Simulate the cached projection after resolution by another process.
    resolved.store(true, Ordering::SeqCst);
    SearchEngine::refresh_cached_controversies(&client, &mut cached, "reader").await;
    assert!(cached[0].controversy.is_none());
    assert_eq!(
        cached[1]
            .controversy
            .as_ref()
            .unwrap()
            .conflicting_memory_id,
        "open-peer"
    );
    server.abort();
}
