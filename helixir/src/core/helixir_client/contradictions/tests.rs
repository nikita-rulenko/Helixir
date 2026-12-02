//! Model-free facade regressions using real graph-policy response projections.

use super::*;
use crate::core::HelixirConfig;
use std::sync::{Arc, Mutex, atomic::Ordering};

#[derive(Default)]
struct Graph {
    mutations: Vec<String>,
    closed: bool,
    target_owner: Option<String>,
    target_group: Option<String>,
    protected_source: Option<String>,
    immutable: i64,
    missing: bool,
    missing_pair: bool,
    malformed_scope: bool,
}

struct Fixture {
    client: HelixirClient,
    graph: Arc<Mutex<Graph>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn policy() -> Value {
    let mut assignments = vec![json!({"subject_id":"admin", "role":"admin", "group_id":""})];
    for (user, role, group) in [
        ("worker", "worker", "g"),
        ("peer", "worker", "g"),
        ("viewer", "viewer", "g"),
        ("moderator", "moderator", "g"),
        ("foreign", "groupadmin", "other"),
        ("lead", "groupadmin", "g"),
        ("lead", "groupadmin", "other"),
    ] {
        assignments.push(json!({"subject_id":user, "role":role, "group_id":group}));
    }
    json!({"config":{"enabled":1,"migration_state":"active"},
        "groups":[{"group_id":"g"},{"group_id":"other"}],
        "assignments":assignments,"dedup_groups":[],"links":[]})
}

impl Fixture {
    async fn new() -> Self {
        let graph = Arc::new(Mutex::new(Graph::default()));
        let app = axum::Router::new().fallback(axum::routing::post({
            let graph = Arc::clone(&graph);
            move |uri: axum::http::Uri, axum::Json(body): axum::Json<Value>| {
                let graph = Arc::clone(&graph);
                async move {
                    let mut state = graph.lock().unwrap();
                    let value = match uri.path() {
                        "/getRbacConfig" | "/getRbacPolicySnapshot" => policy(),
                        "/getMemory" => {
                            let id = body["memory_id"].as_str().unwrap();
                            if state.missing { json!({"memory":null}) } else {
                                let target = id == "to";
                                json!({"memory": {
                                    "id":format!("physical-{id}"), "memory_id":id,
                                    "user_id":if target { state.target_owner.as_deref().unwrap_or("worker") } else { "worker" },
                                    "immutable":if target {state.immutable} else {0},
                                    "source":if target {state.protected_source.as_deref().unwrap_or("manual")} else {"manual"}
                                }})
                            }
                        }
                        "/getMemoryRbacScopesBatch" => {
                            let ids = body["memory_ids"].as_array().unwrap();
                            let memories = ids.iter().map(|id| {
                                json!({"id":format!("physical-{}",id.as_str().unwrap()),"memory_id":id,"rbac_scope":""})
                            }).collect::<Vec<_>>();
                            let links = if state.malformed_scope { vec![] } else {
                                ids.iter().map(|id| {
                                    let group = if id == "to" {state.target_group.as_deref().unwrap_or("g")} else {"g"};
                                    json!({"from_node":format!("physical-{}",id.as_str().unwrap()),"to_node":format!("group-{group}")})
                                }).collect::<Vec<_>>()
                            };
                            json!({"memories":memories,"group_links":links,
                                "groups":[{"id":"group-g","group_id":"g"},{"id":"group-other","group_id":"other"}],
                                "dedup_links":[],"dedup_groups":[]})
                        }
                        "/getMemoryContradictionsFull" => json!({"out_edges":[
                            {"to_node":if state.missing_pair {"physical-third"} else {"physical-to"}, "resolved":if state.closed {1} else {0}},
                            {"to_node":"physical-unrelated", "resolved":0}
                        ]}),
                        "/resolveMemoryContradictionPair" => {
                            assert_eq!(body["from_id"], "from");
                            assert_eq!(body["to_id"], "to");
                            state.mutations.push(uri.path().into());
                            state.closed = true;
                            json!({"updated":[{"to_node":"physical-to","resolved":1}]})
                        }
                        "/addMutableMemorySupersession" => {
                            state.mutations.push(uri.path().into());
                            json!({"supersedes":{"id":"history-edge"}})
                        }
                        other => panic!("unexpected request (including model/precedent I/O): {other}"),
                    };
                    axum::Json(value)
                }
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut config = HelixirConfig {
            host: "127.0.0.1".into(),
            port,
            llm_provider: "deepseek".into(),
            llm_api_key: Some("synthetic-dead-key".into()),
            llm_base_url: Some(format!("http://127.0.0.1:{port}/forbidden-model")),
            llm_fallback_enabled: false,
            ..Default::default()
        };
        config.write.rule_propose_after = 0;
        // `max` is total attempts, not retries after the first request.
        config.retry.max = 1;
        let client = HelixirClient::new(config).unwrap();
        // This fixture starts after process initialization. No bootstrap or
        // model side effects are needed to exercise the real facade/authorizer.
        client.is_initialized.store(true, Ordering::Release);
        Self {
            client,
            graph,
            server,
        }
    }

    fn mutations(&self) -> Vec<String> {
        self.graph.lock().unwrap().mutations.clone()
    }
}

#[test]
fn strategy_aliases_remain_compatible_and_invalid_verdicts_are_rejected() {
    for (input, expected) in [
        (" Confirmed ", "owner_confirmed"),
        ("retract", "owner_retracted"),
        ("coexist", "coexist_preference"),
    ] {
        assert_eq!(contradiction_strategy(input), Some(expected));
    }
    assert_eq!(contradiction_strategy("delete"), None);
}

#[test]
fn domains_require_one_real_scope_not_missing_or_unscoped_metadata() {
    let domains =
        |a: &str, b: &str| HashMap::from([("a".into(), a.into()), ("b".into(), b.into())]);
    assert!(same_security_domain(
        &domains("group:default", "rbac:group:default"),
        "a",
        "b"
    ));
    assert!(same_security_domain(
        &domains("dedup:d", "rbac:dedup:d"),
        "a",
        "b"
    ));
    for (a, b) in [
        ("group:g", "group:other"),
        ("unscoped", "unscoped"),
        ("invalid:groups:g,x", "invalid:groups:g,x"),
        ("group:", "group:"),
    ] {
        assert!(!same_security_domain(&domains(a, b), "a", "b"));
    }
    assert!(!same_security_domain(&HashMap::new(), "a", "b"));
}

#[test]
fn open_pair_uses_physical_endpoint_not_public_memory_id_or_sibling_edge() {
    let graph = json!({"out_edges":[{"to_node":"physical-to","resolved":0}]});
    assert!(has_open_pair(&graph, "physical-to").unwrap());
    assert!(!has_open_pair(&graph, "to").unwrap());
    assert!(
        !has_open_pair(
            &json!({"out_edges":[{"to_node":"physical-to","resolved":1}]}),
            "physical-to"
        )
        .unwrap()
    );
    assert!(has_open_pair(&json!({}), "physical-to").is_err());
}

#[tokio::test]
async fn denied_roles_and_foreign_groups_never_mutate_disputes_or_history() {
    let fixture = Fixture::new().await;
    for actor in ["viewer", "foreign", "unknown", ""] {
        for verdict in ["confirm", "retract", "preference"] {
            let error = fixture
                .client
                .resolve_contradiction_as(actor, "from", "to", verdict)
                .await
                .unwrap_err();
            assert!(error.to_string().contains("RBAC denied"), "{error}");
            assert!(fixture.mutations().is_empty());
        }
    }
    assert!(
        fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "confirm")
            .await
            .unwrap()
            .resolved
    );
}

#[tokio::test]
async fn worker_cannot_use_a_readable_peers_record_as_a_write_target() {
    let fixture = Fixture::new().await;
    fixture.graph.lock().unwrap().target_owner = Some("peer".into());
    let error = fixture
        .client
        .resolve_contradiction_as("worker", "from", "to", "retract")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("RBAC denied"), "{error}");
    assert!(fixture.mutations().is_empty());
    assert!(
        fixture
            .client
            .resolve_contradiction_as("moderator", "from", "to", "preference")
            .await
            .unwrap()
            .resolved
    );
}

#[tokio::test]
async fn even_multi_group_leads_cannot_bridge_two_security_domains() {
    let fixture = Fixture::new().await;
    {
        let mut graph = fixture.graph.lock().unwrap();
        graph.target_group = Some("other".into());
        graph.target_owner = Some("foreign".into());
    }
    for actor in ["lead", "admin"] {
        let error = fixture
            .client
            .resolve_contradiction_as(actor, "from", "to", "retract")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("cross-domain"), "{error}");
        assert!(fixture.mutations().is_empty());
    }
}

#[tokio::test]
async fn authorized_pair_is_idempotent_and_does_not_call_bulk_resolution() {
    let fixture = Fixture::new().await;
    assert!(
        fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "confirm")
            .await
            .unwrap()
            .resolved
    );
    assert!(
        !fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "confirm")
            .await
            .unwrap()
            .resolved
    );
    assert_eq!(fixture.mutations(), ["/resolveMemoryContradictionPair"]);
}

