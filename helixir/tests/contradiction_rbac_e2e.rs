//! #192: real MCP denial, directed-pair updates and charter history integrity.
//! Synthetic rows are seeded through the global-admin fixture surface; no LLM
//! generation is needed. Run only on an explicitly disposable database.

mod common;

use common::McpClient;
use helixir::core::{HelixirClient, Role};
use serde_json::{Value, json};

fn snapshot(from: &str, targets: &[String]) -> Value {
    json!({
        "disputes":common::db_query("getMemoryContradictionsFull", &json!({"memory_id":from})),
        "history":targets.iter().map(|id| common::db_query("getSupersededMemories",&json!({"memory_id":id}))).collect::<Vec<_>>(),
        "nodes":common::db_query("getSchemaNodeCensus",&json!({})),
        "edges":common::db_query("getSchemaEdgeCensus",&json!({}))
    })
}

async fn seed(
    client: &HelixirClient,
    admin: &str,
    owner: &str,
    group: &str,
    id: &str,
    source: &str,
    immutable: i64,
) {
    let now = chrono::Utc::now().to_rfc3339();
    client
        .admin_as(admin)
        .await
        .unwrap()
        .db()
        .execute_query::<Value, _>(
            "addMemoryKeyedScopedProtected",
            &json!({
                "memory_id":id,"content_key":id,"rbac_scope":format!("rbac:group:{group}"),
                "user_id":owner,"content":format!("synthetic contradiction fixture {id}"),
                "memory_type":"fact","certainty":95,"importance":50,
                "created_at":now,"updated_at":now,"valid_from":now,"context_tags":"test-192",
                "source":source,"metadata":"{}","immutable":immutable
            }),
        )
        .await
        .expect("seed authorized synthetic fixture");
    client
        .rbac()
        .link_memory_to_group(id, Some(group), admin)
        .await
        .unwrap();
}

