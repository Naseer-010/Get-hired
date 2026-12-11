//! Process lifetime helpers for supervised always-on operation.
pub async fn shutdown_signal() -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! { result = tokio::signal::ctrl_c() => result?, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    Ok(())
}

/// OS advisory lock releases automatically on exit, including crashes.
pub struct ServiceLock(std::fs::File);
impl ServiceLock {
    pub fn acquire(database_path: &str) -> anyhow::Result<Self> {
        use fs2::FileExt;
        let path = format!("{database_path}.serve.lock");
        if let Some(parent) = std::path::Path::new(&path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock_exclusive()
            .map_err(|_| anyhow::anyhow!("An agent service is already using this database"))?;
        Ok(Self(file))
    }
}
impl Drop for ServiceLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

/// Wait for a valid effective configuration change; partial editor writes never replace live policy.
pub async fn wait_for_configuration(
    path: std::path::PathBuf,
    current: &crate::config::AppConfig,
    force_dry_run: bool,
) -> crate::config::AppConfig {
    let original = serde_json::to_value(current).expect("configuration serializes");
    let mut last_content = None;
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        ticker.tick().await;
        let Ok(content) = tokio::fs::read(&path).await else {
            continue;
        };
        if last_content.as_ref() == Some(&content) {
            continue;
        }
        last_content = Some(content);
        let candidate = match crate::config::AppConfig::load(path.to_str()) {
            Ok(mut config) => {
                config.apply_cli_overrides(force_dry_run);
                config
            }
            Err(_) => {
                tracing::warn!(
                    "Configuration update is invalid; keeping the last working settings"
                );
                continue;
            }
        };
        if candidate.database_path != current.database_path {
            tracing::warn!("Changing database_path requires stopping and restarting the service; keeping the current database");
            continue;
        }
        if [
            &candidate.scoring_llm,
            &candidate.drafting_llm,
            &candidate.embedding_llm,
        ]
        .iter()
        .any(|llm| get_hired_llm::build_provider(llm).is_err())
        {
            tracing::warn!(
                "Configuration has invalid model settings; keeping the last working settings"
            );
            continue;
        }
        if serde_json::to_value(&candidate).ok().as_ref() != Some(&original) {
            return candidate;
        }
    }
}

/// Apply console pause/resume commands to an already running background process.
pub fn watch_pause(
    pipeline: std::sync::Arc<get_hired_pipeline::Pipeline>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            ticker.tick().await;
            if pipeline.sync_pause_from_store().await.is_err() {
                tracing::warn!(
                    "Could not read the shared pause state; retaining the current pause state"
                );
            }
        }
    })
}

#[cfg(test)]
mod reload_tests {
    use super::*;
    use crate::config::AppConfig;
    #[tokio::test]
    async fn accepts_valid_changes_and_preserves_cli_dry_run() {
        let path =
            std::env::temp_dir().join(format!("get-hired-reload-{}.toml", uuid::Uuid::new_v4()));
        let mut initial = AppConfig::default();
        initial.save(path.to_str()).unwrap();
        let current = initial.clone();
        let watched = path.clone();
        let task =
            tokio::spawn(async move { wait_for_configuration(watched, &current, true).await });
        // A malformed cron update must not tear down a working service.
        initial.schedule.discover_cron = "not a cron".into();
        initial.save(path.to_str()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        assert!(!task.is_finished());
        initial.schedule.discover_cron = "0 0 */3 * * *".into();
        initial.dry_run = false;
        initial.save(path.to_str()).unwrap();
        let next = tokio::time::timeout(std::time::Duration::from_secs(4), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.schedule.discover_cron, "0 0 */3 * * *");
        assert!(next.dry_run);
        std::fs::remove_file(path).unwrap();
    }
}
