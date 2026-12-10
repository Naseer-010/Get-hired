//! SQLite-backed implementation of [`get_hired_plugin_api::McpWorkspaceBackend`].
//!
//! Exposes strictly read-only workspace inspection & grounded search endpoints
//! so external MCP clients (Claude Desktop, Cursor, Antigravity) can inspect status,
//! opportunities, verified Evidence Bank claims, drafts, applications, and saved
//! Answer Bank entries without ever bypassing `ApprovalGate`.

use async_trait::async_trait;
use serde_json::Value;

use get_hired_core::types::{ApplicationStatus, DraftStatus, OpportunityStage};
use get_hired_plugin_api::{McpWorkspaceBackend, PLUGIN_API_VERSION};
use get_hired_store::repos::{
    AnswerBankRepo, ApplicationRepo, DraftRepo, EvidenceRepo, OpportunityRepo, ProfileRepo,
    SentMessageRepo,
};
use get_hired_store::Database;

/// Read-only workspace backend for the `get-hired` MCP server.
pub struct DatabaseMcpBackend {
    db: Database,
    dry_run: bool,
}

impl DatabaseMcpBackend {
    pub fn new(db: Database, dry_run: bool) -> Self {
        Self { db, dry_run }
    }
}

#[async_trait]
impl McpWorkspaceBackend for DatabaseMcpBackend {
    async fn status_json(&self) -> anyhow::Result<Value> {
        let profile = ProfileRepo::load(self.db.pool()).await?;
        let evidence_count = EvidenceRepo::all(self.db.pool()).await?.len();
        let opp_total = OpportunityRepo::count_total(self.db.pool()).await?;
        let stage_counts = OpportunityRepo::count_by_stage(self.db.pool()).await?;
        let pending_drafts =
            DraftRepo::by_status(self.db.pool(), DraftStatus::PendingApproval, 500)
                .await?
                .len();
        let sent_count = SentMessageRepo::recent(self.db.pool(), 500).await?.len();
        let reply_count = SentMessageRepo::count_replies(self.db.pool()).await?;
        let recent_apps = ApplicationRepo::recent(self.db.pool(), 500).await?;
        let pending_apps = recent_apps
            .iter()
            .filter(|a| a.status == "pending_approval")
            .count();
        let submitted_apps = recent_apps
            .iter()
            .filter(|a| a.status == "submitted")
            .count();
        let answer_bank_count = AnswerBankRepo::all(self.db.pool()).await?.len();

        let stages_map: serde_json::Map<String, Value> = stage_counts
            .into_iter()
            .map(|(k, v)| (k, serde_json::json!(v)))
            .collect();

        Ok(serde_json::json!({
            "plugin_api_version": PLUGIN_API_VERSION,
            "dry_run": self.dry_run,
            "profile_name": profile.as_ref().map(|p| p.name.as_str()),
            "evidence_count": evidence_count,
            "opportunities_total": opp_total,
            "opportunities_by_stage": stages_map,
            "pending_drafts": pending_drafts,
            "sent_messages": sent_count,
            "replies_detected": reply_count,
            "applications_total": recent_apps.len(),
            "applications_pending_approval": pending_apps,
            "applications_submitted": submitted_apps,
            "answer_bank_entries": answer_bank_count,
        }))
    }

