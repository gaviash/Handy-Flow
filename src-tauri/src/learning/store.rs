//! The learning memory and its persistence: learned words, style rules,
//! pending lessons and statistics, kept encrypted in `learned.bin` (D11).
//! Functions on `&mut Memory` are pure; `with_memory` and `save` do the I/O.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

use super::text::JUDGED_CHARS;
use super::words::{is_grammar_change, sync_manual};

/// A learned spelling: `term` is what the user wrote, `heard` every form that
/// was inserted for it ("Quen", "Quinn" → "Qwen"), most recent last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Learned {
    pub term: String,
    #[serde(deserialize_with = "one_or_many")]
    pub heard: Vec<String>,
    pub count: u32,
    /// Unix seconds.
    pub last_seen: i64,
    #[serde(default)]
    pub kind: WordKind,
    /// A pending word (seen once, needs a second sighting) is not used yet.
    #[serde(default = "yes")]
    pub active: bool,
    /// Pasted texts that held the term (Wispr `frequencyUsed`, E78).
    #[serde(default)]
    pub used: u32,
    #[serde(default)]
    pub source: Source,
    /// Rule 3: where a hint pair was corrected; empty means everywhere (and
    /// is what words learned before it have).
    #[serde(default)]
    pub apps: Vec<String>,
    /// N14: learned without a correction (signals A/B), not yet confirmed;
    /// sent neither to the speech model nor bare to the rewrite.
    #[serde(default)]
    pub trial: bool,
    /// N14: dictations the user kept with the word intact.
    #[serde(default)]
    pub kept_count: u32,
}

/// Where a learned entry comes from (EX-6.1). The user's own words are
/// `settings.custom_words`, not entries here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    UserEdits,
    /// Reserved: words read on screen (Wispr `app_context`, off there too).
    AppContext,
    /// Added by the user (the custom words): never forgotten, never changed
    /// by learning, mirrored in `settings.custom_words`.
    Manual,
}

fn yes() -> bool {
    true
}

/// A name or technical term, or a common word the recognizer mishears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum WordKind {
    #[default]
    Term,
    Misheard,
    /// Rules 12–13: said one way, written another ("point MD" → ".md").
    Spoken,
}

/// One dictation whose correction showed a style rule (plan 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Support {
    pub history_id: i64,
    /// Unix seconds of the dictation's watch (`Lesson::at`), not of the answer.
    pub at: i64,
}

/// A general writing preference drawn from the user's corrections by the
/// judge (plan 5), for one category of apps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct StyleRule {
    /// Stable, never reused (`Memory::next_rule_id`).
    pub id: u64,
    pub rule: String,
    pub category: crate::context::Content,
    /// The dictations that showed it, one per dictation, the latest kept.
    pub supports: Vec<Support>,
    /// Kept by the user: active, never retired by the judge.
    #[serde(default)]
    pub by_user: bool,
    /// Unix seconds.
    pub last_seen: i64,
    /// Was active once: the judge neither supports nor retires it any more,
    /// so a rule the rewrite applied never backs itself up (plan 5, C1).
    #[serde(default)]
    pub ever_active: bool,
}

/// Everything learned, as stored (encrypted) in `learned.bin`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Memory {
    pub words: Vec<Learned>,
    /// Plan 5: stored as "style"; the rules of before (stored as "rules",
    /// too specific) are not read, so they leave once.
    #[serde(default, rename = "style")]
    pub rules: Vec<StyleRule>,
    /// Rules the user undid or removed, `(category, normalized text)`: never
    /// created again.
    #[serde(default)]
    pub refused_rules: Vec<(crate::context::Content, String)>,
    #[serde(default)]
    pub next_rule_id: u64,
    /// Unix seconds of the one re-validation of pending words (EX-5); 0 = not yet.
    #[serde(default)]
    pub revalidated_at: i64,
    /// Pairs the user undid, `(heard, term)` lowercased: never learned again (EX-6.2).
    #[serde(default)]
    pub refused: Vec<(String, String)>,
    /// Terms the validator refused as context words (N11), lowercased: never
    /// asked again from the screen; a correction still teaches them.
    #[serde(default)]
    pub context_refused: Vec<String>,
    /// What learning decided over the last 30 days (EX-7.2).
    #[serde(default)]
    pub events: Vec<Event>,
    /// Style lessons the judge hasn't answered yet (plan 3, K0).
    #[serde(default)]
    pub lessons: Vec<Lesson>,
    /// Words the user deleted from the list, with when, lowercased: an answer
    /// asked before can't bring them back (never written to disk).
    #[serde(skip)]
    pub deleted: Vec<(String, i64)>,
}

