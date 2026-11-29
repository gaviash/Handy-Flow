//! Handy Adaptive learning (F80–F98, simple version): after a paste, watch
//! the inserted region for a while, compare what the user kept with what was
//! inserted, and remember corrected names and terms. They go back to the
//! rewrite as spellings to respect. No keystroke is ever recorded: only the
//! field is read, and only the learned terms are stored, encrypted (D11).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::AppHandle;

mod store;
#[cfg(test)]
mod test_support;
mod text;
mod verdicts;
mod watch;
mod words;

pub(crate) use store::lesson_kept;
use store::{
    clear_rules, note, save, stats, store_lesson, with_memory, LearningStats, Outcome, StyleRule,
};
pub use store::{forget_lessons_of, resume_lessons, Learned, Lesson, WordKind};
#[cfg(test)]
pub(crate) use store::{prune, Memory};
pub use text::distance;
pub(crate) use text::key;
use text::{unify, worth_judging};
pub(crate) use verdicts::learned_end;
#[cfg(test)]
pub(crate) use verdicts::record_decision;
use verdicts::{record_decisions, screen_candidate};
pub use verdicts::{record_verdicts, revalidate_pending};
use watch::{motif, End, Watch};
#[cfg(test)]
pub use words::candidates;
#[cfg(test)]
pub(crate) use words::mark_used;
pub(crate) use words::replace_heard;
use words::{drop_form, forget_word, local_candidates, Local};
pub use words::{touch_used, Candidate, LearnedNews};

/// The learned dictionary for the rewrite of `transcription` (≤ 80): the
/// words it sounds like with their heard forms, then every other active name.
pub fn terms_for(app: &AppHandle, transcription: &str) -> Vec<String> {
    let now = chrono::Utc::now().timestamp();
    with_memory(app, |m| {
        crate::recall::relevant_terms(&m.words, transcription, now, 80)
    })
}

/// Learned terms alone (no heard forms), most used first: what the ASR gets.
pub fn plain_terms(app: &AppHandle) -> Vec<String> {
    with_memory(app, |m| {
        let mut words: Vec<&Learned> = m.words.iter().filter(|w| w.active).collect();
        words.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_seen.cmp(&a.last_seen)));
        words.into_iter().map(|w| w.term.clone()).collect()
    })
}

/// Every style rule, pending ones too, in stored order (the judge's `same_as`
/// numbers refer to this order).
pub fn all_rules(app: &AppHandle) -> Vec<String> {
    with_memory(app, |m| m.rules.iter().map(|r| r.rule.clone()).collect())
}

/// Active style rules that hold in `app_name` (or everywhere).
pub fn active_rules(app: &AppHandle, app_name: &str) -> Vec<String> {
    with_memory(app, |m| {
        m.rules
            .iter()
            .filter(|r| r.active && (r.apps.is_empty() || r.apps.iter().any(|a| a == app_name)))
            .map(|r| r.rule.clone())
            .collect()
    })
}

pub fn count(app: &AppHandle) -> usize {
    with_memory(app, |m| m.words.len())
}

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
    })
}

#[tauri::command]
#[specta::specta]
pub fn change_asr_context_setting(
    app: AppHandle,
    value: crate::asr_context::AsrContextSettings,
) -> Result<(), String> {
    value.validate()?;
    let mut settings = crate::settings::get_settings(&app);
    settings.asr_context = value;
    crate::settings::write_settings(&app, settings);
    Ok(())
}

