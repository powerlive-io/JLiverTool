use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use jlivertool_core::feedback::{FeedbackAttachment, FeedbackDiagnostics};

const MAX_SAMPLE_BYTES: u64 = 5 * 1024 * 1024;

/// Diagnostics are optional: a missing or unreadable log must not block feedback.
pub(super) fn capture_diagnostics(directory: &Path) -> Option<FeedbackAttachment> {
    let path = latest_app_log(directory)?;
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    summarize(&mut file, metadata.len()).ok()?
}

fn latest_app_log(directory: &Path) -> Option<PathBuf> {
    let mut latest: Option<(String, PathBuf)> = None;
    let mut legacy = None;
    for entry in fs::read_dir(directory).ok()? {
        let entry = entry.ok()?;
        let filename = entry.file_name();
        let Some(filename) = filename.to_str() else {
            continue;
        };
        let date = app_log_date(filename);
        if date.is_none() && filename != "jlivertool.log" {
            continue;
        }
        if !entry.file_type().ok()?.is_file() {
            continue;
        }
        if let Some(date) = date {
            // Daily rolling log names use UTC dates, so filename order is more
            // reliable than modification times (including after a file copy).
            if latest
                .as_ref()
                .is_none_or(|(newest, _)| date > newest.as_str())
            {
                latest = Some((date.to_owned(), entry.path()));
            }
        } else {
            legacy = Some(entry.path());
        }
    }
    latest.map(|(_, path)| path).or(legacy)
}

fn app_log_date(filename: &str) -> Option<&str> {
    let date = filename.strip_prefix("jlivertool.log.")?;
    let bytes = date.as_bytes();
    if bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
        && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
    {
        Some(date)
    } else {
        None
    }
}

