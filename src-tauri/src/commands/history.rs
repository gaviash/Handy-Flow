use crate::managers::{
    history::{HistoryEntry, HistoryManager, PaginatedHistory},
    transcription_jobs::TranscriptionJobManager,
};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State};

#[tauri::command]
#[specta::specta]
pub async fn get_history_entries(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    cursor: Option<i64>,
    limit: Option<usize>,
) -> Result<PaginatedHistory, String> {
    history_manager
        .get_history_entries(cursor, limit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn toggle_history_entry_saved(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .toggle_saved_status(id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_audio_file_path(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<String, String> {
    let path = history_manager.get_audio_file_path(&file_name);
    // Handy Adaptive (Q4): older dictations keep their text, not their audio.
    if !path.exists() {
        return Err("Audio no longer kept".to_string());
    }
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_history_entry(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    jobs: State<'_, Arc<TranscriptionJobManager>>,
    id: i64,
) -> Result<(), String> {
    jobs.cancel(id);
    history_manager
        .delete_entry(id)
        .await
        .map_err(|e| e.to_string())
}

/// Queues the entry to be transcribed again with the current model. Its
/// progress and outcome arrive as `TranscriptionJob` events.
#[tauri::command]
#[specta::specta]
pub fn retry_history_entry_transcription(jobs: State<'_, Arc<TranscriptionJobManager>>, id: i64) {
    jobs.retry(id);
}

/// Stops the entry's background transcription: a queued one is dropped, a
/// running one stops after the chunk it is on. The entry keeps the text it
/// had before.
#[tauri::command]
#[specta::specta]
pub fn cancel_history_entry_transcription(jobs: State<'_, Arc<TranscriptionJobManager>>, id: i64) {
    jobs.cancel(id);
}

/// Adds an audio or video file to History and queues its transcription.
/// Fails without adding anything if the file has no audio Handy can read.
#[tauri::command]
#[specta::specta]
pub async fn transcribe_file(
    jobs: State<'_, Arc<TranscriptionJobManager>>,
    path: String,
) -> Result<HistoryEntry, String> {
    let jobs = Arc::clone(&jobs);
    tauri::async_runtime::spawn_blocking(move || jobs.transcribe_file(PathBuf::from(path)))
        .await
        .map_err(|e| format!("Failed to read the file: {}", e))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn update_history_limit(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    limit: usize,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.history_limit = limit;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

fn parse_retention_period(
    period: &str,
) -> Result<crate::settings::RecordingRetentionPeriod, String> {
    // The enum's serde names are the UI's values ("days30", "preserve_limit"…).
    serde_json::from_value(serde_json::Value::String(period.to_string()))
        .map_err(|_| format!("Invalid retention period: {}", period))
}

#[tauri::command]
#[specta::specta]
pub async fn update_recording_retention_period(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    period: String,
) -> Result<(), String> {
    let retention_period = parse_retention_period(&period)?;

    let mut settings = crate::settings::get_settings(&app);
    settings.recording_retention_period = retention_period;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

/// Handy Adaptive (F110): simple statistics, counted by day apart from the
/// history, whose retention deletes old dictations.
#[derive(serde::Serialize, specta::Type)]
pub struct DictationStats {
    pub dictations: u32,
    pub words: u32,
    /// The first day counted, as "2026-12-24".
    pub since: Option<String>,
    /// Words said a minute, once enough speech was measured.
    pub pace: Option<u32>,
    /// Days in a row with a dictation.
    pub streak: u32,
    /// Most used apps of the kept history, with their dictation count.
    pub top_apps: Vec<(String, u32)>,
    pub learned_words: u32,
    /// Words dictated today (local calendar day).
    pub words_today: u32,
}

#[tauri::command]
#[specta::specta]
pub fn get_dictation_stats(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<DictationStats, String> {
    let (days, top_apps) = history_manager.stats().map_err(|e| e.to_string())?;
    Ok(DictationStats {
        dictations: days.dictations,
        words: days.words,
        since: days.since.map(|d| d.to_string()),
        pace: days.pace,
        streak: days.streak,
        top_apps,
        learned_words: crate::learning::count(&app) as u32,
        words_today: days.words_today,
    })
}

#[cfg(test)]
mod retention_tests {
    use super::parse_retention_period;
    use crate::settings::RecordingRetentionPeriod as P;

    #[test]
    fn parse_retention_accepts_every_ui_choice() {
        for (s, p) in [
            ("never", P::Never),
            ("preserve_limit", P::PreserveLimit),
            ("days3", P::Days3),
            ("days30", P::Days30),
            ("weeks2", P::Weeks2),
            ("months3", P::Months3),
        ] {
            assert_eq!(parse_retention_period(s), Ok(p), "{s}");
        }
        assert!(parse_retention_period("days31").is_err());
    }
}
