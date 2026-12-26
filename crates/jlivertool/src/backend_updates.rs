//! Startup and manual update checks share the command runtime and result mapping.

use super::EventSender;
use jlivertool_core::{events::Event, update};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tracing::{error, warn};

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
fn only_manual_checks_surface_failures() {
    let offline = || Err(anyhow::anyhow!("offline"));
    assert!(check_result(Check::Startup, offline()).is_none());
    assert!(matches!(
        check_result(Check::Manual, offline()),
        Some(Event::UpdateCheckResult { error: Some(error), .. }) if error == "offline"
    ));
}
