//! End-to-end native command tests. Inference and actions use fakes and all
//! state is scoped to a temporary custom --config path. No provider is contacted.
use get_hired_cli::config::AppConfig;
use get_hired_store::{repos::LearningRepo, Database};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncWriteExt;

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
    config: AppConfig,
}
impl Fixture {
    fn new() -> Self {
        let directory =
            std::env::temp_dir().join(format!("get-hired-native-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("selected config with spaces.toml");
        let mut config = AppConfig {
            database_path: directory.join("agent.db").to_string_lossy().into_owned(),
            data_dir: directory.to_string_lossy().into_owned(),
            ..Default::default()
        };
        config.apply.enabled = false;
        config.mcp.enabled = false;
        config.sources.yc_enabled = false;
        config.sources.hn_enabled = false;
        config.sources.keywords = vec!["preserve-this-keyword".into()];
        for model in [
            &mut config.scoring_llm,
            &mut config.drafting_llm,
            &mut config.embedding_llm,
        ] {
            model.provider = "faux".into();
            model.model = "faux-test-model".into();
            model.api_key = None;
            model.base_url = Some("http://127.0.0.1:1/no-network-expected".into());
        }
        config.telegram.bot_token = Some("123:stored-token-must-not-echo".into());
        config.telegram.enabled = false;
        config.save(path.to_str()).unwrap();
        Self {
            directory,
            path,
            config,
        }
    }
    fn saved(&self) -> AppConfig {
        toml::from_str(&std::fs::read_to_string(&self.path).unwrap()).unwrap()
    }
    fn command(&self, args: &[&str]) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_get-hired"));
        command
            .arg("--config")
            .arg(&self.path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Inherited user settings must not change test endpoints or secrets.
        for (name, _) in std::env::vars() {
            if name.starts_with("GET_HIRED")
                || [
                    "OPENAI_API_KEY",
                    "OPENROUTER_API_KEY",
                    "ANTHROPIC_API_KEY",
                    "GEMINI_API_KEY",
                    "GITHUB_TOKEN",
                ]
                .contains(&name.as_str())
            {
                command.env_remove(name);
            }
        }
        command.env("RUST_LOG", "error");
        command
    }
    async fn run(&self, args: &[&str], input: &str) -> String {
        let mut command = self.command(args);
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).await.unwrap();
        drop(stdin); // EOF must terminate chat and nested prompts without a hang.
        let output = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
            .await
            .expect("native command hung after scripted input/EOF")
            .unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "native command failed: {combined}");
        combined
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[tokio::test]
async fn selected_config_settings_model_and_links_work_in_one_chat_without_network() {
    let fixture = Fixture::new();
    let output = fixture.run(&["chat", "--faux"],
        "/settings set drafting_llm.model typed model with spaces\n/model drafting replacement-model\n/settings set drafting_llm.api_key input-token-must-not-echo\n/settings show\n/links\n/quit\n").await;
    let saved = fixture.saved();
    assert_eq!(saved.drafting_llm.model, "replacement-model");
    assert_eq!(
        saved.drafting_llm.api_key.as_deref(),
        Some("input-token-must-not-echo")
    );
    assert_eq!(saved.sources.keywords, fixture.config.sources.keywords);
    assert_eq!(saved.database_path, fixture.config.database_path);
    assert!(output.contains(fixture.path.to_string_lossy().as_ref()));
    assert!(output.contains("Telegram:") && output.contains("Gmail:"));
    assert!(!output.contains("input-token-must-not-echo"));
    assert!(!output.contains("stored-token-must-not-echo"));
    assert!(!output.contains("Error:"), "chat command error: {output}");
}

#[tokio::test]
async fn pause_and_continue_persist_across_chat_processes_and_eof_exits() {
    let fixture = Fixture::new();
    let output = fixture.run(&["chat", "--faux"], "/pause\n/quit\n").await;
    assert!(output.contains("Background work paused"));
    let database = Database::new(&fixture.config.database_path).await.unwrap();
    assert_eq!(
        LearningRepo::state(database.pool(), "service:paused")
            .await
            .unwrap()
            .as_deref(),
        Some("true")
    );
    database.close().await;
    let output = fixture.run(&["chat", "--faux"], "/continue\n").await;
    assert!(output.contains("Background work resumed"));
    let database = Database::new(&fixture.config.database_path).await.unwrap();
    assert_eq!(
        LearningRepo::state(database.pool(), "service:paused")
            .await
            .unwrap()
            .as_deref(),
        Some("false")
    );
    database.close().await;
    fixture.run(&["chat", "--faux"], "").await;
}

#[tokio::test]
async fn default_chat_routes_connection_help_and_mcp_commands() {
    let fixture = Fixture::new();
    let output = fixture.run(&[],
        "/connect\n/mcp add local-demo \"example with spaces\" --arg \"private value\"\n/mcp list\n/profile\n/quit\n",
    ).await;
    let config = fixture.saved();
    let server = &config.mcp.servers[0];
    assert_eq!(server.name, "local-demo");
    assert_eq!(server.command, "example with spaces");
    assert_eq!(server.args, ["private value"]);
    assert!(!config.telegram.enabled);
    assert!(output.contains("Available apps: Telegram and Gmail"));
    assert!(output.contains("local-demo") && output.contains("read-only"));
    assert!(output.contains("No profile set up yet."));
    assert!(
        !output.contains("private value") && !output.contains("Error:"),
        "{output}"
    );
}

#[tokio::test]
async fn chat_searches_without_model_routing_and_reloads_career_notes() {
    let fixture = Fixture::new();
    let profile = fixture.directory.join("candidate.json");
    std::fs::write(
        &profile,
        r#"{"name":"Test Candidate","email":"candidate@example.com","skills":["Rust"]}"#,
    )
    .unwrap();
    let output = fixture.run(&["chat", "--faux"], &format!(
        "/resume {}\n/remember Prefer remote Rust roles\nsearch for jobs according to my profile now\n/quit\n",
        profile.display()
    )).await;
    assert!(
        output.contains("Searching configured sources") && output.contains("scored"),
        "{output}"
    );
    assert!(!output.contains("Error:"), "{output}");
    let reopened = fixture.run(&["chat", "--faux"], "/memory\n/exit\n").await;
    assert!(reopened.contains("Prefer remote Rust roles"), "{reopened}");
}

#[tokio::test]
async fn native_settings_and_faux_model_commands_preserve_other_sections() {
    let fixture = Fixture::new();
    fixture
        .run(&["settings", "set", "safety.daily_email_cap", "4"], "")
        .await;
    fixture
        .run(&["model", "drafting", "custom-faux-model"], "")
        .await;
    let saved = fixture.saved();
    assert_eq!(saved.safety.daily_email_cap, 4);
    assert_eq!(saved.drafting_llm.model, "custom-faux-model");
    assert_eq!(saved.scoring_llm.model, fixture.config.scoring_llm.model);
    assert_eq!(saved.telegram.bot_token, fixture.config.telegram.bot_token);
    let output = fixture
        .run(&["settings", "get", "telegram.bot_token"], "")
        .await;
    assert!(output.contains("redacted"));
    assert!(!output.contains("stored-token-must-not-echo"));
}

#[tokio::test]
async fn settings_saved_to_selected_path_are_observed_by_service_reload_without_network() {
    let fixture = Fixture::new();
    let current = fixture.config.clone();
    let path = fixture.path.clone();
    let task = tokio::spawn(async move {
        get_hired_cli::service::wait_for_configuration(path, &current, true).await
    });
    // Exercise the public CLI setter, not an artificial watcher-only mutation.
    fixture
        .run(
            &[
                "settings",
                "set",
                "drafting_llm.model",
                "reloaded-faux-model",
            ],
            "",
        )
        .await;
    let config = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("service did not observe saved settings")
        .unwrap();
    assert_eq!(config.drafting_llm.model, "reloaded-faux-model");
    assert!(config.dry_run);
    assert_eq!(
        Path::new(&config.database_path),
        Path::new(&fixture.config.database_path)
    );
}

#[tokio::test]
async fn paused_faux_service_reloads_model_changes_without_starting_discovery() {
    use get_hired_core::profile::UserProfile;
    use get_hired_store::repos::{OpportunityRepo, ProfileRepo};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let fixture = Fixture::new();
    let database = Database::new(&fixture.config.database_path).await.unwrap();
    ProfileRepo::save(
        database.pool(),
        &UserProfile::new("Test User", "test@example.com"),
    )
    .await
    .unwrap();
    LearningRepo::set_state(database.pool(), "service:paused", "true")
        .await
        .unwrap();
    let mut command = fixture.command(&["serve", "--foreground", "--faux"]);
    let mut child = command.spawn().unwrap();
    drop(child.stdin.take());
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    async fn expect_line(
        lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        marker: &str,
    ) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.contains(marker) {
                    return;
                }
            }
            panic!("service output ended before {marker}");
        })
        .await
        .unwrap_or_else(|_| panic!("service did not print {marker}"));
    }
    expect_line(&mut lines, "Agent server running").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        OpportunityRepo::recent(database.pool(), 1)
            .await
            .unwrap()
            .is_empty(),
        "persisted pause must apply before startup discovery"
    );
    fixture
        .run(
            &[
                "settings",
                "set",
                "drafting_llm.model",
                "model-after-reload",
            ],
            "",
        )
        .await;
    expect_line(&mut lines, "Settings reloaded").await;
    expect_line(&mut lines, "Agent server running").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        OpportunityRepo::recent(database.pool(), 1)
            .await
            .unwrap()
            .is_empty(),
        "reload must preserve pause before scheduling startup"
    );
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    database.close().await;
}

