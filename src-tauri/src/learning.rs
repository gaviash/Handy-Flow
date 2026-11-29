//! Handy Adaptive learning (F80–F98, simple version): after a paste, watch
//! the inserted region for a while, compare what the user kept with what was
//! inserted, and remember corrected names and terms. They go back to the
//! rewrite as spellings to respect. No keystroke is ever recorded: only the
//! field is read, and only the learned terms are stored, encrypted (D11).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

mod store;
#[cfg(test)]
mod test_support;
mod text;
mod watch;
mod words;

pub(crate) use store::lesson_kept;
#[cfg(test)]
pub(crate) use store::prune;
use store::{
    answered, clear_rules, note, save, stats, store_lesson, with_memory, LearningStats, Outcome,
    StyleRule,
};
pub use store::{forget_lessons_of, resume_lessons, Learned, Lesson, Memory, WordKind};
pub use text::distance;
pub(crate) use text::key;
use text::{unify, worth_judging};
use watch::{motif, End, Watch};
#[cfg(test)]
pub use words::candidates;
#[cfg(test)]
pub(crate) use words::mark_used;
pub(crate) use words::replace_heard;
use words::{drop_form, forget_word, local_candidates, record_word, same_term, Local};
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

/// Applies the judge's style verdicts; returns the rules that became usable.
pub(crate) fn apply_verdicts(
    m: &mut Memory,
    verdicts: &[crate::judge::Verdict],
    now: i64,
) -> Vec<LearnedNews> {
    // A rule repeated within one reply is still one sighting.
    let mut counted_rules: Vec<usize> = Vec::new();
    use crate::judge::VerdictKind;
    let mut news = Vec::new();
    for v in verdicts {
        match v.kind {
            VerdictKind::StyleRule | VerdictKind::Filler => {
                // The judge's number, else the same text: a rule repeated
                // without `same_as` still counts as a second sighting.
                let same_text = v.rule.as_deref().map(str::trim).and_then(|t| {
                    m.rules
                        .iter()
                        .position(|r| r.rule.trim().eq_ignore_ascii_case(t))
                });
                let index = v.same_as.or(same_text);
                if index.is_some_and(|i| counted_rules.contains(&i)) {
                    continue;
                }
                match index.and_then(|i| m.rules.get_mut(i)) {
                    Some(r) => {
                        counted_rules.extend(index);
                        r.count += 1;
                        r.last_seen = now;
                        // Two sightings, whatever the judge says about history.
                        if !r.active && r.count >= 2 {
                            r.active = true;
                            news.push(LearnedNews::Rule {
                                rule: r.rule.clone(),
                            });
                        }
                    }
                    None => {
                        let Some(rule) = v.rule.as_deref().map(str::trim).filter(|r| !r.is_empty())
                        else {
                            continue;
                        };
                        m.rules.push(StyleRule {
                            rule: rule.into(),
                            count: 1,
                            active: false,
                            last_seen: now,
                            apps: Vec::new(),
                        });
                        counted_rules.push(m.rules.len() - 1);
                    }
                }
            }
            VerdictKind::ContentChange | VerdictKind::Unclear => {}
        }
    }
    news
}

/// `same_as` from an index in `rules_sent` to the same rule's index now. A
/// verdict about a rule deleted during the call is dropped, so it can't come
/// back; an index the judge made up is a new rule.
fn remap_same_as(
    verdicts: &[crate::judge::Verdict],
    rules_sent: &[String],
    rules_now: &[StyleRule],
) -> Vec<crate::judge::Verdict> {
    verdicts
        .iter()
        .filter_map(|v| {
            let same_as = match v.same_as.and_then(|i| rules_sent.get(i)) {
                Some(t) => Some(rules_now.iter().position(|r| &r.rule == t)?),
                None => None,
            };
            Some(crate::judge::Verdict {
                same_as,
                ..v.clone()
            })
        })
        .collect()
}

