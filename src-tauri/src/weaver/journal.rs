//! Weaver's journal, for finding out what went wrong: each step of a request,
//! what was read, sent and answered, in clear, one JSON line each. Off unless
//! the user turns it on; stays on this PC, for a week.

use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const DAYS: i64 = 7;

/// The folder to write in; `None`: off.
static FOLDER: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(Default::default);

/// Follows the setting. The old days leave either way.
pub fn set(app: &tauri::AppHandle, on: bool) {
    let Ok(folder) = crate::portable::app_log_dir(app) else {
        return;
    };
    forget_old(&folder, chrono::Local::now().date_naive());
    *FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = on.then_some(folder);
}

/// One step of request `turn`. `what` is only built when the journal is on.
pub fn note(turn: u32, step: &str, what: impl FnOnce() -> Value) {
    let folder = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let Some(folder) = folder.as_ref() else {
        return;
    };
    let now = chrono::Local::now();
    let line = json!({
        "at": now.format("%H:%M:%S%.3f").to_string(),
        "turn": turn,
        "step": step,
        "what": what(),
    });
    let path = folder.join(name(now.date_naive()));
    let fresh = !path.exists();
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = written {
        log::warn!("Weaver's journal not written: {e}");
    }
    if fresh {
        forget_old(folder, now.date_naive());
    }
}

fn name(day: chrono::NaiveDate) -> String {
    format!("weaver-{day}.jsonl")
}

fn forget_old(folder: &Path, today: chrono::NaiveDate) {
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let day = name
            .strip_prefix("weaver-")
            .and_then(|n| n.strip_suffix(".jsonl"))
            .and_then(|d| d.parse::<chrono::NaiveDate>().ok());
        if day.is_some_and(|d| (today - d).num_days() >= DAYS) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn change_weaver_journal_setting(app: tauri::AppHandle, enabled: bool) {
    let mut settings = crate::settings::get_settings(&app);
    settings.weaver_journal = enabled;
    crate::settings::write_settings(&app, settings);
    set(&app, enabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_only_when_on_and_kept_a_week() {
        let folder = tempfile::tempdir().unwrap();
        let today = chrono::Local::now().date_naive();
        let old = |days| {
            folder
                .path()
                .join(name(today - chrono::Duration::days(days)))
        };
        for path in [old(6), old(7), folder.path().join("handy.log")] {
            std::fs::write(path, "x").unwrap();
        }
        note(1, "asked", || panic!("built while off"));
        *FOLDER.lock().unwrap() = Some(folder.path().to_path_buf());
        note(3, "asked", || json!({ "question": "deux\nlignes" }));
        note(3, "answer", || json!("Jeudi me va."));
        *FOLDER.lock().unwrap() = None;
        let text = std::fs::read_to_string(old(0)).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["what"]["question"], "deux\nlignes");
        assert_eq!(
            (&lines[1]["turn"], &lines[1]["step"]),
            (&json!(3), &json!("answer"))
        );
        assert!(old(6).exists() && !old(7).exists());
        assert!(folder.path().join("handy.log").exists());
    }
}
