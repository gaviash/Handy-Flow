//! Tauri commands of the Learning settings: the learned words, the style
//! rules and the statistics. Each one is a thin wrapper over the memory.

use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

use super::store::{
    change_saved, clear_rules, forget_all, forget_one, save, stats, with_memory, Learned,
    LearningStats, WordKind,
};
use super::words::{
    add_manual, add_saved, common_forms, drop_forms, expires_at, format_word_list, has_separator,
    history_correction, mirror, parse_word_list, readable_lines, same_term, unlist, AddError,
    LearnedNews,
};

/// A word as the Words pages show it.
#[derive(Serialize, Type)]
pub struct WordRow {
    pub word: Learned,
    /// Unix seconds when a pending word is forgotten; `None` for one in use.
    pub expires_at: Option<i64>,
}

#[tauri::command]
#[specta::specta]
pub fn get_learned_words(app: AppHandle) -> Vec<WordRow> {
    with_memory(&app, |m| {
        m.words
            .iter()
            .map(|w| WordRow {
                word: w.clone(),
                expires_at: expires_at(w),
            })
            .collect()
    })
}

/// The custom words follow the user's words (a formula never in them),
/// written once.
fn keep_user_words(app: &AppHandle, words: &[(String, WordKind)]) {
    let mut settings = crate::settings::get_settings(app);
    let mut changed = false;
    for (term, kind) in words {
        changed |= mirror(&mut settings.custom_words, term, *kind);
    }
    if changed {
        crate::settings::write_settings(app, settings);
    }
}

/// Adds a word of the user's with the forms it is heard as (W8, M5), or a
/// formula said one way and written another (rule 12). Returns the given
/// forms that are everyday words, worth a warning.
#[tauri::command]
#[specta::specta]
pub fn add_user_word(
    app: AppHandle,
    term: String,
    heard: Vec<String>,
    kind: WordKind,
) -> Result<Vec<String>, AddError> {
    let given: Vec<&str> = std::iter::once(term.as_str())
        .chain(heard.iter().map(String::as_str))
        .collect();
    if has_separator(&given) {
        return Err(AddError::Separator);
    }
    let now = chrono::Utc::now().timestamp();
    with_memory(&app, |m| {
        add_saved(m, &term, &heard, kind, now, |m| save(&app, m))
    })?;
    keep_user_words(&app, &[(term, kind)]);
    Ok(common_forms(&heard))
}

/// What an import took in.
#[derive(Serialize, Type)]
pub struct ImportReport {
    pub added: u32,
    /// Lines that could not be read, or words refused (too long, contradictory).
    pub skipped: u32,
}