/// Stores the judge's verdicts and announces what became usable.
/// `rules_sent` is the numbered list the judge saw: rules may have been
/// deleted or pruned during the call, so `same_as` is matched by text.
/// The judge's answer to `lesson`: its verdicts and the lesson's leaving,
/// saved together. `None` when the lesson was cleared since it was asked:
/// its verdicts would bring cleared rules back.
pub fn record_verdicts(
    app: &AppHandle,
    lesson: &Lesson,
    verdicts: &[crate::judge::Verdict],
    rules_sent: &[String],
) -> Option<Vec<LearnedNews>> {
    let now = chrono::Utc::now().timestamp();
    let news = with_memory(app, |m| {
        if !answered(m, lesson) {
            return None;
        }
        let verdicts = remap_same_as(verdicts, rules_sent, &m.rules);
        let news = apply_verdicts(m, &verdicts, now);
        save(app, m).ok().map(|_| news)
    })?;
    if !news.is_empty() {
        log::info!("Learning: the judge made {} rule(s) usable", news.len());
        let _ = app.emit("learned-words", &news);
        announce(app, &news);
    }
    Some(news)
}

/// The history's line once learning answered: what it learned, or nothing.
pub(crate) fn learned_end(news: &[LearnedNews]) -> String {
    if news.is_empty() {
        "nothing".into()
    } else {
        let labels: Vec<&str> = news.iter().map(LearnedNews::label).collect();
        format!("learned:{}", labels.join(", "))
    }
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

/// Stores one validated candidate: active at once, pending a second
/// sighting, or nothing.
pub(crate) fn record_decision(
    m: &mut Memory,
    mut c: Candidate,
    d: &crate::validator::Decision,
    now: i64,
) -> Option<LearnedNews> {
    use crate::validator::Decision;
    // Undone while the validator was answering: stays undone.
    if memory_guard(m, &c) == Some("undone") {
        return None;
    }
    c.kind = match d {
        Decision::Active => WordKind::Term,
        Decision::Pending => WordKind::Misheard,
        Decision::Rejected(_) => return None,
    };
    log::info!(
        "Learned a spelling ({} chars, {:?})",
        c.term.chars().count(),
        d
    );
    record_word(m, &c, now)
}

/// EX-5: pending words sent once to the validator, one candidate per word
/// (its latest heard form). Empty once done.
pub(crate) fn pending_candidates(m: &Memory) -> Vec<Candidate> {
    if m.revalidated_at != 0 {
        return Vec::new();
    }
    m.words
        .iter()
        .filter(|w| !w.active)
        .filter_map(|w| {
            Some(Candidate {
                term: w.term.clone(),
                heard: w.heard.last()?.clone(),
                kind: w.kind,
            })
        })
        .collect()
}

/// The validator's reply on pending words: accepted → active, refused →
/// removed; a void or missing reply changes nothing (retried at next start).
pub(crate) fn apply_revalidation(
    m: &mut Memory,
    sent: &[Candidate],
    reply: Option<&str>,
    now: i64,
) -> Vec<LearnedNews> {
    let Some(accepted) = reply.and_then(|r| crate::validator::parse_reply(r, sent)) else {
        return Vec::new();
    };
    let mut news = Vec::new();
    let mut note_later = Vec::new();
    for c in sent {
        let ok = accepted.iter().any(|(a, _)| a == c);
        if let Some(w) = m
            .words
            .iter_mut()
            .find(|w| !w.active && same_term(&w.term, &c.term))
        {
            if ok {
                w.active = true;
                w.kind = WordKind::Term;
                note_later.push(Outcome::Learned);
                news.push(LearnedNews::Word {
                    term: w.term.clone(),
                    heard: c.heard.clone(),
                });
            } else if w.heard.last() == Some(&c.heard) {
                w.heard.clear();
                note_later.push(Outcome::Rejected("refused"));
            }
        }
    }
    for o in note_later {
        note(m, o, now);
    }
    m.words.retain(|w| !w.heard.is_empty());
    m.revalidated_at = now;
    news
}

/// EX-5: once after startup, the words still pending go to the validator.
pub async fn revalidate_pending(app: AppHandle) {
    let now = chrono::Utc::now().timestamp();
    let sent = with_memory(&app, |m| {
        let sent = pending_candidates(m);
        if sent.is_empty() && m.revalidated_at == 0 {
            m.revalidated_at = now;
            let _ = save(&app, m);
        }
        sent
    });
    if sent.is_empty() {
        return;
    }
    let reply = crate::validator::ask(&app, crate::validator::message("", "", &sent)).await;
    let news = with_memory(&app, |m| {
        let news = apply_revalidation(m, &sent, reply.as_deref(), now);
        if reply.is_some() {
            if save(&app, m).is_err() {
                return Vec::new();
            }
        }
        news
    });
    log::info!(
        "Learning: {} pending word(s) re-validated, {} made usable",
        sent.len(),
        news.len()
    );
    if !news.is_empty() {
        let _ = app.emit("learned-words", &news);
        announce(&app, &news);
    }
}

/// Stores the decided candidates and announces what became usable (F95:
/// once, grouped, with an undo).
fn record_decisions(
    app: &AppHandle,
    decided: Vec<(Candidate, crate::validator::Decision)>,
) -> Vec<LearnedNews> {
    let now = chrono::Utc::now().timestamp();
    let news: Vec<LearnedNews> = with_memory(app, |m| {
        let news = decided
            .into_iter()
            .filter_map(|(c, d)| {
                use crate::validator::Decision;
                let o = match &d {
                    Decision::Active => Outcome::Learned,
                    Decision::Pending => Outcome::Pending,
                    Decision::Rejected(r) => Outcome::Rejected(r),
                };
                note(m, o, now);
                record_decision(m, c, &d, now)
            })
            .collect();
        if save(app, m).is_ok() {
            news
        } else {
            Vec::new()
        }
    });
    if !news.is_empty() {
        let _ = app.emit("learned-words", &news);
        announce(app, &news);
    }
    news
}

/// What memory alone decides about a candidate: a pair the user undid, or a
/// A candidate memory doesn't need to ask about, or why not. A known word
/// corrected again is one more confirmation: without it, `replace_heard`
/// never applies a word the rewrite didn't fix (count + used stays at 1).
pub(crate) fn screen_candidate(
    m: &mut Memory,
    c: Candidate,
    now: i64,
) -> Result<Candidate, &'static str> {
    match memory_guard(m, &c) {
        Some("known") => {
            record_word(m, &c, now);
            Err("known")
        }
        Some(reason) => Err(reason),
        None => Ok(c),
    }
}