/// What the loaded ASR model accepts; `None` when no model is loaded.
#[tauri::command]
#[specta::specta]
pub fn get_asr_support(app: AppHandle) -> Option<crate::asr_context::AsrSupport> {
    use tauri::Manager;
    app.state::<std::sync::Arc<crate::managers::transcription::TranscriptionManager>>()
        .asr_support()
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
        m.words.clear();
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
#[tauri::command]
#[specta::specta]
pub fn remove_heard_form(app: AppHandle, term: String, heard: String) -> Result<(), String> {
    with_memory(&app, |m| {
        drop_form(m, &term, &heard);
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

/// The current observation; a newer dictation ends the older one.
static OBSERVATION: AtomicU64 = AtomicU64::new(0);
/// Ends the running observation now (a new dictation started): it learns
/// from its last reading before this dictation's rewrite (F98).
pub fn end_observation() {
    OBSERVATION.fetch_add(1, Ordering::SeqCst);
}

/// [`replace_heard`] with the user's learned words.
pub fn apply_learned(app: &AppHandle, text: &str) -> String {
    with_memory(app, |m| replace_heard(text, &m.words))
}

/// A terminal's caret offset doesn't map to the tail it is read from, so a
/// terminal is watched by its text alone.
fn can_observe(caret_known: bool, terminal: bool) -> bool {
    caret_known || terminal
}

/// Records how dictation `id`'s watch ended; with `only_if`, only over that
/// value (a late answer never replaces what was decided since).
pub(crate) fn mark_end(app: &AppHandle, id: Option<i64>, end: &str, only_if: Option<&str>) {
    use tauri::Manager;
    let Some(id) = id else {
        return;
    };
    let hm = app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
    if let Err(e) = hm.set_learning_end(id, end, only_if) {
        log::warn!("Learning: couldn't record how the watch ended: {e}");
    }
}

/// Enter is polled this often during an observation.
const POLL: Duration = Duration::from_millis(50);

/// Stops the Enter poller when the observation ends, a panic included.
struct Stop(std::sync::Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// F80–F83: watches the field the text was pasted into (in `window`, the
/// foreground window at release), then learns from what the user kept.
pub fn observe(
    app: &AppHandle,
    field: &crate::context::Field,
    inserted: &str,
    history_id: Option<i64>,
    app_name: String,
    terminal: bool,
    window: isize,
) {
    if !crate::settings::get_settings(app).learning_enabled {
        mark_end(app, history_id, "learning_off", None);
        return;
    }
    if !can_observe(field.caret_known, terminal) {
        log::debug!("Learning: not observing, the field's caret position is unknown");
        mark_end(app, history_id, "unreadable", None);
        return;
    }
    let started = Instant::now();
    let mut watch = Watch::new(inserted, terminal, &field.before, &field.after, started);
    let inserted = unify(inserted.trim());
    let id = OBSERVATION.fetch_add(1, Ordering::SeqCst) + 1;
    let failed = app.clone();
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("observe".into())
        .spawn(move || {
            if let Err(why) = crate::context::watch_focused(id, window) {
                log::debug!("Learning: not observing ({:?})", End::NotWatched(why));
                mark_end(&app, history_id, End::NotWatched(why).reason(), None);
                return;
            }
            // Enter is polled on a thread of its own: a slow reading never
            // hides a press.
            let pressed = std::sync::Arc::new(AtomicBool::new(false));
            let done = std::sync::Arc::new(AtomicBool::new(false));
            let _stop = Stop(done.clone());
            {
                let (pressed, done) = (pressed.clone(), done.clone());
                let _ = std::thread::Builder::new()
                    .name("observe-enter".into())
                    .spawn(move || {
                        let mut held = crate::context::enter_down();
                        while !done.load(Ordering::SeqCst) {
                            let down = crate::context::enter_down();
                            if down && !held {
                                pressed.store(true, Ordering::SeqCst);
                            }
                            held = down;
                            std::thread::sleep(POLL);
                        }
                    });
            }
            let end = 'watch: loop {
                let until = Instant::now() + watch.wait(Instant::now());
                while Instant::now() < until {
                    // A newer dictation ended this one: one immediate reading.
                    if OBSERVATION.load(Ordering::SeqCst) != id {
                        break 'watch End::NextDictation;
                    }
                    // Enter: read now, while a fix before the send may still show.
                    if pressed.swap(false, Ordering::SeqCst) {
                        watch.enter(Instant::now());
                        break;
                    }
                    std::thread::sleep(POLL.min(until.saturating_duration_since(Instant::now())));
                }
                let text = crate::context::read_watched(id, terminal);
                // A press during the reading came before what it shows.
                if pressed.swap(false, Ordering::SeqCst) {
                    watch.enter(Instant::now());
                }
                // Asked only just after Enter: a second UIA wait costs nothing else.
                let ended = if text.is_none()
                    && watch.just_entered(Instant::now())
                    && crate::context::watched_gone(id)
                {
                    watch.gone(Instant::now())
                } else {
                    watch.read(Instant::now(), text.as_deref())
                };
                if let Some(end) = ended {
                    break end;
                }
            };
            // EX-3: one more reading at the end event, no wait.
            let final_read = match end {
                End::Window | End::NextDictation | End::Emptied | End::AroundChanged => {
                    crate::context::read_watched(id, terminal)
                }
                _ => None,
            };
            log::debug!("Learning: {}", watch.diagnosis(final_read.as_deref()));
            let (end, last) = watch.kept(end, final_read.as_deref());
            let edited = last.as_ref().filter(|fin| {
                watch.may_learn(end, final_read.as_deref()) && worth_judging(&inserted, fin)
            });
            let locals = edited
                .map(|fin| local_candidates(&inserted, fin))
                .unwrap_or_default();
            let now = chrono::Utc::now().timestamp();
            // Guards decide first: local rules, then what memory already says.
            let found: Vec<Candidate> = with_memory(&app, |m| {
                if edited.is_some() {
                    note(m, Outcome::Observed, now);
                }
                let mut found = Vec::new();
                for (n, l) in locals.into_iter().enumerate() {
                    let reason = match l {
                        Local::Guarded(reason) => Err(reason),
                        Local::Candidate(c) => screen_candidate(m, c, now),
                    };
                    match reason {
                        Ok(c) => found.push(c),
                        Err(reason) => {
                            // A number, never the word (K): links a refusal to its reason.
                            log::debug!("Learning: candidate {n} → guarded ({reason})");
                            note(m, Outcome::Rejected(reason), now);
                        }
                    }
                }
                if edited.is_some() {
                    let _ = save(&app, m);
                }
                found
            });
            log::debug!(
                "Learning: observation ended ({end:?}) after {} readings in {} ms; \
                 edited: {}, candidates: {}",
                watch.reads(),
                started.elapsed().as_millis(),
                edited.is_some(),
                found.len()
            );
            let judged = edited.is_some()
                && crate::judge::judge_allowed(&crate::settings::get_settings(&app));
            mark_end(
                &app,
                history_id,
                motif(end, last.is_some(), judged || !found.is_empty()),
                None,
            );
            if let Some(fin) = edited {
                // EX-2: the validator decides each candidate in the background.
                if !found.is_empty() {
                    let (app, inserted, fin) = (app.clone(), inserted.clone(), fin.clone());
                    tauri::async_runtime::spawn(async move {
                        let decided =
                            crate::validator::validate(&app, &inserted, &fin, found).await;
                        // Switched off while the validator was retried.
                        let news = if crate::settings::get_settings(&app).learning_enabled {
                            record_decisions(&app, decided)
                        } else {
                            Vec::new()
                        };
                        if !news.is_empty() {
                            mark_end(&app, history_id, &learned_end(&news), None);
                        } else if !judged {
                            mark_end(&app, history_id, "nothing", Some("pending"));
                        }
                    });
                }
                // The judge reads the correction for style rules and fillers.
                if judged {
                    let lesson = Lesson {
                        inserted: inserted.clone(),
                        kept: fin.clone(),
                        app: app_name.clone(),
                        at: chrono::Utc::now().timestamp(),
                        tries: 0,
                        history_id,
                    };
                    // Kept before it is asked: a refusal or a quit loses nothing.
                    store_lesson(&app, lesson.clone());
                    tauri::async_runtime::spawn(crate::judge::run(app.clone(), lesson));
                }
            }
            // What the user kept feeds the next dictations' context.
            if let (Some(id), Some(fin)) = (history_id, &last) {
                use tauri::Manager;
                let hm = app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
                if let Err(e) = hm.set_kept_text(id, fin) {
                    log::warn!("Learning: couldn't record the kept text: {e}");
                }
            }
        });
    if spawned.is_err() {
        mark_end(&failed, history_id, "unreadable", None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_observed_without_a_known_caret() {
        assert!(can_observe(false, true));
        assert!(!can_observe(false, false));
        assert!(can_observe(true, false));
    }
}
