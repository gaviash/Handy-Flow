//! Tauri commands of the Learning settings: the learned words, the style
//! rules and the statistics. Each one is a thin wrapper over the memory.

use tauri::AppHandle;

use super::store::{
    clear_rules, clear_words, save, stats, with_memory, Learned, LearningStats, StyleRule,
};
use super::words::{drop_form, forget_word, same_term, unlist};

#[tauri::command]
#[specta::specta]
pub fn get_learned_words(app: AppHandle) -> Vec<Learned> {
    with_memory(&app, |m| m.words.clone())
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

/// Undoes one heard form of a learned word (the notification's Undo).
/// `activated`: the news was a new word, not a new form of one in use.
#[tauri::command]
#[specta::specta]
pub fn remove_heard_form(
    app: AppHandle,
    term: String,
    heard: String,
    activated: bool,
) -> Result<(), String> {
    with_memory(&app, |m| {
        drop_form(m, &term, &heard, activated);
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
