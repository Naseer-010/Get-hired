//! Action-free setup diagnostics; explicit model probes make only inference requests.
use crate::config::AppConfig;
use get_hired_llm::{
    build_provider,
    provider::{ChatMessage, CompletionRequest},
};
use get_hired_store::{repos::ProfileRepo, Database};

pub async fn check(config: &AppConfig, probe_models: bool) -> anyhow::Result<()> {
    config.validate()?;
    println!("PASS configuration and safety policy");
    let db = Database::new(&config.database_path).await?;
    let profile = ProfileRepo::load(db.pool()).await?;
    anyhow::ensure!(
        profile.is_some(),
        "No profile: run profile ingest FILE --no-embed"
    );
    println!("PASS SQLite migrations and ingested profile");
    for path in &config.monitoring.resume_paths {
        anyhow::ensure!(
            std::path::Path::new(path).is_file(),
            "Watched resume does not exist: {path}"
        );
    }
    if config.apply.enabled {
        anyhow::ensure!(
            std::path::Path::new(&config.apply.sidecar_script).is_file(),
            "Playwright sidecar script not found: {}",
            config.apply.sidecar_script
        );
        let node = tokio::process::Command::new("node")
            .arg("--version")
            .output()
            .await?;
        anyhow::ensure!(node.status.success(), "Node.js is unavailable");
        println!(
            "PASS Node.js and sidecar script (browser integration is checked by sidecar tests)"
        );
    }
    if !config.dry_run && config.gmail.enabled {
        anyhow::ensure!(
            config.gmail.enabled
                && config.gmail.refresh_token.is_some()
                && config.gmail.sender_email.is_some(),
            "Live email requires configured Gmail OAuth; use dry_run=true while setting up"
        );
        println!("PASS live email credential fields (use gmail test to verify authorization)");
    }
    for (role, cfg) in [
        ("scoring", &config.scoring_llm),
        ("drafting", &config.drafting_llm),
    ] {
        let provider = build_provider(cfg)?;
        if probe_models {
            let request = CompletionRequest::new(vec![ChatMessage::system("Return JSON only."), ChatMessage::user("Return {\"ok\":true}")]).with_json_schema(serde_json::json!({"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false}));
            let response = provider.complete(request).await?;
            let json: serde_json::Value = serde_json::from_str(response.content.trim())?;
            anyhow::ensure!(
                json.get("ok").and_then(|x| x.as_bool()) == Some(true),
                "{role} model did not follow structured-output instructions"
            );
        }
        println!(
            "PASS {role} provider configuration{}",
            if probe_models {
                " and live structured-output probe"
            } else {
                " (not contacted)"
            }
        );
    }
    println!("Diagnostics complete. No messages or applications were delivered.");
    Ok(())
}