/// word already active with this heard form (nothing to ask).
pub(crate) fn memory_guard(m: &Memory, c: &Candidate) -> Option<&'static str> {
    let pair = (c.heard.to_lowercase(), c.term.to_lowercase());
    if m.refused.contains(&pair) {
        return Some("undone");
    }
    m.words
        .iter()
        .any(|w| {
            w.active
                && same_term(&w.term, &c.term)
                && w.heard.iter().any(|h| same_term(h, &c.heard))
        })
        .then_some("known")
}

/// F95, as Wispr: the overlay pill says what was learned, over the window the
/// user dictates into, with the system's notification sound.
/// Waits for no dictation to hold the pill; false if one still does.
fn pill_free(is_showing: impl Fn() -> bool, tries: u32, wait: Duration) -> bool {
    for _ in 0..tries {
        if !is_showing() {
            return true;
        }
        std::thread::sleep(wait);
    }
    !is_showing()
}

fn announce(app: &AppHandle, news: &[LearnedNews]) {
    use crate::notices::{Notice, NoticeCode, NoticeSource};
    let labels: Vec<&str> = news.iter().map(LearnedNews::label).collect();
    let (app, detail) = (app.clone(), labels.join(", "));
    std::thread::spawn(move || {
        // A dictation on the pill goes first, however long. Still there after
        // 5 min: the pill is left alone (the main window still shows the news).
        let showing = crate::overlay::is_session_showing;
        if !pill_free(showing, 1200, Duration::from_millis(250)) {
            return;
        }
        crate::overlay::show_overlay_notice(
            &app,
            &Notice::new(NoticeCode::WordsLearned, NoticeSource::Dictation).with_detail(detail),
        );
        if crate::settings::get_settings(&app).learned_sound_enabled {
            play_notification_sound();
        }
    });
}