#[tokio::test]
async fn nonexistent_pair_does_not_create_supersession_or_resolve_siblings() {
    let fixture = Fixture::new().await;
    fixture.graph.lock().unwrap().missing_pair = true;
    assert!(
        !fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "retract")
            .await
            .unwrap()
            .resolved
    );
    assert!(fixture.mutations().is_empty());
}

#[tokio::test]
async fn missing_memories_are_private_for_non_admin_and_harmless_for_admin() {
    let fixture = Fixture::new().await;
    fixture.graph.lock().unwrap().missing = true;
    assert!(
        fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "confirm")
            .await
            .is_err()
    );
    assert!(
        !fixture
            .client
            .resolve_contradiction_as("admin", "from", "to", "confirm")
            .await
            .unwrap()
            .resolved
    );
    assert!(fixture.mutations().is_empty());
}

#[tokio::test]
async fn charter_protection_is_checked_before_any_retract_mutation() {
    for (source, immutable) in [("raw_input", 0), ("manual", 1)] {
        let fixture = Fixture::new().await;
        {
            let mut graph = fixture.graph.lock().unwrap();
            graph.protected_source = Some(source.into());
            graph.immutable = immutable;
        }
        let error = fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "retract")
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("protected by charter"),
            "{error}"
        );
        assert!(fixture.mutations().is_empty());
        assert!(
            fixture
                .client
                .resolve_contradiction_as("worker", "from", "to", "preference")
                .await
                .unwrap()
                .resolved
        );
    }
}

#[tokio::test]
async fn valid_retract_writes_history_before_retiring_only_the_pair() {
    let fixture = Fixture::new().await;
    assert!(
        fixture
            .client
            .resolve_contradiction_as("worker", "from", "to", "retract")
            .await
            .unwrap()
            .resolved
    );
    assert_eq!(
        fixture.mutations(),
        [
            "/addMutableMemorySupersession",
            "/resolveMemoryContradictionPair"
        ]
    );
}

#[tokio::test]
async fn malformed_scope_and_invalid_input_cannot_reach_mutations() {
    let fixture = Fixture::new().await;
    fixture.graph.lock().unwrap().malformed_scope = true;
    for actor in ["worker", "admin"] {
        assert!(
            fixture
                .client
                .resolve_contradiction_as(actor, "from", "to", "confirm")
                .await
                .is_err()
        );
    }
    for (from, to, verdict) in [
        ("from", "from", "confirm"),
        ("", "to", "confirm"),
        ("from", "to", "delete"),
    ] {
        assert!(
            fixture
                .client
                .resolve_contradiction_as("admin", from, to, verdict)
                .await
                .is_err()
        );
    }
    assert!(fixture.mutations().is_empty());
}
