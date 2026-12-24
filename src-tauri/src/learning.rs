//! Handy Adaptive learning (F80–F98, simple version): after a paste, watch
//! the inserted region for a while, compare what the user kept with what was
//! inserted, and remember corrected names and terms. They go back to the
//! rewrite as spellings to respect. No keystroke is ever recorded: only the
//! field is read, and only the learned terms are stored, encrypted (D11).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::AppHandle;

pub(crate) mod commands;
mod store;
mod style;
#[cfg(test)]
mod test_support;
mod text;
mod verdicts;
mod watch;
mod words;

pub(crate) use store::{drop_lesson, lesson_kept};
pub use store::{
    forget_dictation, forget_lessons_of, resume_lessons, Learned, Lesson, Source, WordKind,
};
use store::{note, save, store_lesson, with_memory, Outcome};
#[cfg(test)]
pub(crate) use store::{prune, Memory};
pub use style::StyleRuleView;
pub(crate) use style::{changed_sentences, edges_only};
pub use text::distance;
use text::worth_judging;
pub(crate) use text::{key, unify};
pub(crate) use verdicts::learned_end;
#[cfg(test)]
pub(crate) use verdicts::record_decision;
use verdicts::record_decisions;
pub use verdicts::{record_verdicts, revalidate_pending};
use watch::{motif, End, Watch};
#[cfg(test)]
pub use words::candidates;
pub(crate) use words::judged_alone;
use words::local_candidates;
#[cfg(test)]
pub(crate) use words::mark_used;
pub(crate) use words::needs_validator;
#[cfg(test)]
pub(crate) use words::replace_heard;
pub(crate) use words::says;
pub use words::{touch_used, Candidate, LearnedNews};

/// The learned dictionary for the rewrite of `transcription` (≤ 80): the
/// words it sounds like with their heard forms, then every other active name.
pub fn terms_for(app: &AppHandle, transcription: &str, app_name: &str) -> Vec<String> {
    let now = chrono::Utc::now().timestamp();
    with_memory(app, |m| {
        crate::recall::relevant_terms(&m.words, transcription, app_name, now, 80)
    })
}

/// Learned terms alone (no heard forms), most used first: what the ASR gets.
pub fn plain_terms(app: &AppHandle) -> Vec<String> {
    with_memory(app, |m| crate::recall::asr_terms(&m.words))
}

/// Plan 5: the style category of a History label ("process · host").
pub(crate) fn rule_category(label: &str) -> crate::context::Content {
    let (process, host) = match label.split_once(" · ") {
        Some((p, h)) => (p, Some(h)),
        None => (label, None),
    };
    let (content, terminal) = crate::context::classify(&crate::context::process_key(process), host);
    style::style_category(content, terminal)
}

/// What the judge is shown of `category`: its rules with their ids, and the
/// latest rules the user refused there.
pub(crate) fn judge_view(
    app: &AppHandle,
    category: crate::context::Content,
) -> (Vec<(u64, String)>, Vec<String>) {
    with_memory(app, |m| style::judge_view(m, category))
}

/// The style rules the rewrite or a transformation gets in `app_name`: the
/// user's written preferences, then the active learned rules of its category
/// when learning is on (plan 6, `style::rules_sent`).
pub fn rules_sent(
    app: &AppHandle,
    app_name: &str,
    prefs: &[crate::settings::StylePreference],
    terminal: bool,
    learning_on: bool,
) -> Vec<String> {
    let category = rule_category(app_name);
    style::rules_sent(prefs, category, terminal, learning_on, || {
        with_memory(app, |m| style::rules_for(m, category))
    })
}

/// The custom words list changed: the user's words in memory follow it.
pub fn sync_manual_words(app: &AppHandle, words: &[String]) -> Result<(), String> {
    with_memory(app, |m| {
        if words::sync_manual(m, words, chrono::Utc::now().timestamp()) {
            save(app, m)
        } else {
            Ok(())
        }
    })
}

/// The learned words, not the ones the user added.
pub fn count(app: &AppHandle) -> usize {
    with_memory(app, |m| {
        m.words
            .iter()
            .filter(|w| w.source != store::Source::Manual)
            .count()
    })
}

/// N14: a dictation counts for a word on trial when its text was really kept:
/// a field emptied without Enter may have been erased.
pub(crate) fn confirms_trial(end: End, may_learn: bool) -> bool {
    may_learn && end != End::Emptied
}

/// A batch of context words is with the validator (N11): one at a time.
static CONTEXT_ASKING: AtomicBool = AtomicBool::new(false);

/// Learning may still read the screen: the user hasn't turned it off since.
/// [`may_go_on`] for a dictation, read now.
/// A lesson may still go to the judge: kept in memory, its app not
/// excluded since, its dictation neither deleted nor made private.
pub(crate) fn lesson_may_go(app: &AppHandle, l: &Lesson) -> bool {
    lesson_kept(app, l) && still_open(app, &l.app, false, l.history_id)
}