/// How long a deleted word ignores the validator's late answers: longer
/// than any validator try with its retries.
pub(crate) const DELETED_FOR_S: i64 = 600;

/// A correction sent to the judge and not answered yet: kept (encrypted, as
/// the rest of memory) so a refusal or a restart doesn't lose it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    pub inserted: String,
    pub kept: String,
    pub app: String,
    /// Unix seconds.
    pub at: i64,
    /// Times it was asked again after the first.
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub history_id: Option<i64>,
}

/// Lessons kept this long, at most this many (plan 3, rule 11).
const LESSON_DAYS: i64 = 7;
const LESSONS_MAX: usize = 50;

/// Keeps `l` until the judge answers it; the same correction again counts
/// one more try. One too long for the judge is not kept.
pub(crate) fn keep_lesson(m: &mut Memory, l: Lesson, now: i64) {
    if l.inserted.chars().count() > JUDGED_CHARS || l.kept.chars().count() > JUDGED_CHARS {
        return;
    }
    match m.lessons.iter_mut().find(|x| x.is(&l)) {
        Some(x) => x.tries += 1,
        None => m.lessons.push(l),
    }
    prune_lessons(m, now);
}

/// The judge answered: the lesson leaves.
/// The judge answered `l`: it leaves; `false` when it was gone already
/// (cleared since it was asked).
pub(crate) fn answered(m: &mut Memory, l: &Lesson) -> bool {
    let before = m.lessons.len();
    m.lessons.retain(|x| !x.is(l));
    m.lessons.len() < before
}

impl Lesson {
    /// The same correction of the same dictation (its tries and date aside).
    pub(super) fn is(&self, other: &Lesson) -> bool {
        (&self.inserted, &self.kept, self.history_id)
            == (&other.inserted, &other.kept, other.history_id)
    }
}

fn prune_lessons(m: &mut Memory, now: i64) {
    m.lessons.retain(|l| l.at >= now - LESSON_DAYS * 86_400);
    let over = m.lessons.len().saturating_sub(LESSONS_MAX);
    m.lessons.drain(..over);
}

/// The lessons of dictation `id`, deleted from the history: never sent again.
pub(crate) fn drop_lessons_of(m: &mut Memory, id: i64) {
    m.lessons.retain(|l| l.history_id != Some(id));
}

/// [`drop_lessons_of`], saved (a history entry was deleted).
pub fn forget_lessons_of(app: &AppHandle, id: i64) {
    with_memory(app, |m| {
        let before = m.lessons.len();
        drop_lessons_of(m, id);
        if m.lessons.len() < before {
            let _ = save(app, m);
        }
    });
}

/// The user deleted dictation `id`: its lessons are never sent, and it
/// supports no style rule any more (the retention calls
/// [`forget_lessons_of`] only: its rules keep their supports).
pub fn forget_dictation(app: &AppHandle, id: i64) {
    with_memory(app, |m| {
        let before = (m.lessons.len(), m.rules.clone());
        drop_lessons_of(m, id);
        super::style::drop_supports_of(m, id);
        if (m.lessons.len(), &m.rules) != (before.0, &before.1) {
            let _ = save(app, m);
        }
    });
}

/// `l` can't be judged (no dictation to stand for): it leaves, saved.
pub(crate) fn drop_lesson(app: &AppHandle, l: &Lesson) {
    with_memory(app, |m| {
        if answered(m, l) {
            let _ = save(app, m);
        }
    });
}

/// `l` is still waiting for the judge (not answered, cleared nor deleted).
pub(crate) fn lesson_kept(app: &AppHandle, l: &Lesson) -> bool {
    with_memory(app, |m| m.lessons.iter().any(|x| x.is(l)))
}

/// "Forget all": the learned words go, the user's own words stay.
pub(super) fn clear_words(m: &mut Memory) {
    m.words.retain(|w| w.source == Source::Manual);
}

/// The style rules go, and with them the lessons that would bring them back.
/// The refused rules stay refused.
pub(super) fn clear_rules(m: &mut Memory) {
    m.rules.clear();
    m.lessons.clear();
}

/// When the `i`-th lesson kept is asked again at start: one every 10 s, so
/// they never come as a burst against the provider's quota (J C8).
fn lesson_delay(i: usize) -> Duration {
    Duration::from_secs(10 * (i as u64 + 1))
}

