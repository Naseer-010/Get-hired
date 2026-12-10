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
