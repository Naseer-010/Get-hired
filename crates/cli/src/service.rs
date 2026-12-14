//! Process lifetime helpers for supervised and console-managed operation.
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::Context;
use get_hired_store::{repos::LearningRepo, Database};

const BACKGROUND: &str = "service:background";

fn lock_file(database_path: &str, suffix: &str) -> io::Result<File> {
    let path = format!("{database_path}.{suffix}.lock");
    if let Some(parent) = Path::new(&path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

pub struct ConsoleLease(File);

impl ConsoleLease {
    pub fn acquire(database_path: &str) -> io::Result<Self> {
        let file = lock_file(database_path, "console")?;
        fs2::FileExt::lock_shared(&file)?;
        Ok(Self(file))
    }
}

impl Drop for ConsoleLease {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

fn is_locked(database_path: &str, suffix: &str) -> io::Result<bool> {
    let file = lock_file(database_path, suffix)?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(false),
        Err(error)
            if error.kind() == ErrorKind::WouldBlock
                || error.raw_os_error() == fs2::lock_contended_error().raw_os_error() =>
        {
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

pub async fn background_enabled(db: &Database) -> anyhow::Result<bool> {
    Ok(LearningRepo::state(db.pool(), BACKGROUND).await?.as_deref() == Some("true"))
}

pub async fn set_background(db: &Database, enabled: bool) -> anyhow::Result<()> {
    LearningRepo::set_state(
        db.pool(),
        BACKGROUND,
        if enabled { "true" } else { "false" },
    )
    .await?;
    Ok(())
}

pub fn managed_marker(database_path: &str) -> io::Result<File> {
    let file = lock_file(database_path, "managed")?;
    fs2::FileExt::try_lock_exclusive(&file)?;
    Ok(file)
}

pub fn supervised_service_active(database_path: &str) -> io::Result<bool> {
    Ok(is_locked(database_path, "serve")? && !is_locked(database_path, "managed")?)
}

pub async fn wait_for_console_shutdown(db: &Database, database_path: &str) {
    loop {
        if matches!(background_enabled(db).await, Ok(false))
            && matches!(is_locked(database_path, "console"), Ok(false))
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub async fn ensure_console_worker(
    database_path: &str,
    config_path: &Path,
    faux: bool,
    dry_run: bool,
) -> anyhow::Result<()> {
    if is_locked(database_path, "serve")? {
        return Ok(());
    }
    let log_path = format!("{database_path}.service.log");
    let mut log_options = OpenOptions::new();
    log_options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        log_options.mode(0o600);
    }
    let log = log_options.open(&log_path)?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--config")
        .arg(config_path)
        .args(["serve", "--foreground", "--console-managed"]);
    if faux {
        command.arg("--faux");
    }
    if dry_run {
        command.arg("--dry-run");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        command.creation_flags(0x00000008 | 0x00000200);
    }
    command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let mut child = tokio::process::Command::from(command).spawn()?;
    let start = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if is_locked(database_path, "managed")? {
                return Ok::<_, io::Error>(true);
            }
            if child.try_wait()?.is_some() {
                return is_locked(database_path, "serve");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    anyhow::ensure!(
        start.context("Timed out starting the background worker")??,
        "Agent service could not start. See {log_path}"
    );
    Ok(())
}

/// Register the handlers before announcing readiness and keep them through reloads.
#[cfg(unix)]
pub fn shutdown_signal() -> io::Result<impl std::future::Future<Output = ()>> {
    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(windows)]
pub fn shutdown_signal() -> io::Result<impl std::future::Future<Output = ()>> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        interrupt.recv().await;
    })
}

/// OS advisory lock releases automatically on exit, including crashes.
pub struct ServiceLock(std::fs::File);
impl ServiceLock {
    pub fn acquire(database_path: &str) -> anyhow::Result<Self> {
        use fs2::FileExt;
        let file = lock_file(database_path, "serve")?;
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