/// At start: the lessons kept go back to the judge, one by one.
pub fn resume_lessons(app: &AppHandle) {
    // Learning off: they would stop at once, after rewriting learned.bin.
    if !crate::judge::judge_allowed(&crate::settings::get_settings(app)) {
        return;
    }
    let lessons = with_memory(app, |m| m.lessons.clone());
    if !lessons.is_empty() {
        log::debug!("Learning: {} lesson(s) asked again", lessons.len());
    }
    for (i, l) in lessons.into_iter().enumerate() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(lesson_delay(i)).await;
            // Cleared or expired while waiting: it never comes back.
            let kept = with_memory(&app, |m| {
                let found = m.lessons.iter_mut().find(|x| x.is(&l));
                found.map(|x| x.tries += 1).is_some()
            });
            if kept {
                crate::judge::run(app, l).await;
            }
        });
    }
}

/// [`keep_lesson`], saved.
pub(crate) fn store_lesson(app: &AppHandle, l: Lesson) {
    let now = chrono::Utc::now().timestamp();
    with_memory(app, |m| {
        keep_lesson(m, l, now);
        let _ = save(app, m);
    });
}

/// One learning decision, kept 30 days for the counters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    /// "observed", "learned", "pending" or "rejected:<reason>".
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Observed,
    Learned,
    Pending,
    Rejected(&'static str),
}

/// The counters shown in Settings → Learning.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Type)]
pub struct LearningStats {
    pub observed: u32,
    pub learned: u32,
    pub pending: u32,
    pub rejected: u32,
    /// Rejections per reason, most frequent first.
    pub rejected_by: Vec<(String, u32)>,
}

const STATS_DAYS: i64 = 30;
const EVENTS_MAX: usize = 5000;

/// Counts one decision and forgets those older than 30 days.
pub(crate) fn note(m: &mut Memory, o: Outcome, now: i64) {
    let what = match o {
        Outcome::Observed => "observed".to_string(),
        Outcome::Learned => "learned".to_string(),
        Outcome::Pending => "pending".to_string(),
        Outcome::Rejected(r) => format!("rejected:{r}"),
    };
    m.events.retain(|e| e.at > now - STATS_DAYS * 86_400);
    m.events.push(Event { at: now, what });
    if m.events.len() > EVENTS_MAX {
        m.events.remove(0);
    }
}

pub(crate) fn stats(m: &Memory, now: i64) -> LearningStats {
    let mut s = LearningStats::default();
    for e in m.events.iter().filter(|e| e.at > now - STATS_DAYS * 86_400) {
        match e.what.as_str() {
            "observed" => s.observed += 1,
            "learned" => s.learned += 1,
            "pending" => s.pending += 1,
            other => {
                s.rejected += 1;
                let reason = other.strip_prefix("rejected:").unwrap_or(other);
                match s.rejected_by.iter_mut().find(|(r, _)| r == reason) {
                    Some((_, n)) => *n += 1,
                    None => s.rejected_by.push((reason.to_string(), 1)),
                }
            }
        }
    }
    s.rejected_by
        .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    s
}

pub const WORDS_MAX: usize = 2000;
pub(super) const PENDING_DAYS: i64 = 30;

/// Reads the memory, including the older format: a bare array of words.
fn parse_memory(json: &[u8]) -> Result<Memory, serde_json::Error> {
    serde_json::from_slice::<Memory>(json).or_else(|_| {
        serde_json::from_slice::<Vec<Learned>>(json).map(|words| Memory {
            words,
            rules: Vec::new(),
            revalidated_at: 0,
            ..Memory::default()
        })
    })
}

/// Drops words neither corrected nor dictated for 30 days, pending style rules
/// unseen as long, then the least used and oldest entries over the caps.
pub(crate) fn prune(m: &mut Memory, now: i64) {
    let expired = now - PENDING_DAYS * 86_400;
    // Grammar fixes learned before 0.2.6 as misheard words leave.
    for w in m.words.iter_mut().filter(|w| w.kind == WordKind::Misheard) {
        let term = w.term.clone();
        w.heard.retain(|h| !is_grammar_change(h, &term));
    }
    // Wispr never expires its dictionary: only pending words leave. A word
    // the user added needs no heard form.
    m.words.retain(|w| {
        (w.active || w.last_seen >= expired)
            && (!w.heard.is_empty() || w.source != Source::UserEdits)
    });
    m.rules.retain(|r| r.active() || r.last_seen >= expired);
    prune_lessons(m, now);
    // The cap counts learned words only: the user's own words never go.
    let mine = m
        .words
        .iter()
        .filter(|w| w.source == Source::Manual)
        .count();
    if m.words.len() - mine > WORDS_MAX {
        m.words.sort_by(|a, b| {
            (b.source == Source::Manual)
                .cmp(&(a.source == Source::Manual))
                .then(b.used.cmp(&a.used))
                .then(b.count.cmp(&a.count))
                .then(b.last_seen.cmp(&a.last_seen))
        });
        m.words.truncate(mine + WORDS_MAX);
    }
}

