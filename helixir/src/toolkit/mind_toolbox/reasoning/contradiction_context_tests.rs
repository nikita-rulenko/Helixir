use super::*;
use crate::llm::providers::base::{LlmMetadata, LlmProvider, LlmProviderError};
use std::sync::{Arc, Mutex};

struct Provider {
    response: Option<String>,
    calls: Mutex<Vec<serde_json::Value>>,
}

#[async_trait::async_trait]
impl LlmProvider for Provider {
    async fn generate(
        &self,
        system: &str,
        user: &str,
        format: Option<&str>,
    ) -> Result<(String, LlmMetadata), LlmProviderError> {
        assert!(system.contains("SAME concrete entity/project/person"));
        assert!(system.contains("configuration"));
        assert_eq!(format, Some("json_object"));
        self.calls
            .lock()
            .unwrap()
            .push(serde_json::from_str(user).unwrap());
        self.response
            .clone()
            .map(|response| (response, LlmMetadata::default()))
            .ok_or_else(|| LlmProviderError::Provider("synthetic outage".into()))
    }
    fn provider_name(&self) -> &str {
        "fixture"
    }
    fn model_name(&self) -> &str {
        "fixture"
    }
}

fn relation(route: &str, kind: ReasoningType, left: &str, right: &str) -> ReasoningRelation {
    ReasoningRelation {
        relation_id: "synthetic".into(),
        peer_memory_id: String::new(),
        peer_memory_content: String::new(),
        from_memory_id: "new".into(),
        to_memory_id: "old".into(),
        from_memory_content: left.into(),
        to_memory_content: right.into(),
        relation_type: kind,
        strength: 90,
        reasoning_id: Some(route.into()),
    }
}

fn engine(provider: Option<Arc<Provider>>) -> ReasoningEngine {
    ReasoningEngine::new(
        Arc::new(crate::db::HelixClient::new("127.0.0.1", 1).unwrap()),
        provider.map(|p| p as Arc<dyn LlmProvider>),
        10,
    )
}

#[test]
fn verdicts_require_all_conditions_and_unambiguous_pair_mapping() {
    let yes = r#"{"pair":0,"same_subject":true,"same_context":true,"incompatible":true}"#;
    assert_eq!(
        accepted_pairs(&format!("{{\"verdicts\":[{yes}]}}"), 1),
        HashSet::from([0])
    );
    for bad in [
        "not json",
        "{}",
        r#"{"verdicts":[{"pair":0}]}"#,
        r#"{"verdicts":[{"pair":0,"same_subject":false,"same_context":true,"incompatible":true}]}"#,
        r#"{"verdicts":[{"pair":0,"same_subject":true,"same_context":false,"incompatible":true}]}"#,
        r#"{"verdicts":[{"pair":0,"same_subject":true,"same_context":true,"incompatible":false}]}"#,
    ] {
        assert!(accepted_pairs(bad, 1).is_empty(), "{bad}");
    }
    assert!(accepted_pairs(&format!("{{\"verdicts\":[{yes},{yes}]}}"), 1).is_empty());
    assert!(accepted_pairs(&format!("{{\"verdicts\":[{yes}]}}"), 0).is_empty());
}

#[tokio::test]
async fn both_inference_routes_require_context_and_preserve_genuine_conflicts() {
    for route in ["nli_routed", "llm_inferred"] {
        let provider = Arc::new(Provider {
            response: Some(
                serde_json::json!({"verdicts":[
                    {"pair":0,"same_subject":false,"same_context":false,"incompatible":false},
                    {"pair":1,"same_subject":true,"same_context":false,"incompatible":false},
                    {"pair":2,"same_subject":true,"same_context":true,"incompatible":true},
                    {"pair":3,"same_subject":true,"same_context":true,"incompatible":false}
                ]})
                .to_string(),
            ),
            calls: Mutex::new(vec![]),
        });
        let engine = engine(Some(Arc::clone(&provider)));
        let proposals = [
            relation(
                route,
                ReasoningType::Contradicts,
                "Kestrel checkout p95 latency is 900 ms",
                "Zephyr k6 p95 latency is 90 ms",
            ),
            relation(
                route,
                ReasoningType::Contradicts,
                "Zephyr k6 pool 16 at load 100 gives p95 1200 ms",
                "Zephyr k6 pool 64 at load 100 gives p95 90 ms",
            ),
            relation(
                route,
                ReasoningType::Contradicts,
                "Zephyr run A pool 16 load 100 has p95 exactly 900 ms",
                "Zephyr run A pool 16 load 100 has p95 exactly 90 ms",
            ),
            relation(
                route,
                ReasoningType::Contradicts,
                "Kestrel has 900 ms latency",
                "Kestrel has 900 ms latency because SQLite serializes writers",
            ),
            relation(
                route,
                ReasoningType::Because,
                "Kestrel slowdown",
                "SQLite writer lock",
            ),
        ];
        let filtered = engine.verify_inferred_contradictions(&proposals).await;
        assert_eq!(filtered.len(), 2);
        assert_eq!(
            filtered[0].from_memory_content,
            proposals[2].from_memory_content
        );
        assert_eq!(
            filtered[0].reasoning_id,
            Some(format!("{route}:context_verified"))
        );
        assert_eq!(filtered[1].relation_type, ReasoningType::Because);
        assert_eq!(provider.calls.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn absent_failed_or_malformed_provider_omits_only_inferred_disputes() {
    let proposals = [
        relation("nli_routed", ReasoningType::Contradicts, "a", "b"),
        relation("llm_inferred", ReasoningType::Supports, "a", "b"),
    ];
    for provider in [
        None,
        Some(Arc::new(Provider {
            response: None,
            calls: Mutex::new(vec![]),
        })),
        Some(Arc::new(Provider {
            response: Some("bad JSON".into()),
            calls: Mutex::new(vec![]),
        })),
    ] {
        let filtered = engine(provider)
            .verify_inferred_contradictions(&proposals)
            .await;
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].relation_type, ReasoningType::Supports);
    }
}

#[tokio::test]
async fn no_dispute_costs_no_verification_call_and_batches_are_bounded() {
    let provider = Arc::new(Provider {
        response: Some(r#"{"verdicts":[]}"#.into()),
        calls: Mutex::new(vec![]),
    });
    let engine = engine(Some(Arc::clone(&provider)));
    engine
        .verify_inferred_contradictions(&[relation(
            "llm_inferred",
            ReasoningType::Because,
            "a",
            "b",
        )])
        .await;
    assert!(provider.calls.lock().unwrap().is_empty());
    engine
        .verify_inferred_contradictions(&vec![
            relation(
                "nli_routed",
                ReasoningType::Contradicts,
                "a",
                "b"
            );
            25
        ])
        .await;
    let calls = provider.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .map(|v| v["pairs"].as_array().unwrap().len())
            .collect::<Vec<_>>(),
        vec![12, 12, 1]
    );
}