/// Reads a word list (`term ; heard | heard`, `said => written`): each
/// readable line becomes a word of the user's; nothing is erased.
#[tauri::command]
#[specta::specta]
pub fn import_word_list(app: AppHandle, path: String) -> Result<ImportReport, String> {
    // A word list is small: past 1 MB, the file is not one.
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if size > IMPORT_BYTES {
        return Err("too_large".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (text, unreadable) = readable_lines(&bytes);
    let (lines, bad) = parse_word_list(&text);
    let bad = bad + unreadable;
    let read = lines.len();
    let now = chrono::Utc::now().timestamp();
    // Kept only once saved: an import that can't be written changes nothing.
    let added: Vec<(String, WordKind)> = with_memory(&app, |m| {
        change_saved(
            m,
            |m| {
                lines
                    .into_iter()
                    .filter(|(term, heard, kind)| add_manual(m, term, heard, *kind, now).is_ok())
                    .map(|(term, _, kind)| (term, kind))
                    .collect()
            },
            |m| save(&app, m),
        )
    })
    .map_err(|_| "not_saved".to_string())?;
    keep_user_words(&app, &added);
    Ok(ImportReport {
        added: added.len() as u32,
        skipped: (bad + read - added.len()) as u32,
    })
}

const IMPORT_BYTES: u64 = 1 << 20;

/// Writes the word list as text, to move it or edit it by hand.
#[tauri::command]
#[specta::specta]
pub fn export_word_list(app: AppHandle, path: String) -> Result<(), String> {
    let text = with_memory(&app, |m| format_word_list(&m.words));
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// N9: the user corrects a word of a past dictation; it is learned like a
/// correction made in the field. A private dictation teaches nothing.
#[tauri::command]
#[specta::specta]
pub async fn correct_from_history(
    app: AppHandle,
    id: i64,
    heard: String,
    term: String,
    original: bool,
) -> Result<(), String> {
    use tauri::Manager;
    if !crate::settings::get_settings(&app).learning_enabled {
        return Err("learning_off".into());
    }
    let hm = app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
    if hm.is_private(id).map_err(|e| e.to_string())? {
        return Err("private".into());
    }
    let entry = hm
        .get_entry_by_id(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("missing")?;
    let label = entry.app.clone().unwrap_or_default();
    if super::destination_excluded(&label, &crate::settings::get_settings(&app)) {
        return Err("private".into());
    }
    // The version the user read and selected in.
    let text = match (&entry.post_processed_text, original) {
        (Some(rewritten), false) => rewritten.clone(),
        _ => entry.transcription_text.clone(),
    };
    let (c, fixed) = history_correction(&text, &heard, &term).ok_or("nothing_to_learn")?;
    // One dictation is one correction of a word, from the field or History.
    if !super::first_correction(id, &c.term) {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp();
    // The epoch is read under the lock that prepares the correction.
    let (found, prepared) = with_memory(&app, |m| {
        let found = super::verdicts::screen_candidate(m, c, &label, now);
        let _ = save(&app, m);
        (found, super::epoch())
    });
    match found {
        Ok(c) => {
            // Before each try and before writing: the dictation still exists,
            // is not private, learning is on and its app is not excluded.
            let still = || {
                let s = crate::settings::get_settings(&app);
                s.learning_enabled
                    && !super::destination_excluded(&label, &s)
                    && matches!(hm.is_private(id), Ok(false))
            };
            let decided =
                crate::validator::validate_while(&app, &text, &fixed, vec![c], &still).await;
            super::verdicts::record_decisions(&app, decided, &label, &[], prepared, &still);
            Ok(())
        }
        // Already known: one more confirmation, recorded above.
        Err("known") => Ok(()),
        Err(why) => Err(why.into()),
    }
}

/// EX-7.2: what learning decided over the last 30 days.
/// The memory couldn't be read at start: the Words page says so.
#[tauri::command]
#[specta::specta]
pub fn learning_memory_unreadable(app: AppHandle) -> bool {
    // Reading loads the memory first, so the answer is about this start.
    with_memory(&app, |_| super::store::unreadable())
}

#[tauri::command]
#[specta::specta]
pub fn get_learning_stats(app: AppHandle) -> LearningStats {
    with_memory(&app, |m| stats(m, chrono::Utc::now().timestamp()))
}

#[tauri::command]
#[specta::specta]
pub fn delete_learned_word(app: AppHandle, term: String) -> Result<(), String> {
    with_memory(&app, |m| {
        forget_one(m, &term, chrono::Utc::now().timestamp(), |m| save(&app, m))
    })?;
    // One of the user's words leaves their custom words too.
    let mut settings = crate::settings::get_settings(&app);
    if unlist(&mut settings.custom_words, &term) {
        crate::settings::write_settings(&app, settings);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn get_style_rules(app: AppHandle) -> Vec<super::StyleRuleView> {
    with_memory(&app, |m| m.rules.iter().map(super::style::view).collect())
}

#[tauri::command]
#[specta::specta]
pub fn delete_style_rule(app: AppHandle, id: u64) -> Result<(), String> {
    // Removed or undone by the user: refused, never created again (plan 5).
    with_memory(&app, |m| {
        change_saved(m, |m| super::style::refuse(m, id), |m| save(&app, m))
    })
}

/// The user keeps a rule: active, never retired by the judge.
#[tauri::command]
#[specta::specta]
pub fn keep_style_rule(app: AppHandle, id: u64) -> Result<(), String> {
    with_memory(&app, |m| {
        change_saved(m, |m| super::style::keep(m, id), |m| save(&app, m))
    })
}

#[tauri::command]
#[specta::specta]
pub fn clear_learned_words(app: AppHandle) -> Result<(), String> {
    // Answers still coming were asked about what is now forgotten.
    with_memory(&app, |m| forget_all(m, |m| save(&app, m)))
}

/// Clears the style rules only; the learned words stay.
#[tauri::command]
#[specta::specta]
pub fn clear_style_rules(app: AppHandle) -> Result<(), String> {
    with_memory(&app, |m| change_saved(m, clear_rules, |m| save(&app, m)))
}

/// The notification's Undo: the words and forms one announcement brought.
#[tauri::command]
#[specta::specta]
pub fn remove_learned_news(app: AppHandle, news: Vec<LearnedNews>) -> Result<(), String> {
    with_memory(&app, |m| {
        change_saved(m, |m| drop_forms(m, &news), |m| save(&app, m))
    })
}

/// N14: the user confirms a word learned without a correction.
#[tauri::command]
#[specta::specta]
pub fn confirm_word(app: AppHandle, term: String) -> Result<(), String> {
    with_memory(&app, |m| {
        change_saved(
            m,
            |m| {
                m.words
                    .iter_mut()
                    .filter(|w| same_term(&w.term, &term))
                    .for_each(|w| w.trial = false)
            },
            |m| save(&app, m),
        )
    })
}

/// Readable export to move to another machine (F113).
#[tauri::command]
#[specta::specta]
pub fn export_learned_words(app: AppHandle, path: String) -> Result<(), String> {
    // Words and style rules: everything learned.
    let json =
        with_memory(&app, |m| serde_json::to_string_pretty(&*m)).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

// ----------------------------------------------------------- observation

/// Plan 6: the user's written preferences, the whole list. Kept only once
/// on disk, and returned as kept (trimmed); refused with the first faulty
/// one otherwise.
#[tauri::command]
#[specta::specta]
pub fn change_style_preferences(
    app: AppHandle,
    preferences: Vec<crate::settings::StylePreference>,
) -> Result<Vec<crate::settings::StylePreference>, super::style::PrefRejected> {
    let kept = super::style::validate_preferences(&preferences)?;
    let mut settings = crate::settings::get_settings(&app);
    let before = std::mem::replace(&mut settings.style_preferences, kept.clone());
    if let Err(e) = crate::settings::write_settings_saved(&app, settings) {
        log::warn!("Couldn't save the style preferences: {e}");
        // Only the preferences go back: a setting changed meanwhile stays.
        let mut now = crate::settings::get_settings(&app);
        now.style_preferences = before;
        crate::settings::write_settings(&app, now);
        return Err(super::style::PrefRejected {
            index: 0,
            error: super::style::PrefError::NotSaved,
        });
    }
    Ok(kept)
}