    async fn list_opportunities(
        &self,
        stage: Option<String>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        let rows = match stage.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                let parsed = match s.to_lowercase().as_str() {
                    "discovered" => OpportunityStage::Discovered,
                    "scored" => OpportunityStage::Scored,
                    "researched" => OpportunityStage::Researched,
                    "pending_approval" | "pending" => OpportunityStage::PendingApproval,
                    "approved" => OpportunityStage::Approved,
                    "completed" => OpportunityStage::Completed,
                    "skipped" => OpportunityStage::Skipped,
                    other => anyhow::bail!("Unknown opportunity stage '{}'", other),
                };
                OpportunityRepo::by_stage_limit(self.db.pool(), parsed, limit as i64).await?
            }
            None => OpportunityRepo::recent(self.db.pool(), limit as i64).await?,
        };
        Ok(serde_json::to_value(rows)?)
    }

    async fn search_evidence(&self, query: String, limit: usize) -> anyhow::Result<Value> {
        let q = query.trim().to_lowercase();
        let all = EvidenceRepo::all(self.db.pool()).await?;
        let terms: Vec<&str> = q.split_whitespace().collect();

        let mut scored: Vec<(usize, _)> = all
            .into_iter()
            .filter_map(|row| {
                let hay = format!(
                    "{} {} {}",
                    row.category.to_lowercase(),
                    row.claim.to_lowercase(),
                    row.details.as_deref().unwrap_or("").to_lowercase()
                );
                if terms.is_empty() {
                    Some((1, row))
                } else {
                    let hits = terms.iter().filter(|t| hay.contains(*t)).count();
                    if hits > 0 {
                        Some((hits, row))
                    } else {
                        None
                    }
                }
            })
            .collect();

        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        let top: Vec<_> = scored
            .into_iter()
            .take(limit)
            .map(|(_, row)| {
                serde_json::json!({
                    "id": row.id,
                    "category": row.category,
                    "claim": row.claim,
                    "source": row.source,
                    "details": row.details,
                })
            })
            .collect();
        Ok(Value::Array(top))
    }

    async fn list_drafts(&self, status: Option<String>, limit: usize) -> anyhow::Result<Value> {
        let val = match status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                let parsed = match s.to_lowercase().as_str() {
                    "pending_approval" | "pending" => DraftStatus::PendingApproval,
                    "approved" => DraftStatus::Approved,
                    "sent" => DraftStatus::Sent,
                    "skipped" => DraftStatus::Skipped,
                    other => anyhow::bail!("Unknown draft status '{}'", other),
                };
                let items = DraftRepo::by_status(self.db.pool(), parsed, limit as i64).await?;
                serde_json::to_value(items)?
            }
            None => serde_json::to_value(DraftRepo::recent(self.db.pool(), limit as i64).await?)?,
        };
        Ok(val)
    }

    async fn list_applications(
        &self,
        status: Option<String>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        let val = match status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                let parsed = match s.to_lowercase().as_str() {
                    "filling" => ApplicationStatus::Filling,
                    "pending_approval" | "pending" => ApplicationStatus::PendingApproval,
                    "approved" => ApplicationStatus::Approved,
                    "submitted" => ApplicationStatus::Submitted,
                    "failed" => ApplicationStatus::Failed,
                    "skipped" => ApplicationStatus::Skipped,
                    other => anyhow::bail!("Unknown application status '{}'", other),
                };
                let items =
                    ApplicationRepo::by_status(self.db.pool(), parsed, limit as i64).await?;
                serde_json::to_value(items)?
            }
            None => {
                serde_json::to_value(ApplicationRepo::recent(self.db.pool(), limit as i64).await?)?
            }
        };
        Ok(val)
    }

    async fn list_answer_bank(&self) -> anyhow::Result<Value> {
        Ok(serde_json::to_value(
            AnswerBankRepo::all(self.db.pool()).await?,
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_core::profile::UserProfile;
    use get_hired_core::types::{Opportunity, SourceKind};
    use get_hired_plugin_api::{GetHiredMcpServer, PLUGIN_API_VERSION};
    use rmcp::ServiceExt;
    use std::sync::Arc;

    #[tokio::test]
    async fn test_database_mcp_backend_through_rmcp_duplex() {
        let db = Database::in_memory().await.unwrap();
        let mut profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        profile.skills = vec!["Rust".to_string(), "tokio".to_string()];
        profile.build_evidence_bank();
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        EvidenceRepo::replace_bank(db.pool(), &profile.evidence_bank)
            .await
            .unwrap();

        let mut opp = Opportunity::new("Founding Rust Eng", "HyperionDB", SourceKind::YcDirectory);
        opp.stage = OpportunityStage::Scored;
        opp.score = Some(0.95);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();

        let backend = Arc::new(DatabaseMcpBackend::new(db.clone(), true));
        let server = GetHiredMcpServer::new(backend);

        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_task = tokio::spawn(async move {
            let running = server.serve(server_io).await.unwrap();
            let _ = running.waiting().await;
        });

        let client = ().serve(client_io).await.unwrap();
        let status = client
            .call_tool(rmcp::model::CallToolRequestParams::new("get_status"))
            .await
            .unwrap();
        let txt = match &status.content[0] {
            rmcp::model::ContentBlock::Text(t) => t.text.clone(),
            _ => panic!("expected text"),
        };
        let parsed: Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(parsed["plugin_api_version"], PLUGIN_API_VERSION);
        assert_eq!(parsed["opportunities_total"], 1);
        assert_eq!(parsed["profile_name"], "Ada Lovelace");

        let mut args = serde_json::Map::new();
        args.insert("query".into(), serde_json::json!("Rust"));
        let ev = client
            .call_tool(
                rmcp::model::CallToolRequestParams::new("search_evidence").with_arguments(args),
            )
            .await
            .unwrap();
        let ev_txt = match &ev.content[0] {
            rmcp::model::ContentBlock::Text(t) => t.text.clone(),
            _ => panic!("expected text"),
        };
        assert!(ev_txt.contains("Rust"));

        let _ = client.cancel().await;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), server_task).await;
        db.close().await;
    }
}
