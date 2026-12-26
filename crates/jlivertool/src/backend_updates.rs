//! Startup and manual update checks share the command runtime and result mapping.

use super::EventSender;
use jlivertool_core::update::install::{acknowledge_startup, read_outcome, UPDATE_RESULT_FLAG};
use jlivertool_core::{events::Event, update};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tracing::{error, info, warn};

/// An update is only acknowledged after the main window has opened, even
/// when the helper rolled back to the previous build.
pub(super) struct PendingStartup {
    path: PathBuf,
    version: String,
    pub(super) failed: bool,
}

impl PendingStartup {
    pub(super) fn read(arguments: &[OsString], events: &EventSender) -> Option<Self> {
        let index = arguments.iter().position(|arg| arg == UPDATE_RESULT_FLAG)?;
        let path = PathBuf::from(arguments.get(index + 1)?);
        let outcome = read_outcome(&path)
            .inspect_err(|error| warn!("Failed to read update outcome: {error:#}"))
            .ok()?;
        let failed = outcome.error.is_some();
        if let Some(error) = outcome.error {
            let _ = events.send(Event::UpdateInstallFailed {
                version: outcome.version.clone(),
                release_url: outcome.release_url,
                error,
            });
        }
        Some(Self {
            path,
            version: outcome.version,
            failed,
        })
    }

    pub(super) fn acknowledge(self) {
        if let Err(error) = acknowledge_startup(&self.path) {
            warn!("Failed to acknowledge application startup: {error:#}");
        } else if !self.failed {
            info!("Update installed successfully: v{}", self.version);
        }
    }
}

pub(super) enum Check {
    Startup,
    Manual,
}

pub(super) fn check(events: EventSender, origin: Check) {
    tokio::spawn(async move {
        let result = update::check_for_update(env!("CARGO_PKG_VERSION")).await;
        if let Some(event) = check_result(origin, result) {
            let _ = events.send(event);
        }
    });
}

fn check_result(origin: Check, result: anyhow::Result<update::UpdateInfo>) -> Option<Event> {
    match result {
        Ok(info) => Some(Event::UpdateCheckResult {
            has_update: info.has_update,
            current_version: info.current_version,
            latest_version: info.latest_version,
            release_url: info.release_url,
            error: None,
        }),
        Err(e) if matches!(origin, Check::Startup) => {
            warn!("Auto update check failed: {e}");
            None
        }
        Err(e) => Some(Event::UpdateCheckResult {
            has_update: false,
            current_version: env!("CARGO_PKG_VERSION").into(),
            latest_version: String::new(),
            release_url: String::new(),
            error: Some(e.to_string()),
        }),
    }
}

pub(super) fn install(update_running: &Arc<AtomicBool>, events: &EventSender, version: String) {
    if update_running.swap(true, Ordering::AcqRel) {
        return;
    }
    let running = update_running.clone();
    let events = events.clone();
    tokio::spawn(async move {
        let result = async {
            let prepared = update::install::prepare_update(&version, |progress| {
                let _ = events.send(Event::UpdateInstallProgress(progress));
            })
            .await?;
            tokio::task::spawn_blocking(move || prepared.launch()).await??;
            Ok::<(), anyhow::Error>(())
        }
        .await;
        match result {
            Ok(()) => {
                let _ = events.send(Event::UpdateReadyToRestart);
            }
            Err(error) => {
                error!("Update failed: {error:#}");
                running.store(false, Ordering::Release);
                let _ = events.send(Event::UpdateInstallFailed {
                    version,
                    release_url: String::new(),
                    error: format!("{error:#}"),
                });
            }
        }
    });
}

#[test]
fn rollback_notifies_the_ui_but_waits_for_window_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outcome.json");
    let ack = dir.path().join("ack");
    std::fs::write(
        &path,
        r#"{"version":"4.0.0","release_url":"https://example.com","error":"rollback"}"#,
    )
    .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let pending = Arc::new(AtomicBool::new(false));
    let events = EventSender::new(tx, pending.clone());
    let args = [UPDATE_RESULT_FLAG.into(), path.into_os_string()];
    let update = PendingStartup::read(&args, &events).unwrap();
    assert!(update.failed);
    assert!(pending.load(Ordering::Relaxed));
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::UpdateInstallFailed { error, .. }) if error == "rollback"
    ));
    assert!(!ack.exists());
    update.acknowledge();
    assert!(ack.is_file());
}

#[test]
fn only_manual_checks_surface_failures() {
    let offline = || Err(anyhow::anyhow!("offline"));
    assert!(check_result(Check::Startup, offline()).is_none());
    assert!(matches!(
        check_result(Check::Manual, offline()),
        Some(Event::UpdateCheckResult { error: Some(error), .. }) if error == "offline"
    ));
}