fn still_open(app: &AppHandle, label: &str, screen: bool, history_id: Option<i64>) -> bool {
    use tauri::Manager;
    let history = app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
    let open = history_id.is_none_or(|id| matches!(history.is_private(id), Ok(false)));
    may_go_on(&crate::settings::get_settings(app), label, screen, open)
}

/// Learning from the screen needs learning, context sending and the
/// rewrite's screen part all on.
pub(crate) fn context_allowed(s: &crate::settings::AppSettings) -> bool {
    s.learning_enabled && s.context_enabled && s.context_send_enabled && s.rewrite_context.screen
}

/// Past dictations that may go to a model as examples: none from an app
/// or site excluded since (plan 0 marks new ones private; older ones carry
/// only their label).
pub(crate) fn allowed_past(
    past: Vec<crate::managers::history::PastDictation>,
    s: &crate::settings::AppSettings,
) -> Vec<crate::managers::history::PastDictation> {
    past.into_iter()
        .filter(|p| !p.app.as_deref().is_some_and(|a| destination_excluded(a, s)))
        .collect()
}

/// The destination a dictation went to (its History label, "process ·
/// host") is now excluded: nothing of it may leave.
pub(crate) fn destination_excluded(label: &str, s: &crate::settings::AppSettings) -> bool {
    let (process, host) = match label.split_once(" · ") {
        Some((p, h)) => (p, Some(h)),
        None => (label, None),
    };
    !process.is_empty()
        && crate::context::is_excluded(
            &crate::context::process_key(process),
            host,
            &s.context_excluded_apps,
            &s.context_excluded_domains,
        )
}

/// Learning from a dictation may go on, checked again before each validator
/// try and each write: learning is on (for the screen, context sending too),
/// its app is not excluded, and `entry_open` (the dictation still exists and
/// is not private, or there is none).
pub(crate) fn may_go_on(
    s: &crate::settings::AppSettings,
    label: &str,
    screen: bool,
    entry_open: bool,
) -> bool {
    (if screen {
        context_allowed(s)
    } else {
        s.learning_enabled
    }) && !destination_excluded(label, s)
        && entry_open
}

/// Corrections already counted this session, `(dictation, term)`: one
/// dictation is one correction of a word, from the field or from History.
static CORRECTED: std::sync::Mutex<Vec<(i64, String)>> = std::sync::Mutex::new(Vec::new());

/// `true` the first time a dictation corrects `term`.
pub(crate) fn first_correction(id: i64, term: &str) -> bool {
    let key = (id, term.to_lowercase());
    let mut done = CORRECTED.lock().unwrap_or_else(|e| e.into_inner());
    if done.contains(&key) {
        return false;
    }
    done.push(key);
    true
}

/// One look at a dictation (`id`) takes each corrected word once across
/// looks (the field, then History), with all its forms in that look.
pub(crate) fn admit(id: Option<i64>, term: &str, admitted: &mut Vec<String>) -> bool {
    let Some(id) = id else {
        return true;
    };
    if admitted.iter().any(|t| words::same_term(t, term)) {
        return true;
    }
    let first = first_correction(id, term);
    if first {
        admitted.push(term.to_string());
    }
    first
}

/// Bumped by "Forget all": an answer asked before it is outdated.
static EPOCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn epoch() -> u64 {
    EPOCH.load(Ordering::SeqCst)
}

pub(crate) fn forget_epoch() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

/// The current observation; a newer dictation ends the older one.
static OBSERVATION: AtomicU64 = AtomicU64::new(0);
/// Ends the running observation now (a new dictation started): it learns
/// from its last reading before this dictation's rewrite (F98).
pub fn end_observation() {
    OBSERVATION.fetch_add(1, Ordering::SeqCst);
}

