//! Tauri commands of the Learning settings: the learned words, the style
//! rules and the statistics. Each one is a thin wrapper over the memory.

use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

use super::store::{
    clear_rules, clear_words, save, stats, with_memory, Learned, LearningStats, StyleRule, WordKind,
};
use super::words::{
    add_manual, common_forms, drop_forms, expires_at, forget_word, format_word_list,
    history_correction, mirror, parse_word_list, same_term, unlist, AddError, LearnedNews,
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
    with_memory(&app, |m| {
        add_manual(m, &term, &heard, kind, chrono::Utc::now().timestamp())?;
        let _ = save(&app, m);
        Ok(())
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
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let (lines, bad) = parse_word_list(&text);
    let read = lines.len();
    let now = chrono::Utc::now().timestamp();
    let added: Vec<(String, WordKind)> = with_memory(&app, |m| {
        let added: Vec<_> = lines
            .into_iter()
            .filter(|(term, heard, kind)| add_manual(m, term, heard, *kind, now).is_ok())
            .map(|(term, _, kind)| (term, kind))
            .collect();
        let _ = save(&app, m);
        added
    });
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

/// Corrections sent from History this session, `(entry, term)`.
static CORRECTED: std::sync::Mutex<Vec<(i64, String)>> = std::sync::Mutex::new(Vec::new());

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
    // The version the user read and selected in.
    let text = match (&entry.post_processed_text, original) {
        (Some(rewritten), false) => rewritten.clone(),
        _ => entry.transcription_text.clone(),
    };
    let (c, fixed) = history_correction(&text, &heard, &term).ok_or("nothing_to_learn")?;
    // One dictation is one correction of a word, however often it is sent.
    let key = (id, c.term.to_lowercase());
    {
        let mut done = CORRECTED.lock().unwrap_or_else(|e| e.into_inner());
        if done.contains(&key) {
            return Ok(());
        }
        done.push(key);
    }
    let label = entry.app.unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let found = with_memory(&app, |m| {
        let found = super::verdicts::screen_candidate(m, c, &label, now);
        let _ = save(&app, m);
        found
    });
    match found {
        Ok(c) => {
            let decided = crate::validator::validate(&app, &text, &fixed, vec![c]).await;
            // Turned off while the validator answered: nothing is written.
            if crate::settings::get_settings(&app).learning_enabled {
                super::verdicts::record_decisions(&app, decided, &label);
            }
            Ok(())
        }
        // Already known: one more confirmation, recorded above.
        Err("known") => Ok(()),
        Err(why) => Err(why.into()),
    }
}

/// EX-7.2: what learning decided over the last 30 days.
#[tauri::command]
#[specta::specta]
pub fn get_learning_stats(app: AppHandle) -> LearningStats {
    with_memory(&app, |m| stats(m, chrono::Utc::now().timestamp()))
}

#[tauri::command]
#[specta::specta]
pub fn delete_learned_word(app: AppHandle, term: String) -> Result<(), String> {
    with_memory(&app, |m| {
        forget_word(m, &term);
        save(&app, m)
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
pub fn get_style_rules(app: AppHandle) -> Vec<StyleRule> {
    with_memory(&app, |m| m.rules.clone())
}

#[tauri::command]
#[specta::specta]
pub fn delete_style_rule(app: AppHandle, rule: String) -> Result<(), String> {
    with_memory(&app, |m| {
        m.rules.retain(|r| r.rule != rule);
        save(&app, m)
    })
}

#[tauri::command]
#[specta::specta]
pub fn clear_learned_words(app: AppHandle) -> Result<(), String> {
    with_memory(&app, |m| {
        clear_words(m);
        save(&app, m)
    })
}

/// Clears the style rules only; the learned words stay.
#[tauri::command]
#[specta::specta]
pub fn clear_style_rules(app: AppHandle) -> Result<(), String> {
    with_memory(&app, |m| {
        clear_rules(m);
        save(&app, m)
    })
}

/// The notification's Undo: the words and forms one announcement brought.
#[tauri::command]
#[specta::specta]
pub fn remove_learned_news(app: AppHandle, news: Vec<LearnedNews>) -> Result<(), String> {
    with_memory(&app, |m| {
        drop_forms(m, &news);
        save(&app, m)
    })
}

/// N14: the user confirms a word learned without a correction.
#[tauri::command]
#[specta::specta]
pub fn confirm_word(app: AppHandle, term: String) -> Result<(), String> {
    with_memory(&app, |m| {
        m.words
            .iter_mut()
            .filter(|w| same_term(&w.term, &term))
            .for_each(|w| w.trial = false);
        save(&app, m)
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