fn resolved(from: &str, target: &str) -> i64 {
    let row = common::db_query("getMemory", &json!({"memory_id":target}));
    let primary_id = row["memory"]["id"].as_str().unwrap();
    let graph = common::db_query("getMemoryContradictionsFull", &json!({"memory_id":from}));
    graph["out_edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|edge| edge["to_node"] == primary_id)
        .expect("edge remains in history")["resolved"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
#[ignore = "needs HELIX_E2E=1, disposable current-schema DB, enabled RBAC and helixir-mcp"]
async fn contradiction_resolution_is_authorized_pair_scoped_and_non_destructive() {
    assert_eq!(std::env::var("HELIX_E2E").unwrap_or_default(), "1");
    assert_eq!(
        std::env::var("HELIXIR_E2E_DISPOSABLE").unwrap_or_default(),
        "1",
        "This fixture must never run against a production database"
    );
    let admin = common::e2e_actor();
    let client = HelixirClient::from_env().unwrap();
    client.initialize().await.unwrap();
    let rbac = client.rbac();
    let initial = rbac.snapshot().await.unwrap();
    assert!(initial.enabled && initial.is_admin(&admin));
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let group = format!("review_a_{suffix}");
    let other = format!("review_b_{suffix}");
    let worker = format!("review_worker_{suffix}");
    let peer = format!("review_peer_{suffix}");
    let viewer = format!("review_viewer_{suffix}");
    let foreign = format!("review_foreign_{suffix}");
    let lead = format!("review_lead_{suffix}");
    let moderator = format!("review_moderator_{suffix}");
    let grants = [
        (&worker, Role::Worker, &group),
        (&peer, Role::Worker, &group),
        (&viewer, Role::Viewer, &group),
        (&foreign, Role::Worker, &other),
        (&lead, Role::GroupAdmin, &group),
        (&lead, Role::GroupAdmin, &other),
        (&moderator, Role::Moderator, &group),
    ];
    let users = [&worker, &peer, &viewer, &foreign, &lead, &moderator];
    let from = format!("review_from_{suffix}");
    let targets = (0..7)
        .map(|n| format!("review_to_{n}_{suffix}"))
        .collect::<Vec<_>>();
    common::with_cleanup(async {
        for id in [&group,&other] {rbac.create_group_as(id,id,"#192 synthetic fixture",&admin).await.unwrap();}
        for user in users {rbac.grant(user,Role::Worker,Some("onboarding"),&admin).await.unwrap();}
        for (user,role,id) in grants {rbac.grant(user,role,Some(id),&admin).await.unwrap();}
        seed(&client,&admin,&worker,&group,&from,"manual",0).await;
        for (index,id) in targets.iter().enumerate() {
            let (owner,id_group,source,immutable) = match index {
                2 => (&peer,&group,"manual",0),
                3 => (&foreign,&other,"manual",0),
                4 => (&worker,&group,"raw_input",0),
                5 => (&worker,&group,"manual",1),
                _ => (&worker,&group,"manual",0),
            };
            seed(&client,&admin,owner,id_group,id,source,immutable).await;
            if index != 6 {
                // The foreign edge is deliberate admin-seeded historical
                // corruption: a valid pair must not drain it as a sibling.
                client.admin_as(&admin).await.unwrap().tooling()
                    .record_contradiction(&from,id,"fixture").await.unwrap();
            }
        }
        let (mut mcp,_) = McpClient::spawn();
        let before = snapshot(&from,&targets);
        for (actor,target) in [(&viewer,&targets[0]),(&foreign,&targets[0]),
            (&worker,&targets[2]),(&lead,&targets[3])] {
            for verdict in ["confirm","retract","preference"] {
                mcp.call_tool_expect_error("resolve_contradiction",json!({
                    "actor_id":actor,"from_id":from,"to_id":target,"resolution":verdict
                }));
                assert_eq!(snapshot(&from,&targets),before,"denied request changed graph");
            }
        }
        mcp.call_tool_expect_error("resolve_contradiction",json!({
            "actor_id":null,"from_id":from,"to_id":targets[0],"resolution":"confirm"
        }));
        assert_eq!(snapshot(&from,&targets),before,"missing actor mutated graph");
        let (missing,_) = mcp.call_tool("resolve_contradiction",json!({
            "actor_id":worker,"from_id":from,"to_id":targets[6],"resolution":"retract"
        }));
        assert_eq!(missing["resolved"],false);
        assert_eq!(snapshot(&from,&targets),before,"nonexistent pair created history");

        let (accepted,_) = mcp.call_tool("resolve_contradiction",json!({
            "actor_id":worker,"from_id":from,"to_id":targets[0],"resolution":"confirm"
        }));
        assert_eq!(accepted["resolved"],true);
        assert_eq!(resolved(&from,&targets[0]),1);
        for target in &targets[1..6] {assert_eq!(resolved(&from,target),0,"unrelated dispute retired");}
        let after = snapshot(&from,&targets);
        let (again,_) = mcp.call_tool("resolve_contradiction",json!({
            "actor_id":worker,"from_id":from,"to_id":targets[0],"resolution":"confirm"
        }));
        assert_eq!(again["resolved"],false);
        assert_eq!(snapshot(&from,&targets),after,"idempotent call wrote a precedent");

        for target in &targets[4..6] {
            let before = snapshot(&from,&targets);
            mcp.call_tool_expect_error("resolve_contradiction",json!({
                "actor_id":worker,"from_id":from,"to_id":target,"resolution":"retract"
            }));
            assert_eq!(snapshot(&from,&targets),before,"charter rejection changed graph");
            assert_eq!(resolved(&from,target),0);
        }
        let (coexist,_) = mcp.call_tool("resolve_contradiction",json!({
            "actor_id":moderator,"from_id":from,"to_id":targets[2],"resolution":"preference"
        }));
        assert_eq!(coexist["resolved"],true);
        assert_eq!(resolved(&from,&targets[2]),1);
        let (retract,_) = mcp.call_tool("resolve_contradiction",json!({
            "actor_id":worker,"from_id":from,"to_id":targets[1],"resolution":"retract"
        }));
        assert_eq!(retract["resolved"],true);
        let superseded = common::db_query("getSupersededMemories",&json!({"memory_id":from}));
        assert!(superseded["superseded"].as_array().unwrap().iter()
            .any(|memory|memory["memory_id"] == targets[1]),"authorized retract must preserve supersession history");
        assert_eq!(resolved(&from,&targets[3]),0,"foreign dispute must stay open");
        assert!(rbac.snapshot().await.unwrap().enabled);
        println!("#192 allowed/denied MCP, pair isolation, idempotency, charter and history PASS; no generative writes");
    },async {
        let mut errors=Vec::new();
        for (user,role,id) in grants {
            if let Err(error)=rbac.revoke_as(user,role,Some(id),&admin).await {errors.push(error.to_string());}
        }
        for user in users {
            if let Err(error)=rbac.revoke_as(user,Role::Worker,Some("onboarding"),&admin).await {errors.push(error.to_string());}
        }
        for id in [&group,&other] {
            if let Err(error)=rbac.deactivate_group_as(id,&admin).await {errors.push(error.to_string());}
        }
        errors
    }).await;
}