#[cfg(windows)]
fn play_notification_sound() {
    use windows::core::w;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    // SAFETY: a static alias string; the sound plays asynchronously.
    unsafe {
        let _ = PlaySoundW(
            w!("Notification.Default"),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(not(windows))]
fn play_notification_sound() {}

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
    fn learned_news_never_takes_the_pill_from_a_dictation() {
        let none = Duration::ZERO;
        assert!(pill_free(|| false, 3, none));
        // A dictation still on the pill after the wait: the pill is left alone.
        assert!(!pill_free(|| true, 3, none));
    }

    #[test]
    fn pending_words_are_revalidated_once() {
        let pending = |term: &str, heard: &str| Learned {
            term: term.into(),
            heard: vec![heard.into()],
            count: 1,
            last_seen: 0,
            kind: WordKind::Misheard,
            active: false,
            used: 0,
            source: Default::default(),
        };
        let mut m = Memory {
            words: vec![
                pending("specs", "spikes"),
                pending("slop", "slope"),
                pending("devra correspondre", "devrait correspondre"),
            ],
            ..Default::default()
        };
        let sent = pending_candidates(&m);
        assert_eq!(sent.len(), 3);
        // Void or unreachable: nothing changes, retried at the next start.
        assert!(apply_revalidation(&mut m, &sent, None, 5).is_empty());
        assert!(apply_revalidation(&mut m, &sent, Some("nope"), 5).is_empty());
        assert_eq!((m.words.len(), m.revalidated_at), (3, 0));
        let reply = r#"{"accepted":[{"heard":"spikes","term":"specs","kind":"technical"},
            {"heard":"slope","term":"slop","kind":"technical"}]}"#;
        let news = apply_revalidation(&mut m, &sent, Some(reply), 5);
        assert_eq!(news.len(), 2);
        let terms: Vec<(&str, bool, WordKind)> = m
            .words
            .iter()
            .map(|w| (w.term.as_str(), w.active, w.kind))
            .collect();
        assert_eq!(
            terms,
            vec![
                ("specs", true, WordKind::Term),
                ("slop", true, WordKind::Term)
            ]
        );
        assert_eq!(m.revalidated_at, 5);
        // Done once: nothing is sent again.
        assert!(pending_candidates(&m).is_empty());
    }

    #[test]
    fn a_terminal_is_observed_without_a_known_caret() {
        assert!(can_observe(false, true));
        assert!(!can_observe(false, false));
        assert!(can_observe(true, false));
    }

    #[test]
    fn a_style_rule_needs_two_sightings() {
        use crate::judge::{Verdict, VerdictKind};
        let rule = "Toujours vouvoyer.";
        let v = |same_as| Verdict {
            kind: VerdictKind::StyleRule,
            rule: Some(rule.into()),
            same_as,
            consistent_with_history: true,
        };
        let mut m = Memory::default();
        assert!(apply_verdicts(&mut m, &[v(None)], 0).is_empty());
        assert!(!m.rules[0].active);
        let news = apply_verdicts(&mut m, &[v(Some(0))], 1);
        assert!(m.rules[0].active);
        assert_eq!(news, vec![LearnedNews::Rule { rule: rule.into() }]);
    }

    #[test]
    fn a_repeated_rule_counts_even_without_same_as() {
        use crate::judge::{Verdict, VerdictKind};
        let v = Verdict {
            kind: VerdictKind::StyleRule,
            rule: Some("Toujours vouvoyer.".into()),
            same_as: None,
            consistent_with_history: false,
        };
        let mut m = Memory::default();
        apply_verdicts(&mut m, &[v.clone()], 0);
        apply_verdicts(&mut m, &[v], 1);
        assert_eq!(m.rules.len(), 1);
        assert!(m.rules[0].active);
    }

    #[test]
    fn one_reply_counts_a_rule_once() {
        use crate::judge::{Verdict, VerdictKind};
        let v = Verdict {
            kind: VerdictKind::StyleRule,
            rule: Some("Toujours vouvoyer.".into()),
            same_as: None,
            consistent_with_history: false,
        };
        let mut m = Memory::default();
        apply_verdicts(&mut m, &[v.clone(), v], 0);
        assert_eq!((m.rules.len(), m.rules[0].count), (1, 1));
        assert!(!m.rules[0].active);
    }

    #[test]
    fn same_as_follows_the_rule_text_not_its_old_position() {
        use crate::judge::{Verdict, VerdictKind};
        let rule = |r: &str| StyleRule {
            rule: r.into(),
            count: 1,
            active: false,
            last_seen: 0,
            apps: Vec::new(),
        };
        let v = |same_as, text: Option<&str>| Verdict {
            kind: VerdictKind::StyleRule,
            rule: text.map(Into::into),
            same_as,
            consistent_with_history: true,
        };
        let sent = vec!["A".to_string(), "B".to_string()];
        // "A" was deleted during the call: the judge's 1 ("B") is now 0, its 0
        // is dropped, and an index it made up stays a new rule.
        let mut m = Memory {
            rules: vec![rule("B")],
            ..Default::default()
        };
        let verdicts = [
            v(Some(1), None),
            v(Some(0), Some("A")),
            v(Some(9), Some("C")),
        ];
        let out = remap_same_as(&verdicts, &sent, &m.rules);
        let got: Vec<_> = out.iter().map(|v| v.same_as).collect();
        assert_eq!(got, vec![Some(0), None]);
        apply_verdicts(&mut m, &out, 1);
        let rules: Vec<_> = m.rules.iter().map(|r| r.rule.as_str()).collect();
        assert_eq!(rules, vec!["B", "C"], "the deleted rule never comes back");
        assert_eq!(m.rules[0].count, 2);
    }

    #[test]
    fn verdicts_respect_the_guards() {
        use crate::judge::{Verdict, VerdictKind};
        let v = |kind, rule: Option<&str>, same_as, ok| Verdict {
            kind,
            rule: rule.map(Into::into),
            same_as,
            consistent_with_history: ok,
        };
        let mut m = Memory::default();
        // A meaning change learns nothing.
        apply_verdicts(
            &mut m,
            &[v(VerdictKind::ContentChange, None, None, true)],
            0,
        );
        assert!(m.words.is_empty() && m.rules.is_empty());
        // A lone rule not backed by history waits for a second sighting.
        let rule = "Préférer « de manière claire et concise ».";
        apply_verdicts(
            &mut m,
            &[v(VerdictKind::StyleRule, Some(rule), None, false)],
            0,
        );
        assert!(!m.rules[0].active);
        let on = apply_verdicts(
            &mut m,
            &[v(VerdictKind::StyleRule, Some("…"), Some(0), false)],
            1,
        );
        assert!(m.rules[0].active && m.rules[0].count == 2);
        assert_eq!(on, vec![LearnedNews::Rule { rule: rule.into() }]);
        // Even "consistent with history", a new rule waits for a second sighting.
        let filler = v(
            VerdictKind::Filler,
            Some("Supprimer « donc voilà »."),
            None,
            true,
        );
        apply_verdicts(&mut m, &[filler], 2);
        assert!(!m.rules[1].active);
        // A `same_as` out of range is a new rule, not a crash.
        apply_verdicts(
            &mut m,
            &[v(VerdictKind::StyleRule, Some("Autre."), Some(99), false)],
            3,
        );
        assert_eq!(m.rules.len(), 3);
    }
}
