//! #96 Lever 2 guard: the NLI edge router builds a typed SUPPORTS edge with
//! NO working LLM at all — the amplifier thesis in one test. A weak (here:
//! dead) model still gets a reasoning graph, because the router types the
//! entailment pair locally before the LLM would ever be consulted.
//!
//! Skips (with a message) when the NLI model is not installed — release
//! artifacts are lean by design.
//!
//! ```text
//! HELIX_E2E=1 HELIXIR_RETRIEVAL_PROFILE=algo_opt HELIX_LLM_API_KEY=dead-key-on-purpose \
//!   cargo test -p helixir --test nli_route_e2e -- --ignored --nocapture
//! ```

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use helixir::core::HelixirClient;
use helixir::core::config::WriteConfig;
use helixir::llm::extractor::ExtractedMemory;
use helixir::llm::nli::{NliJudge, NliLabel};

mod common;

fn atom(text: &str) -> ExtractedMemory {
    ExtractedMemory {
        text: text.to_string(),
        memory_type: "fact".to_string(),
        certainty: 90,
        importance: 60,
        entities: vec![],
        context: None,
    }
}

#[tokio::test]
#[ignore = "needs HELIX_E2E=1 + live HelixDB + embeddings + the NLI model (no LLM needed)"]
async fn nli_routes_a_typed_edge_with_a_dead_llm() {
    assert_eq!(std::env::var("HELIX_E2E").unwrap_or_default(), "1");

    {
        let model_dir = NliJudge::default_dir();
        if !model_dir.join("model.onnx").exists() {
            println!("SKIP: NLI model not installed at {}", model_dir.display());
            return;
        }

        let client = HelixirClient::from_env().expect("client");
        client.initialize().await.expect("init");
        let actor = common::e2e_actor();
        let group = common::e2e_group();

        let run = format!(
            "{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let user = format!("nliroute_{}", &run[..10]);

        // Entailment remains local and model-free. Inferred CONTRADICTS now
        // requires semantic context verification (#184), so a dead LLM must
        // not manufacture disputes. Keep this oracle on the SUPPORTS path its
        // module contract promises, using a plain specific -> general pair.
        // The fresh E2E database provides isolation; the unique user only
        // distinguishes provenance. An opaque run nonce in the model input can
        // distort the NLI classification.
        let a = "A man is playing a guitar.".to_string();
        let b = "A man is playing an instrument.".to_string();

        // Qualify the fixture against the exact installed model before writing
        // fixture facts. Mirror the router's direction order so a future model
        // change fails as a clear fixture precondition, not as a missing edge.
        let mut judge = NliJudge::load(&model_dir).expect("load NLI fixture precondition model");
        let first = judge
            .classify(&b, &a)
            .expect("classify general -> specific fixture direction");
        let (label, scores) = if first.0 == NliLabel::Neutral {
            judge
                .classify(&a, &b)
                .expect("classify specific -> general fixture direction")
        } else {
            first
        };
        let min_prob = WriteConfig::default().nli_route_min_prob;
        assert_eq!(
            label,
            NliLabel::Entailment,
            "NLI fixture precondition must route entailment; got {label:?} with scores {scores:?}"
        );
        assert!(
            scores[1] >= min_prob,
            "NLI fixture precondition entailment confidence {} is below production threshold {min_prob}",
            scores[1]
        );
        drop(judge);

        let r1 = client
            .add_prepared_as_in_group(
                &actor,
                vec![atom(&a)],
                &user,
                None,
                Some("e2e-nli"),
                Some(&group),
            )
            .await
            .expect("first write");
        assert_eq!(r1.memories_added, 1);
        tokio::time::sleep(Duration::from_secs(2)).await; // snapshot lag

        let r2 = client
            .add_prepared_as_in_group(
                &actor,
                vec![atom(&b)],
                &user,
                None,
                Some("e2e-nli"),
                Some(&group),
            )
            .await
            .expect("second write");
        assert_eq!(
            r2.memories_added, 1,
            "the restatement must ADD (not dedup) for the edge to matter: {r2:?}"
        );
        assert!(
            r2.relations_created >= 1,
            "NLI must route at least one typed edge with a dead LLM (relations_created={}) — \
             the amplifier contract: a graph even for a model that can't reason",
            r2.relations_created
        );
        assert!(
            common::db_edge_types_out(&r2.memory_ids[0])
                .iter()
                .any(|edge| edge == "SUPPORTS"),
            "local entailment must persist SUPPORTS"
        );

        println!(
            "==== nli_route_e2e ====\n{} relation(s) created with a dead LLM key",
            r2.relations_created
        );
    }
}
