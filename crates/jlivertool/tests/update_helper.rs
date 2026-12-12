//! Exercise the real helper without touching an installed application.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn executable(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

const READY: &str = "printf window-ready > ack";

fn script(label: &str, startup: &str) -> String {
    format!("#!/bin/sh\nprintf '{label}:%s' \"$1\" > restarted\n{startup}\n")
}

fn exercise_helper(version: &str, new_program: &str, expect_rollback: bool) {
    let directory = tempfile::Builder::new()
        .prefix("jl-helper-test-")
        .tempdir()
        .unwrap();
    let root = directory.path();
    let target = root.join("application with spaces");
    let payload = root.join("downloaded update");
    let old_program = script("old", READY);
    executable(&target, &old_program);
    executable(&payload, new_program);
    let manifest = root.join("manifest.json");
    fs::write(&manifest, serde_json::to_vec(&serde_json::json!({
        "kind": "PortableBinary", "target": target, "payload": payload,
        "version": version, "release_url": format!("https://github.com/powerlive-io/JLiverTool/releases/tag/v{version}")
    })).unwrap()).unwrap();
    let mut helper = Command::new(env!("CARGO_BIN_EXE_jlivertool"))
        .current_dir(root)
        .arg("--apply-update")
        .arg(manifest)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !root.join("ready").exists() {
        assert!(
            helper.try_wait().unwrap().is_none(),
            "helper exited before ready"
        );
        assert!(Instant::now() < deadline, "helper did not become ready");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(fs::read_to_string(&target).unwrap(), old_program);
    assert!(
        !root.join("restarted").exists(),
        "must wait for parent exit"
    );
    drop(helper.stdin.take()); // The parent's exit closes this pipe in production.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = helper.try_wait().unwrap() {
            assert!(status.success(), "helper failed: {status}");
            break;
        }
        if Instant::now() >= deadline {
            let _ = helper.kill();
            let _ = helper.wait();
            panic!("helper did not install and restart");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let (label, installed) = if expect_rollback {
        ("old", old_program.as_str())
    } else {
        ("new", new_program)
    };
    assert_eq!(fs::read_to_string(&target).unwrap(), installed);
    assert_eq!(
        fs::read_to_string(root.join("restarted")).unwrap(),
        format!("{label}:--update-result")
    );
    let result: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("result.json")).unwrap()).unwrap();
    assert_eq!(!result["error"].is_null(), expect_rollback);
}

#[test]
fn waits_for_exit_installs_and_restarts_new_application() {
    exercise_helper("9.0.0", &script("new", READY), false);
}

#[test]
fn broken_update_restarts_previous_application_with_error() {
    exercise_helper("9.0.0", "invalid executable", true);
}

#[test]
fn early_ack_followed_by_initialization_failure_rolls_back() {
    let program = script("new", "printf started > ack\nexit 1");
    exercise_helper("9.0.0", &program, true);
}

#[test]
fn surviving_legacy_grace_period_does_not_confirm_new_release() {
    let program = script("new", "sleep 4\nexit 1");
    exercise_helper("9.0.0", &program, true);
}

#[test]
fn accepts_releases_without_update_result_acknowledgement() {
    exercise_helper("3.1.1", &script("new", "exec sleep 5"), false);
}