#[tokio::test]
async fn full_first_run_wizard_imports_profile_and_configures_offline_models_without_accounts() {
    let fixture = Fixture::new();
    let profile = fixture.directory.join("real profile.json");
    std::fs::write(
        &profile,
        serde_json::to_vec(&get_hired_core::profile::UserProfile::new(
            "Test Candidate",
            "candidate@example.com",
        ))
        .unwrap(),
    )
    .unwrap();
    // The profile is imported locally; all three model adapters are explicitly faux.
    let mut answers = vec![
        "3".to_string(),
        String::new(),
        "yes".into(),
        String::new(),
        "2".into(),
        profile.to_string_lossy().into_owned(),
    ];
    // Career preferences (6), sources (10), monitoring (4), schedule (5), safety (6), optional accounts (2).
    answers.extend(std::iter::repeat_n(String::new(), 6 + 10));
    answers.extend(["no".into(), "-".into(), "300".into(), "yes".into()]);
    answers.extend(std::iter::repeat_n(String::new(), 5 + 6));
    answers.extend(["no".into(), "no".into()]);
    let output = fixture.run(&["setup"], &(answers.join("\n") + "\n")).await;
    assert!(output.contains("Setup saved"), "{output}");
    let saved = fixture.saved();
    assert_eq!(saved.drafting_llm.provider, "faux");
    assert_eq!(saved.embedding_llm.provider, "faux");
    assert!(!saved.monitoring.github_enabled);
    assert!(saved.dry_run);
    assert!(!saved.telegram.enabled);
    assert!(!saved.gmail.enabled);
    let db = Database::new(&saved.database_path).await.unwrap();
    assert_eq!(
        get_hired_store::repos::ProfileRepo::load(db.pool())
            .await
            .unwrap()
            .unwrap()
            .name,
        "Test Candidate"
    );
    db.close().await;
}

#[tokio::test]
async fn hosted_setup_keeps_embedding_provider_and_redacts_secret_without_network() {
    let fixture = Fixture::new();
    let output = fixture.run(
        &["setup", "models"],
        "2\nopenai-compatible\nexample-model\nhttp://127.0.0.1:1/v1\nfixture-key-only\n8192\nyes\n-\n",
    ).await;
    let config = fixture.saved();
    for role in [&config.drafting_llm, &config.scoring_llm] {
        assert_eq!(role.provider, "openai-compatible");
        assert_eq!(role.base_url.as_deref(), Some("http://127.0.0.1:1/v1"));
        assert_eq!(role.model, "example-model");
        assert_eq!(role.api_key.as_deref(), Some("fixture-key-only"));
    }
    assert_eq!(config.embedding_llm.provider, "faux");
    assert!(!output.contains("fixture-key-only"));
    let summary = fixture.run(&["llm", "show"], "").await;
    assert!(summary.contains("example-model"));
    assert!(!summary.contains("fixture-key-only"));
}
