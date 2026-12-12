//! Daily desktop logs. The rolling appender uses UTC, not local time or file mtime.

use chrono::{NaiveDate, Timelike, Utc};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tracing::warn;

pub const LOG_FILENAME: &str = "jlivertool.log";
const RETENTION_DAYS: i64 = 7;

/// Accept only the exact suffix produced by daily rotation. Chrono alone also
/// accepts unpadded fields and whitespace.
pub fn app_log_date(filename: &str) -> Option<NaiveDate> {
    let date = filename.strip_prefix(LOG_FILENAME)?.strip_prefix('.')?;
    if date.len() != 10
        || !date.as_bytes().iter().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
    {
        return None;
    }
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

fn prune_entry(entry: fs::DirEntry, today: NaiveDate) -> io::Result<()> {
    let Some(date) = entry.file_name().to_str().and_then(app_log_date) else {
        return Ok(());
    };
    // DirEntry::file_type does not follow symlinks. Never recurse.
    if (today - date).num_days() >= RETENTION_DAYS && entry.file_type()?.is_file() {
        fs::remove_file(entry.path())?;
    }
    Ok(())
}

fn prune_expired(directory: &Path, today: NaiveDate) -> io::Result<()> {
    if !directory.symlink_metadata()?.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        if let Err(error) = entry.and_then(|entry| prune_entry(entry, today)) {
            warn!("Failed to check or remove an expired app log: {error}");
        }
    }
    Ok(())
}

async fn sweep_if_due(directory: &Path, last_sweep: &mut Option<NaiveDate>, today: NaiveDate) {
    if *last_sweep == Some(today) {
        return;
    }
    let path = directory.to_owned();
    match tokio::task::spawn_blocking(move || prune_expired(&path, today)).await {
        Ok(Ok(())) => *last_sweep = Some(today),
        Ok(Err(error)) => warn!("Failed to scan app logs: {error}"),
        Err(error) => warn!("App log cleanup task failed: {error}"),
    }
}

/// Sweep at startup and on UTC date changes, even if logging is idle.
pub async fn maintain(directory: PathBuf) {
    let mut last_sweep = None;
    loop {
        let now = Utc::now();
        sweep_if_due(&directory, &mut last_sweep, now.date_naive()).await;
        // Recheck the wall clock at least hourly in case of sleep or clock changes.
        let until_midnight = 86_400 - now.num_seconds_from_midnight();
        tokio::time::sleep(Duration::from_secs(until_midnight.min(3600).into())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn log_retention_counts_utc_dates_at_startup_and_rollover() {
        let dir = tempfile::tempdir().unwrap();
        let today = NaiveDate::from_ymd_opt(2024, 3, 6).unwrap();
        let expired = dir.path().join("jlivertool.log.2024-02-28");
        let oldest = dir.path().join("jlivertool.log.2024-02-29");
        let current = dir.path().join("jlivertool.log.2024-03-06");
        let future = dir.path().join("jlivertool.log.2024-04-01");
        for path in [&expired, &oldest, &current, &future] {
            fs::write(path, b"log").unwrap();
        }
        let mut last_sweep = None;
        sweep_if_due(dir.path(), &mut last_sweep, today).await;
        assert!(!expired.exists());
        assert!(oldest.exists());

        // No repeat scan on the same day, even if an old file reappears.
        fs::write(&expired, b"log").unwrap();
        sweep_if_due(dir.path(), &mut last_sweep, today).await;
        assert!(expired.exists());
        sweep_if_due(dir.path(), &mut last_sweep, today.succ_opt().unwrap()).await;
        assert!(!expired.exists());
        assert!(!oldest.exists());
        assert!(current.exists());
        assert!(future.exists());
    }

    #[test]
    fn log_retention_only_removes_exact_daily_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let untouched = [
            "jlivertool.log",
            "jlivertool.log.2023-02-29",
            "jlivertool.log.2023-1-01",
            "jlivertool.log.2023- 1-01",
            "jlivertool.log.2023-01-01.bak",
            "jlivertool.log.backup.2023-01-01",
            "other.log.2023-01-01",
        ];
        for name in untouched {
            fs::write(dir.path().join(name), b"keep").unwrap();
        }
        let nested = dir.path().join("jlivertool.log.2023-01-02");
        fs::create_dir(&nested).unwrap();
        let child = nested.join("jlivertool.log.2023-01-03");
        fs::write(&child, b"keep").unwrap();
        prune_expired(dir.path(), NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()).unwrap();
        for name in untouched {
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"keep");
        }
        assert_eq!(fs::read(child).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn log_retention_skips_symlink_entries_and_linked_log_directories() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        fs::create_dir(&logs).unwrap();
        let target = dir.path().join("jlivertool.log.2023-01-01");
        fs::write(&target, b"keep").unwrap();
        let link = logs.join("jlivertool.log.2023-01-02");
        symlink(&target, &link).unwrap();
        let linked_dir = dir.path().join("linked-logs");
        symlink(dir.path(), &linked_dir).unwrap();
        let today = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        prune_expired(&logs, today).unwrap();
        prune_expired(&linked_dir, today).unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read(target).unwrap(), b"keep");
    }
}