/// Forms heard kept per learned word.
const HEARD_MAX: usize = 10;

/// Memory saved before several heard forms held a single string.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Heard {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Heard::deserialize(d)? {
        Heard::One(s) => vec![s],
        Heard::Many(v) => v,
    })
}

/// Adds a heard form to a learned word; `true` if it's a new one.
pub(super) fn add_heard(l: &mut Learned, heard: String) -> bool {
    if l.heard.iter().any(|h| h.eq_ignore_ascii_case(&heard)) {
        return false;
    }
    l.heard.push(heard);
    if l.heard.len() > HEARD_MAX {
        l.heard.remove(0);
    }
    true
}

static MEMORY: Mutex<Option<Memory>> = Mutex::new(None);
static MEMORY_UNSAFE_TO_SAVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn load_memory(path: &std::path::Path) -> Result<(Memory, Option<PathBuf>), String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Memory::default(), None)),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    if let Some(memory) = dpapi::run(&bytes, false).and_then(|b| parse_memory(&b).ok()) {
        return Ok((memory, None));
    }
    let backup = path.with_extension(format!(
        "bad-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S%.f")
    ));
    std::fs::rename(path, &backup)
        .map_err(|e| format!("Cannot preserve {}: {e}", path.display()))?;
    MEMORY_SET_ASIDE.store(true, Ordering::SeqCst);
    Ok((Memory::default(), Some(backup)))
}

fn memory_path(app: &AppHandle) -> Option<PathBuf> {
    crate::portable::app_data_dir(app)
        .ok()
        .map(|d| d.join("learned.bin"))
}

#[cfg(windows)]
use crate::dpapi;

