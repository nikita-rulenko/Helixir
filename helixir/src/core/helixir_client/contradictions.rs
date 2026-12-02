//! Actor-aware, pair-scoped contradiction review; trusted helpers stay internal.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{ContradictionResolutionResult, HelixirClient, HelixirClientError};

pub(crate) fn contradiction_strategy(resolution: &str) -> Option<&'static str> {
    match resolution.trim().to_ascii_lowercase().as_str() {
        "confirm" | "confirmed" => Some("owner_confirmed"),
        "retract" | "retracted" => Some("owner_retracted"),
        "preference" | "coexist" => Some("coexist_preference"),
        _ => None,
    }
}

#[derive(Deserialize)]
struct ReviewMemory {
    id: String,
    memory_id: String,
    user_id: String,
}

fn same_security_domain(domains: &HashMap<String, String>, from: &str, to: &str) -> bool {
    let normalize = |id: &str| {
        domains
            .get(id)
            .map(|domain| domain.strip_prefix("rbac:").unwrap_or(domain))
    };
    match (normalize(from), normalize(to)) {
        (Some(left), Some(right)) => {
            left == right
                && (left.strip_prefix("group:").is_some_and(|id| !id.is_empty())
                    || left.strip_prefix("dedup:").is_some_and(|id| !id.is_empty()))
        }
        _ => false,
    }
}

fn has_open_pair(graph: &Value, to_primary_id: &str) -> Result<bool, HelixirClientError> {
    let edges = graph
        .get("out_edges")
        .and_then(Value::as_array)
        .ok_or_else(|| HelixirClientError::Operation("invalid contradiction response".into()))?;
    Ok(edges.iter().any(|edge| {
        edge.get("to_node").and_then(Value::as_str) == Some(to_primary_id)
            && edge.get("resolved").and_then(Value::as_i64) == Some(0)
    }))
}

impl HelixirClient {
    async fn review_memory(&self, id: &str) -> Result<Option<ReviewMemory>, HelixirClientError> {
        let response: Value = match self
            .db
            .execute_query("getMemory", &json!({"memory_id": id}))
            .await
        {
            Ok(response) => response,
            Err(error)
                if error
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("no value found") =>
            {
                return Ok(None);
            }
            Err(error) => return Err(HelixirClientError::Database(error.to_string())),
        };
        match response.get("memory").filter(|memory| !memory.is_null()) {
            Some(memory) => {
                let memory: ReviewMemory = serde_json::from_value(memory.clone())
                    .map_err(|error| HelixirClientError::Database(error.to_string()))?;
                if memory.memory_id != id || memory.id.is_empty() || memory.user_id.is_empty() {
                    return Err(HelixirClientError::Operation(
                        "invalid contradiction memory identity".into(),
                    ));
                }
                Ok(Some(memory))
            }
            None => Ok(None),
        }
    }

    /// Resolve one directed dispute as an authenticated actor.
    ///
    /// Both records must be writable and share one materialized security
    /// domain. Authorization precedes dispute, supersession and precedent
    /// mutations. Other outgoing disputes are never retired by this request.
    /// Retracting still honors immutable/raw-source charter protection.
    pub async fn resolve_contradiction_as(
        &self,
        actor_id: &str,
        from_id: &str,
        to_id: &str,
        resolution: &str,
    ) -> Result<ContradictionResolutionResult, HelixirClientError> {
        let strategy = contradiction_strategy(resolution).ok_or_else(|| {
            HelixirClientError::Operation("invalid contradiction resolution".into())
        })?;
        if from_id.trim().is_empty() || to_id.trim().is_empty() || from_id == to_id {
            return Err(HelixirClientError::Operation(
                "resolution requires two distinct memory ids".into(),
            ));
        }
        self.ensure_initialized().await?;
        self.rbac()
            .authorize_write(actor_id)
            .await
            .map_err(|error| HelixirClientError::Operation(error.to_string()))?;
        let policy = self
            .rbac()
            .snapshot()
            .await
            .map_err(|error| HelixirClientError::Operation(error.to_string()))?;
        let from = self.review_memory(from_id).await?;
        let to = self.review_memory(to_id).await?;
        let mut result = ContradictionResolutionResult {
            resolved: false,
            from_id: from_id.into(),
            to_id: to_id.into(),
            strategy: strategy.into(),
            note: "no open dispute found for requested pair".into(),
            rule_proposal: None,
        };
        let (Some(from), Some(to)) = (from, to) else {
            if policy.enabled && !policy.is_admin(actor_id) {
                return Err(HelixirClientError::Operation(
                    "RBAC denied contradiction resolution".into(),
                ));
            }
            return Ok(result);
        };
        if policy.enabled {
            for memory in [&from, &to] {
                self.rbac()
                    .authorize_memory_write(actor_id, &memory.user_id, &memory.memory_id)
                    .await
                    .map_err(|error| HelixirClientError::Operation(error.to_string()))?;
            }
            let domains = self
                .rbac()
                .memory_security_domains(&[from_id.into(), to_id.into()])
                .await
                .map_err(|error| HelixirClientError::Operation(error.to_string()))?;
            if !same_security_domain(&domains, from_id, to_id) {
                return Err(HelixirClientError::Operation(
                    "RBAC denied cross-domain contradiction resolution".into(),
                ));
            }
        }
        let graph: Value = self
            .db
            .execute_query(
                "getMemoryContradictionsFull",
                &json!({"memory_id": from_id}),
            )
            .await
            .map_err(|error| HelixirClientError::Database(error.to_string()))?;
        if !has_open_pair(&graph, &to.id)? {
            return Ok(result);
        }
        if strategy == "owner_retracted" {
            self.tooling_manager
                .record_supersession(from_id, to_id, "owner retracted in contradiction review")
                .await
                .map_err(|error| HelixirClientError::Tooling(error.to_string()))?;
        }
        result.resolved = self
            .tooling_manager
            .resolve_memory_contradiction_pair(from_id, to_id, strategy)
            .await
            .map_err(|error| HelixirClientError::Tooling(error.to_string()))?;
        if result.resolved {
            result.note =
                "requested dispute retired; history and unrelated disputes preserved".into();
            result.rule_proposal = self
                .tooling_manager
                .record_charter_precedent(from_id, to_id, strategy)
                .await
                .map(serde_json::to_value)
                .transpose()
                .map_err(|error| HelixirClientError::Operation(error.to_string()))?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