/// No rewrite ran: the user's confirmed formulas, then their learned names,
/// written locally.
pub fn apply_learned(app: &AppHandle, text: &str) -> String {
    with_memory(app, |m| words::written_locally(&m.words, text))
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
/// `raw` (the transcription) and `screen` (terms read on screen) feed
/// learning without a correction (N10, N11).
#[allow(clippy::too_many_arguments)]
pub fn observe(
    app: &AppHandle,
    field: &crate::context::Field,
    inserted: &str,
    history_id: Option<i64>,
    app_name: String,
    terminal: bool,
    window: isize,
    raw: &str,
    screen: &[String],
    // Weaver's draft: the text is a model's, so it says nothing of a style.
    words_only: bool,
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
    let (raw, screen) = (unify(raw.trim()), screen.to_vec());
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
            // Excluded, deleted or made private during the watch: nothing is
            // learned from it, and nothing of it goes to the validator or the judge.
            let open = still_open(&app, &app_name, false, history_id);
            let last = last.filter(|_| open);
            let edited = last.as_ref().filter(|fin| {
                watch.may_learn(end, final_read.as_deref()) && worth_judging(&inserted, fin)
            });
            let locals = edited
                .map(|fin| local_candidates(&inserted, fin))
                .unwrap_or_default();
            let now = chrono::Utc::now().timestamp();
            let kept = last
                .as_ref()
                .filter(|_| confirms_trial(end, watch.may_learn(end, final_read.as_deref())));
            let context = kept
                .filter(|_| still_open(&app, &app_name, true, history_id))
                .map(|fin| words::context_candidates(&raw, &inserted, fin, &screen))
                .unwrap_or_default();
            // Guards decide first: local rules, then what memory already says.
            // The epoch is read under the lock that prepares the batch.
            let (found, ask, prepared, counted) = with_memory(&app, |m| {
                // Checked again under the lock: excluded or deleted meanwhile.
                if !still_open(&app, &app_name, false, history_id) {
                    return (Vec::new(), Vec::new(), epoch(), Vec::new());
                }
                if edited.is_some() {
                    note(m, Outcome::Observed, now);
                }
                // N14: a word on trial the user kept intact counts once.
                let confirmed = kept.is_some_and(|fin| words::note_kept(m, fin));
                let (found, counted) = verdicts::screen_all(m, locals, history_id, &app_name, now);
                let ask = words::note_context(m, &context, now);
                if edited.is_some() || confirmed || !context.is_empty() {
                    let _ = save(&app, m);
                }
                (found, ask, epoch(), counted)
            });
            log::debug!(
                "Learning: {} context word(s) seen, {} to validate",
                context.len(),
                ask.len()
            );
            // N11: a context word is learned only on the validator's explicit
            // word, judged alone: its term, never the text nor a dictated word.
            // One batch at a time; skipped words wait for a next dictation.
            if !ask.is_empty() && !CONTEXT_ASKING.swap(true, Ordering::SeqCst) {
                let (app, app_name) = (app.clone(), app_name.clone());
                tauri::async_runtime::spawn(async move {
                    // Checked before each try and before writing: the user may
                    // turn the screen off or exclude this app meanwhile.
                    // The dictation may also have been deleted meanwhile.
                    let still = || still_open(&app, &app_name, true, history_id);
                    let screen = crate::clef::Ask::Screen;
                    let accepted: Option<Vec<Candidate>> =
                        crate::validator::verdicts(&app, screen, "", "", &ask, &still)
                            .await
                            .map(|v| {
                                v.into_iter()
                                    .filter(|(_, d)| *d == crate::validator::Decision::Active)
                                    .map(|(c, _)| c)
                                    .collect()
                            });
                    let sent = ask;
                    {
                        // Checked under the memory lock ("Forget all" takes it
                        // too): nothing changes between the check and the write.
                        with_memory(&app, |m| {
                            if prepared == epoch() && still() {
                                words::record_context(m, &sent, accepted.as_deref());
                                let _ = save(&app, m);
                            }
                        });
                    }
                    CONTEXT_ASKING.store(false, Ordering::SeqCst);
                });
            }
            log::debug!(
                "Learning: observation ended ({end:?}) after {} readings in {} ms; \
                 edited: {}, candidates: {}",
                watch.reads(),
                started.elapsed().as_millis(),
                edited.is_some(),
                found.len()
            );
            let judged = edited.is_some()
                && !words_only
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
                    let (app, inserted, fin, app_name) =
                        (app.clone(), inserted.clone(), fin.clone(), app_name.clone());
                    tauri::async_runtime::spawn(async move {
                        // Switched off, excluded or deleted while the validator was retried.
                        let still = || still_open(&app, &app_name, false, history_id);
                        let decided =
                            crate::validator::validate_while(&app, &inserted, &fin, found, &still)
                                .await;
                        let news = if still() {
                            record_decisions(&app, decided, &app_name, &counted, prepared, &still)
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
                if judged && still_open(&app, &app_name, false, history_id) {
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
    fn learning_stops_when_the_app_is_excluded_or_the_dictation_gone() {
        let mut s = crate::settings::AppSettings::default();
        s.learning_enabled = true;
        assert!(may_go_on(&s, "Code.exe", false, true));
        // Excluded during the watch or the validation.
        s.context_excluded_apps = vec!["code.exe".into()];
        assert!(!may_go_on(&s, "Code.exe", false, true));
        s.context_excluded_apps.clear();
        // Deleted, or made private, meanwhile.
        assert!(!may_go_on(&s, "Code.exe", false, false));
        // The screen needs context sending too; a correction does not.
        s.context_enabled = false;
        assert!(!may_go_on(&s, "Code.exe", true, true));
        assert!(may_go_on(&s, "Code.exe", false, true));
        s.learning_enabled = false;
        assert!(!may_go_on(&s, "Code.exe", false, true));
    }

    #[test]
    fn a_terminal_is_observed_without_a_known_caret() {
        assert!(can_observe(false, true));
        assert!(!can_observe(false, false));
        assert!(can_observe(true, false));
    }
}