#[cfg(not(windows))]
mod dpapi {
    // shortcut: no at-rest encryption outside Windows (fork scope is Windows).
    pub fn run(data: &[u8], _protect: bool) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

pub(super) fn with_memory<T>(app: &AppHandle, f: impl FnOnce(&mut Memory) -> T) -> T {
    let mut guard = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    let entries = guard.get_or_insert_with(|| {
        let mut memory = load_or_default(app);
        // The custom words are the source of the user's own words: memory
        // follows them, even after a failed save or a rollback.
        let words = crate::settings::get_settings(app).custom_words;
        if sync_manual(&mut memory, &words, chrono::Utc::now().timestamp()) {
            let _ = save(app, &mut memory);
        }
        memory
    });
    // Expired words leave even when nothing is saved for a while.
    prune(entries, chrono::Utc::now().timestamp());
    f(entries)
}

/// The memory on disk, or an empty one when it can't be read (the user is told).
fn load_or_default(app: &AppHandle) -> Memory {
    let result = memory_path(app)
        .ok_or_else(|| "Cannot locate learned memory".to_string())
        .and_then(|p| load_memory(&p));
    match result {
        Ok((memory, backup)) => {
            if let Some(backup) = backup {
                log::warn!(
                    "Unreadable learned memory preserved at {}",
                    backup.display()
                );
                crate::notices::raise(
                    app,
                    crate::notices::Notice::new(
                        crate::notices::NoticeCode::LearningMemoryFailed,
                        crate::notices::NoticeSource::Learning,
                    )
                    .with_detail(backup.display().to_string()),
                );
            }
            memory
        }
        Err(detail) => {
            MEMORY_UNSAFE_TO_SAVE.store(true, Ordering::SeqCst);
            log::warn!("{detail}");
            crate::notices::raise(
                app,
                crate::notices::Notice::new(
                    crate::notices::NoticeCode::LearningMemoryFailed,
                    crate::notices::NoticeSource::Learning,
                )
                .with_detail(detail),
            );
            Memory::default()
        }
    }
}

/// The memory on disk couldn't be read at start, whether it was set aside
/// (`learned.bad-…`) or left untouched: what is shown is a stand-in.
pub(super) fn unreadable() -> bool {
    MEMORY_UNSAFE_TO_SAVE.load(Ordering::SeqCst) || MEMORY_SET_ASIDE.load(Ordering::SeqCst)
}

/// The memory file was unreadable and set aside at start.
static MEMORY_SET_ASIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A change the user asked for, kept only once saved: a refused write leaves
/// memory as it was, so the page shows what the dictations really use.
pub(super) fn change_saved<T>(
    m: &mut Memory,
    change: impl FnOnce(&mut Memory) -> T,
    save: impl FnOnce(&mut Memory) -> Result<(), String>,
) -> Result<T, String> {
    let before = m.clone();
    let out = change(m);
    if let Err(e) = save(m) {
        *m = before;
        return Err(e);
    }
    Ok(out)
}

/// "Forget all": the learned words go once saved, and only then are the
/// answers still coming outdated.
pub(super) fn forget_all(
    m: &mut Memory,
    save: impl FnOnce(&mut Memory) -> Result<(), String>,
) -> Result<(), String> {
    change_saved(m, clear_words, save)?;
    super::forget_epoch();
    Ok(())
}

/// The list's delete: the word goes once saved, and the answers still
/// coming about it (a correction toward it, asked before) are ignored.
pub(super) fn forget_one(
    m: &mut Memory,
    term: &str,
    now: i64,
    save: impl FnOnce(&mut Memory) -> Result<(), String>,
) -> Result<(), String> {
    change_saved(m, |m| super::words::forget_word(m, term), save)?;
    m.deleted.retain(|(_, at)| now - at < DELETED_FOR_S);
    m.deleted.push((term.to_lowercase(), now));
    Ok(())
}

pub(super) fn save(app: &AppHandle, m: &mut Memory) -> Result<(), String> {
    let result = if MEMORY_UNSAFE_TO_SAVE.load(Ordering::SeqCst) {
        Err("Learned memory could not be safely loaded".to_string())
    } else {
        memory_path(app)
            .ok_or_else(|| "Cannot locate learned memory".to_string())
            .and_then(|path| save_memory(&path, m))
    };
    if let Err(detail) = &result {
        log::warn!("Learning: {detail}");
        crate::notices::raise(
            app,
            crate::notices::Notice::new(
                crate::notices::NoticeCode::LearningSaveFailed,
                crate::notices::NoticeSource::Learning,
            )
            .with_detail(detail.clone()),
        );
    } else {
        crate::notices::clear_matching(
            app,
            crate::notices::NoticeSource::Learning,
            Some(crate::notices::NoticeCode::LearningSaveFailed),
        );
        // The Words page follows every change, announced or not.
        let _ = tauri::Emitter::emit(app, "learning-changed", ());
    }
    result
}

fn save_memory(path: &std::path::Path, m: &mut Memory) -> Result<(), String> {
    prune(m, chrono::Utc::now().timestamp());
    let json = serde_json::to_vec(&*m).map_err(|e| e.to_string())?;
    let bytes =
        dpapi::run(&json, true).ok_or_else(|| "Couldn't encrypt learned memory".to_string())?;
    // Written aside then renamed, so a crash never leaves half a file (NF-12).
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::test_support::word;
    use crate::learning::verdicts::{memory_guard, record_decision};
    use crate::learning::words::{drop_form, record_word, Candidate};

    #[test]
    fn save_memory_reports_write_failure() {
        let path =
            std::env::temp_dir().join(format!("handy-missing-{}/learned.bin", std::process::id()));
        let error = save_memory(&path, &mut Memory::default()).unwrap_err();
        assert!(error.contains(&path.to_string_lossy().to_string()));
    }

    #[test]
    fn unreadable_memory_is_preserved_before_saving() {
        let dir = std::env::temp_dir().join(format!("handy-memory-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("learned.bin");
        std::fs::write(&path, b"invalid memory").unwrap();
        let (mut memory, backup) = load_memory(&path).unwrap();
        assert!(backup.is_some());
        // The Words page says so, and the fresh memory can still be saved.
        assert!(unreadable());
        save_memory(&path, &mut memory).unwrap();
        assert!(std::fs::read_dir(&dir).unwrap().any(|entry| {
            let entry = entry.unwrap();
            entry.path() != path && std::fs::read(entry.path()).unwrap() == b"invalid memory"
        }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_change_that_cannot_be_saved_is_undone() {
        let mut m = Memory::default();
        m.words
            .push(word("Qwen", "Quen", 1, 0, WordKind::Term, true));
        let failed: Result<(), String> =
            change_saved(&mut m, |m| m.words.clear(), |_| Err("disk full".into()));
        assert_eq!(failed, Err("disk full".to_string()));
        assert_eq!(m.words.len(), 1);
        change_saved(&mut m, |m| m.words.clear(), |_| Ok(())).unwrap();
        assert!(m.words.is_empty());
    }

    #[test]
    fn a_late_answer_cannot_bring_back_a_deleted_word() {
        use crate::learning::verdicts::record_decision;
        use crate::learning::words::Candidate;
        use crate::validator::Decision;
        let cand = |heard: &str, term: &str| Candidate {
            heard: heard.into(),
            term: term.into(),
            kind: WordKind::Term,
        };
        let mut m = Memory::default();
        m.words
            .push(word("Qwen", "Quen", 1, 0, WordKind::Term, true));
        assert!(forget_one(&mut m, "Qwen", 100, |_| Err("disk full".into())).is_err());
        assert_eq!(m.words.len(), 1);
        forget_one(&mut m, "Qwen", 100, |_| Ok(())).unwrap();
        // "Coen → Qwen", asked before the delete, can't bring it back…
        assert!(record_decision(&mut m, cand("Coen", "Qwen"), &Decision::Active, 110).is_none());
        assert!(m.words.is_empty());
        // …while an answer about another word still counts.
        assert!(record_decision(
            &mut m,
            cand("charge bee", "ChargeBee"),
            &Decision::Active,
            110
        )
        .is_some());
        // Later, a new correction teaches it again.
        let later = 100 + DELETED_FOR_S + 1;
        assert!(record_decision(&mut m, cand("Coen", "Qwen"), &Decision::Active, later).is_some());
    }

    #[test]
    fn a_forget_all_that_cannot_be_saved_keeps_answers_coming() {
        let mut m = Memory::default();
        m.words
            .push(word("Qwen", "Quen", 1, 0, WordKind::Term, true));
        let before = crate::learning::epoch();
        assert!(forget_all(&mut m, |_| Err("disk full".into())).is_err());
        assert_eq!(crate::learning::epoch(), before);
        assert_eq!(m.words.len(), 1);
        forget_all(&mut m, |_| Ok(())).unwrap();
        assert_ne!(crate::learning::epoch(), before);
        assert!(m.words.is_empty());
    }

    #[test]
    fn learning_stats_count_the_last_30_days() {
        let day = 86_400;
        let mut m = Memory::default();
        note(&mut m, Outcome::Observed, 0);
        note(&mut m, Outcome::Observed, 40 * day);
        note(&mut m, Outcome::Learned, 40 * day);
        note(&mut m, Outcome::Pending, 41 * day);
        note(&mut m, Outcome::Rejected("grammar"), 41 * day);
        note(&mut m, Outcome::Rejected("refused"), 42 * day);
        note(&mut m, Outcome::Rejected("grammar"), 42 * day);
        let s = stats(&m, 45 * day);
        assert_eq!((s.observed, s.learned, s.pending, s.rejected), (1, 1, 1, 3));
        assert_eq!(
            s.rejected_by,
            vec![("grammar".to_string(), 2), ("refused".to_string(), 1)]
        );
        // Older than 30 days: dropped from storage too.
        assert_eq!(m.events.len(), 6);
    }

    #[test]
    fn an_undone_pair_is_never_learned_again() {
        let mut m = Memory::default();
        let c = crate::learning::candidates("Merci Jeff, à demain.", "Merci Jev, à demain.");
        assert_eq!(memory_guard(&m, &c[0]), None);
        record_word(&mut m, &c[0], 0);
        // Known and active with this form: nothing to ask.
        assert_eq!(memory_guard(&m, &c[0]), Some("known"));
        // The notification's Undo: gone, and refused from now on.
        drop_form(&mut m, "Jev", "Jeff", true);
        assert!(m.words.is_empty());
        assert_eq!(memory_guard(&m, &c[0]), Some("undone"));
        // Another form of the same word is still welcome.
        let other = Candidate {
            term: "Jev".into(),
            heard: "Chef".into(),
            kind: WordKind::Term,
        };
        assert_eq!(memory_guard(&m, &other), None);
        // Survives a save.
        let back = parse_memory(&serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!(memory_guard(&back, &c[0]), Some("undone"));
        // An answer still in flight can't bring it back.
        let d = crate::validator::Decision::Active;
        assert!(record_decision(&mut m, c[0].clone(), &d, 2).is_none());
        assert!(m.words.is_empty());
    }

    #[test]
    fn one_learned_word_keeps_every_form_heard() {
        // Memory saved with a single heard form still loads.
        let mut l: Learned =
            serde_json::from_str(r#"{"term":"Qwen","heard":"Quen","count":1,"last_seen":0}"#)
                .unwrap();
        assert_eq!(l.heard, vec!["Quen"]);
        assert!(add_heard(&mut l, "Quinn".into()));
        assert!(!add_heard(&mut l, "quen".into()));
        assert_eq!(l.heard, vec!["Quen", "Quinn"]);
        for i in 0..20 {
            add_heard(&mut l, format!("forme{i}"));
        }
        assert_eq!(l.heard.len(), HEARD_MAX);
    }

    fn lesson(at: i64, n: usize) -> Lesson {
        Lesson {
            inserted: format!("Salut Jev {n}"),
            kept: format!("Salut Jeff {n}"),
            app: "code".into(),
            at,
            tries: 0,
            history_id: None,
        }
    }

    #[test]
    fn an_old_memory_loads_without_lessons() {
        let m = parse_memory(br#"{"words":[],"rules":[]}"#).unwrap();
        assert!(m.lessons.is_empty());
    }

    #[test]
    fn lessons_expire_after_7_days_and_cap_at_50() {
        let mut m = Memory::default();
        for n in 0..60 {
            keep_lesson(&mut m, lesson(n as i64, n), n as i64);
        }
        assert_eq!(m.lessons.len(), 50);
        assert_eq!(m.lessons[0].kept, "Salut Jeff 10", "the oldest leave");
        prune(&mut m, 8 * 86_400);
        assert!(m.lessons.is_empty());
        // Too long to send to the judge: never kept.
        let mut long = lesson(0, 0);
        long.kept = "x".repeat(4_001);
        keep_lesson(&mut m, long, 0);
        assert!(m.lessons.is_empty());
    }

    #[test]
    fn a_lesson_leaves_once_answered() {
        let mut m = Memory::default();
        keep_lesson(&mut m, lesson(0, 1), 0);
        // The same lesson tried again after a restart.
        keep_lesson(&mut m, lesson(5, 1), 5);
        assert_eq!((m.lessons.len(), m.lessons[0].tries), (1, 1));
        keep_lesson(&mut m, lesson(0, 2), 0);
        assert!(answered(&mut m, &lesson(9, 1)));
        assert!(!answered(&mut m, &lesson(9, 1)), "already gone");
        assert_eq!(m.lessons.len(), 1);
        assert_eq!(m.lessons[0].kept, "Salut Jeff 2");
    }

    /// Codex review of task 4: the same words dictated twice are two lessons,
    /// each closing its own history entry.
    #[test]
    fn two_same_dictations_keep_a_lesson_each() {
        let mut m = Memory::default();
        let (mut a, mut b) = (lesson(0, 1), lesson(0, 1));
        a.history_id = Some(1);
        b.history_id = Some(2);
        keep_lesson(&mut m, a.clone(), 0);
        keep_lesson(&mut m, b.clone(), 0);
        assert_eq!(m.lessons.len(), 2);
        assert!(answered(&mut m, &a));
        assert_eq!(m.lessons, vec![b]);
    }

    /// Final review: a deleted dictation is never sent again.
    #[test]
    fn deleting_a_dictation_drops_its_lessons() {
        let mut m = Memory::default();
        let (mut a, mut b) = (lesson(0, 1), lesson(0, 2));
        a.history_id = Some(1);
        b.history_id = Some(2);
        keep_lesson(&mut m, a, 0);
        keep_lesson(&mut m, b.clone(), 0);
        drop_lessons_of(&mut m, 1);
        assert_eq!(m.lessons, vec![b]);
    }

    #[test]
    fn clearing_rules_clears_lessons() {
        let mut m = Memory::default();
        keep_lesson(&mut m, lesson(0, 1), 0);
        clear_rules(&mut m);
        assert!(m.lessons.is_empty() && m.rules.is_empty());
    }

    /// Plan 3 (J C8): a burst of lessons at start would hit Groq's quota.
    #[test]
    fn lessons_resume_one_at_a_time() {
        assert_eq!(lesson_delay(0), Duration::from_secs(10));
        assert_eq!(lesson_delay(3), Duration::from_secs(40));
    }

    #[test]
    fn purge_drops_grammar_pairs_already_learned() {
        let now = 1_000_000;
        let word = |term: &str, heard: &str, kind| Learned {
            term: term.into(),
            heard: vec![heard.into()],
            count: 2,
            last_seen: now,
            kind,
            active: true,
            used: 0,
            source: Default::default(),
            apps: Vec::new(),
            trial: false,
            kept_count: 0,
        };
        let mut m = Memory::default();
        m.words.push(word("est", "et", WordKind::Misheard));
        m.words.push(word("Qwen", "Quen", WordKind::Term));
        prune(&mut m, now);
        let terms: Vec<&str> = m.words.iter().map(|w| w.term.as_str()).collect();
        assert_eq!(terms, ["Qwen"]);
    }

    #[test]
    fn old_memory_array_still_loads() {
        let m = parse_memory(br#"[{"term":"Claude","heard":["Cloud"],"count":2,"last_seen":0}]"#)
            .unwrap();
        assert_eq!(m.words.len(), 1);
        assert_eq!(m.words[0].kind, WordKind::Term);
        assert!(m.words[0].active);
        assert!(m.rules.is_empty());
        // The new format round-trips.
        let json = serde_json::to_vec(&m).unwrap();
        assert_eq!(parse_memory(&json).unwrap().words, m.words);
    }

    #[test]
    fn prune_expires_pending_and_caps() {
        let day = 86_400;
        let mut m = Memory::default();
        m.words
            .push(word("config", "conflig", 1, 0, WordKind::Misheard, false));
        m.words
            .push(word("Qwen", "Quen", 1, 0, WordKind::Term, true));
        m.words.push(word(
            "Kubernetes",
            "cubernetis",
            1,
            2 * day,
            WordKind::Term,
            true,
        ));
        prune(&mut m, 31 * day);
        // A pending word unused for 30 days goes; an active one stays (Wispr).
        assert_eq!(
            m.words.iter().map(|w| w.term.as_str()).collect::<Vec<_>>(),
            vec!["Qwen", "Kubernetes"]
        );
        m.words = (0..WORDS_MAX + 5)
            .map(|i| word(&format!("w{i}"), "", 1, i as i64, WordKind::Term, true))
            .collect();
        prune(&mut m, 0);
        assert_eq!(m.words.len(), WORDS_MAX);
        // The least used and oldest goes first.
        assert!(!m.words.iter().any(|w| w.term == "w0"));
    }

    #[test]
    fn forget_all_keeps_manual_words() {
        let mut m = Memory::default();
        m.words
            .push(word("Codex", "Conex", 1, 0, WordKind::Term, true));
        let mut manual = word("Gavriel", "Gabriel", 1, 0, WordKind::Term, true);
        manual.source = Source::Manual;
        m.words.push(manual);
        clear_words(&mut m);
        assert_eq!(m.words.len(), 1);
        assert_eq!(m.words[0].term, "Gavriel");
    }

    #[test]
    fn the_cap_only_counts_learned_words() {
        let mut m = Memory::default();
        m.words = (0..WORDS_MAX)
            .map(|i| word(&format!("w{i}"), "x", 1, i as i64, WordKind::Term, true))
            .collect();
        let mut mine = word("Gavriel", "", 1, 0, WordKind::Term, true);
        mine.source = Source::Manual;
        m.words.extend((0..3).map(|i| Learned {
            term: format!("mine{i}"),
            ..mine.clone()
        }));
        prune(&mut m, 0);
        assert_eq!(m.words.len(), WORDS_MAX + 3);
    }

    #[test]
    fn an_older_memory_still_loads() {
        // learned.bin as written up to 0.3.3, before the user's own words.
        let json = br#"{"words":[{"term":"Qwen","heard":["Quen"],"count":2,"last_seen":5,
            "kind":"term","active":true,"used":1,"source":"user_edits"}],
            "rules":[],"revalidated_at":3,"refused":[],"events":[],"lessons":[]}"#;
        let m = parse_memory(json).unwrap();
        assert_eq!(m.words[0].heard, vec!["Quen".to_string()]);
        assert_eq!(m.revalidated_at, 3);
    }

    #[test]
    fn an_active_word_survives_a_year_without_use() {
        let mut m = Memory::default();
        m.words
            .push(word("Jev", "Jeff", 5, 0, WordKind::Term, true));
        prune(&mut m, 365 * 86_400);
        assert!(m.words.iter().any(|w| w.term == "Jev"));
    }

    #[test]
    fn a_pending_word_still_expires_after_30_days() {
        let mut m = Memory::default();
        m.words
            .push(word("slop", "slope", 1, 0, WordKind::Misheard, false));
        prune(&mut m, 31 * 86_400);
        assert!(m.words.is_empty());
    }
}