fn summarize(file: &mut File, snapshot_len: u64) -> io::Result<Option<FeedbackAttachment>> {
    // Read one preceding byte so we can skip a partial first line without
    // dropping a complete line that starts exactly at the sample boundary.
    let start = snapshot_len.saturating_sub(MAX_SAMPLE_BYTES + 1);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((snapshot_len - start) as usize);
    file.take(snapshot_len - start).read_to_end(&mut bytes)?;
    let mut summary = FeedbackDiagnostics::default();
    let mut found = false;
    for line in bytes
        .split_inclusive(|&b| b == b'\n')
        .skip(usize::from(snapshot_len > MAX_SAMPLE_BYTES))
    {
        if !line.ends_with(b"\n") {
            continue;
        }
        // tracing_subscriber's file formatter: RFC3339 LEVEL target: message.
        // Nothing from the line, not even the target name, is copied to the draft.
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let mut fields = line.split_ascii_whitespace();
        let (Some(time), Some(level), Some(target)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !matches!(level, "WARN" | "ERROR") || chrono::DateTime::parse_from_rfc3339(time).is_err()
        {
            continue;
        }
        let Some(target) = target.strip_suffix(':') else {
            continue;
        };
        let mut path = target.split("::");
        let counts = match (path.next(), path.next()) {
            (Some("jlivertool"), Some("room_session"))
            | (Some("jlivertool_core"), Some("bilibili")) => &mut summary.connection,
            (Some("jlivertool"), _) => &mut summary.app,
            (Some("jlivertool_core"), _) => &mut summary.core,
            (Some("jlivertool_ui"), _) => &mut summary.ui,
            (Some("jlivertool_plugin"), _) => &mut summary.plugin,
            _ => continue,
        };
        if level == "WARN" {
            counts.warnings += 1;
        } else {
            counts.errors += 1;
        }
        found = true;
    }
    Ok(found.then(|| FeedbackAttachment::diagnostics(&summary)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "jlivertool-feedback-log-test-{}-{now}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            fs::write(self.0.join(name), bytes).unwrap();
        }

        fn capture(&self) -> Option<FeedbackAttachment> {
            capture_diagnostics(&self.0)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const WARNING: &[u8] = b"2026-10-23T10:11:12.123456Z  WARN jlivertool: private\n";
    const ERROR: &[u8] =
        b"2026-10-23T10:11:12.123456Z ERROR jlivertool_core::bilibili::ws: private\n";

    fn counts(attachment: &FeedbackAttachment) -> serde_json::Value {
        serde_json::from_slice(attachment.bytes()).unwrap()
    }

    #[test]
    fn selects_latest_daily_app_log_and_ignores_other_files() {
        let directory = TestDirectory::new();
        directory.write("jlivertool.log.2026-10-23", WARNING);
        directory.write("jlivertool.log.2026-10-22", ERROR);
        directory.write("jlivertool.log", ERROR);
        directory.write("other.log.2026-10-24", b"another application\n");
        directory.write("jlivertool.log.2026-99-99", b"invalid date\n");
        directory.write("jlivertool.log.2026-10-24.backup", b"backup\n");
        fs::create_dir(directory.0.join("jlivertool.log.2026-10-25")).unwrap();

        let attachment = directory.capture().unwrap();
        assert_eq!(attachment.filename(), "diagnostics-v1.txt");
        assert_eq!(counts(&attachment)["app"]["warnings"], 1);
        assert_eq!(counts(&attachment)["connection"]["errors"], 0);
    }

    #[test]
    fn uses_legacy_app_log_when_no_daily_log_exists() {
        let directory = TestDirectory::new();
        directory.write("unrelated.log", b"unrelated\n");
        assert!(directory.capture().is_none());
        directory.write("jlivertool.log", ERROR);
        assert_eq!(
            counts(&directory.capture().unwrap())["connection"]["errors"],
            1
        );
    }

    #[test]
    fn absent_or_empty_app_logs_do_not_add_an_attachment() {
        let directory = TestDirectory::new();
        assert!(capture_diagnostics(&directory.0.join("missing")).is_none());
        assert!(directory.capture().is_none());
        directory.write("jlivertool.log.2026-10-22", ERROR);
        directory.write("jlivertool.log.2026-10-23", b"");
        assert!(directory.capture().is_none());
        directory.write("jlivertool.log.2026-10-23", b"private text\n\xff\n");
        assert!(directory.capture().is_none());
    }

    #[test]
    fn only_fixed_component_and_severity_counts_leave_the_log() {
        let directory = TestDirectory::new();
        let contents = "\
2026-10-23T10:11:12Z  WARN jlivertool: uid=123456 room=654321 username=测试\n\
2026-10-23T10:11:12Z ERROR jlivertool::room_session: Cookie: SESSDATA=secret\n\
2026-10-23T10:11:12Z ERROR jlivertool_core::bilibili::ws: https://private.invalid/?token=secret\n\
2026-10-23T10:11:12Z  WARN jlivertool_core::messages: 弹幕私密内容\n\
2026-10-23T10:11:12Z ERROR jlivertool_ui::views::private: /Users/private/app.db\n\
2026-10-23T10:11:12Z  WARN jlivertool_plugin::ipc: C:\\Users\\private\\plugin\r\n\
2026-10-23T10:11:12Z  INFO jlivertool: ERROR jlivertool: ignored\n\
2026-10-23T10:11:12Z ERROR jlivertool_fake: ignored\n\
continuation ERROR jlivertool: ignored\n";
        directory.write("jlivertool.log", contents.as_bytes());
        assert_eq!(
            counts(&directory.capture().unwrap()),
            serde_json::json!({
                "app": {"warnings": 1, "errors": 0},
                "connection": {"warnings": 0, "errors": 2},
                "core": {"warnings": 1, "errors": 0},
                "ui": {"warnings": 0, "errors": 1},
                "plugin": {"warnings": 1, "errors": 0},
            })
        );
    }

    #[test]
    fn counts_only_complete_lines_in_the_bounded_tail() {
        let directory = TestDirectory::new();
        let mut contents = ERROR.to_vec();
        contents.extend(vec![b'x'; MAX_SAMPLE_BYTES as usize]);
        contents.extend_from_slice(b"\n\xff\n");
        contents.extend_from_slice(WARNING);
        contents.extend_from_slice(ERROR.trim_ascii_end());
        directory.write("jlivertool.log", &contents);
        let summary = counts(&directory.capture().unwrap());
        assert_eq!(summary["app"]["warnings"], 1);
        assert_eq!(summary["connection"]["errors"], 0);
    }

    #[test]
    fn frozen_length_excludes_bytes_appended_before_the_read() {
        let directory = TestDirectory::new();
        directory.write("jlivertool.log", WARNING);
        let path = directory.0.join("jlivertool.log");
        let mut reader = File::open(&path).unwrap();
        let frozen_length = reader.metadata().unwrap().len();
        let mut writer = fs::OpenOptions::new().append(true).open(path).unwrap();
        writer.write_all(ERROR).unwrap();
        let attachment = summarize(&mut reader, frozen_length).unwrap().unwrap();
        assert_eq!(counts(&attachment)["app"]["warnings"], 1);
        assert_eq!(counts(&attachment)["connection"]["errors"], 0);
    }

    #[test]
    fn invalid_log_directory_skips_optional_diagnostics() {
        let directory = TestDirectory::new();
        directory.write("ordinary-file", b"content");
        assert!(capture_diagnostics(&directory.0.join("ordinary-file")).is_none());
    }
}
