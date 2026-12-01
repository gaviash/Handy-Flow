//! What the validator and the style judge decide about a correction, applied
//! to the memory: new words, style rules, and pending words checked again.

use std::time::Duration;
use tauri::{AppHandle, Emitter};

use super::store::{
    answered, note, save, with_memory, Lesson, Memory, Outcome, StyleRule, WordKind,
};
use super::words::{
    both_common, is_grammar_change, needs_validator, record_word, record_word_as, same_term,
    Candidate, LearnedNews,
};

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
    // Deleted from the list while the validator was answering: stays deleted.
    let term = c.term.to_lowercase();
    if m.deleted
        .iter()
        .any(|(t, at)| *t == term && now - at < super::store::DELETED_FOR_S)
    {
        return None;
    }
    // A grammar fix never becomes a word, whatever the validator says; small
    // words merged into one (N8) only on its explicit acceptance.
    if c.kind == WordKind::Misheard && is_grammar_change(&c.heard, &c.term) {
        return None;
    }
    if needs_validator(&c) && *d != Decision::Active {
        return None;
    }
    if let Decision::Rejected(_) = d {
        // A refused form never joins a word already in use.
        if m.words
            .iter()
            .any(|w| w.active && same_term(&w.term, &c.term))
        {
            return None;
        }
        // M2: the refused word waits for the user's second correction, never
        // for the startup re-validation (EX-5) to ask the validator again.
        if m.revalidated_at == 0 {
            m.revalidated_at = now;
        }
    }
    // The verdict decides whether the word is usable; its kind comes from
    // the candidate, and two common words stay a hint (rule 3).
    let usable = *d == Decision::Active;
    if both_common(&c) {
        c.kind = WordKind::Misheard;
    } else if usable && c.kind != WordKind::Spoken {
        c.kind = WordKind::Term;
    }
    log::info!(
        "Learned a spelling ({} chars, {:?})",
        c.term.chars().count(),
        d
    );
    record_word_as(m, &c, usable, now)
}

/// EX-5: pending words sent once to the validator, one candidate per word
/// (its latest heard form). Empty once done.
pub(crate) fn pending_candidates(m: &Memory) -> Vec<Candidate> {
    if m.revalidated_at != 0 {
        return Vec::new();
    }
    // The user's corrections only: a context word waits for its own validation.
    m.words
        .iter()
        .filter(|w| !w.active && w.source == super::store::Source::UserEdits)
        .filter_map(|w| {
            Some(Candidate {
                term: w.term.clone(),
                heard: w.heard.last()?.clone(),
                kind: w.kind,
            })
        })
        .collect()
}

/// The validator's verdicts on pending words: active → usable, otherwise
/// it waits for a second correction; no answer changes nothing (asked
/// again at the next start).
pub(crate) fn apply_revalidation(
    m: &mut Memory,
    sent: &[Candidate],
    decided: Option<&[(Candidate, crate::validator::Decision)]>,
    now: i64,
) -> Vec<LearnedNews> {
    let Some(decided) = decided else {
        return Vec::new();
    };
    use crate::validator::Decision;
    let mut news = Vec::new();
    let mut note_later = Vec::new();
    for (c, d) in decided.iter().filter(|(c, _)| sent.contains(c)) {
        let ok = *d == Decision::Active;
        if let Some(w) = m
            .words
            .iter_mut()
            .find(|w| !w.active && same_term(&w.term, &c.term))
        {
            if ok {
                w.active = true;
                if !both_common(c) && w.kind != WordKind::Spoken {
                    w.kind = WordKind::Term;
                }
                note_later.push(Outcome::Learned);
                news.push(LearnedNews::Word {
                    term: w.term.clone(),
                    heard: c.heard.clone(),
                });
            } else if w.heard.last() == Some(&c.heard) && *d != Decision::Pending {
                // M2: refused, it waits for a second correction (30 days).
                note_later.push(Outcome::Rejected("refused"));
            }
        }
    }
    for o in note_later {
        note(m, o, now);
    }
    m.revalidated_at = now;
    news
}

/// EX-5: once after startup, the words still pending go to the validator.
pub async fn revalidate_pending(app: AppHandle) {
    let now = chrono::Utc::now().timestamp();
    let epoch = super::epoch();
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
    let correction = crate::clef::Ask::Correction;
    let decided = crate::validator::verdicts(&app, correction, "", "", &sent, &|| true).await;
    let news = with_memory(&app, |m| {
        if epoch != super::epoch() {
            return Vec::new();
        }
        let news = apply_revalidation(m, &sent, decided.as_deref(), now);
        if decided.is_some() {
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
/// One dictation's verdicts. A word not accepted counts once per dictation:
/// the same correction made twice in one text is not two corrections.
pub(crate) fn record_batch(
    m: &mut Memory,
    decided: Vec<(Candidate, crate::validator::Decision)>,
    app: &str,
    counted: &[String],
    now: i64,
) -> Vec<LearnedNews> {
    use crate::validator::Decision;
    let mut decided = decided;
    // Accepted forms first, so an order never lets a refused form ride along.
    decided.sort_by_key(|(_, d)| *d != Decision::Active);
    // Terms memory already counted for this dictation ("known" forms).
    let mut seen: Vec<String> = counted.to_vec();
    decided
        .into_iter()
        .filter_map(|(c, d)| {
            let again = seen.iter().any(|t| same_term(t, &c.term));
            seen.push(c.term.clone());
            if again && d != Decision::Active {
                return None;
            }
            let o = match &d {
                Decision::Active => Outcome::Learned,
                Decision::Pending => Outcome::Pending,
                Decision::Rejected(r) => Outcome::Rejected(r),
            };
            note(m, o, now);
            let count = |m: &Memory| {
                m.words
                    .iter()
                    .find(|w| same_term(&w.term, &c.term))
                    .map(|w| w.count)
            };
            let before = count(m);
            let news = record_decision(m, c.clone(), &d, now);
            let recorded = count(m) != before;
            if let Some(w) = m.words.iter_mut().find(|w| same_term(&w.term, &c.term)) {
                // Another form in the same text is not another correction.
                if let (true, Some(n)) = (again, before) {
                    w.count = n;
                }
                if recorded {
                    note_app(w, app, before.is_none());
                }
            }
            news
        })
        .collect()
}

/// Rule 3: where a word was corrected. A word from before the rule (no app)
/// stays everywhere.
fn note_app(w: &mut super::store::Learned, app: &str, new_word: bool) {
    let listed = w.apps.iter().any(|a| a == app);
    if !app.is_empty() && !listed && (new_word || !w.apps.is_empty()) {
        w.apps.push(app.to_string());
    }
}

pub(super) fn record_decisions(
    app: &AppHandle,
    decided: Vec<(Candidate, crate::validator::Decision)>,
    app_name: &str,
    counted: &[String],
    epoch: u64,
    allowed: &dyn Fn() -> bool,
) -> Vec<LearnedNews> {
    let now = chrono::Utc::now().timestamp();
    let news: Vec<LearnedNews> = with_memory(app, |m| {
        // Asked before "Forget all", or no longer allowed (checked under the
        // lock, so nothing changes between the check and the write).
        if epoch != super::epoch() || !allowed() {
            return Vec::new();
        }
        let news = record_batch(m, decided, app_name, counted, now);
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
    app: &str,
    now: i64,
) -> Result<Candidate, &'static str> {
    match memory_guard(m, &c) {
        Some("known") => {
            record_word(m, &c, now);
            if let Some(w) = m.words.iter_mut().find(|w| same_term(&w.term, &c.term)) {
                note_app(w, app, false);
            }
            Err("known")
        }
        Some(reason) => Err(reason),
        None => Ok(c),
    }
}

/// One dictation's local candidates through memory's guards: what goes to
/// the validator, and the words memory counted on its own ("known" forms).
/// One dictation is one correction of a word, all its forms included.
pub(crate) fn screen_all(
    m: &mut Memory,
    locals: Vec<super::words::Local>,
    history_id: Option<i64>,
    app: &str,
    now: i64,
) -> (Vec<Candidate>, Vec<String>) {
    use super::words::Local;
    let (mut found, mut admitted, mut counted) = (Vec::new(), Vec::new(), Vec::<String>::new());
    for (n, l) in locals.into_iter().enumerate() {
        let reason = match l {
            Local::Guarded(reason) => Err(reason),
            Local::Candidate(c) if !super::admit(history_id, &c.term, &mut admitted) => {
                Err("counted")
            }
            // Another known form of a word this dictation already counted.
            Local::Candidate(c)
                if memory_guard(m, &c) == Some("known")
                    && counted.iter().any(|t| same_term(t, &c.term)) =>
            {
                Err("known")
            }
            Local::Candidate(c) => {
                let term = c.term.clone();
                let r = screen_candidate(m, c, app, now);
                if r == Err("known") {
                    counted.push(term);
                }
                r
            }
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
    (found, counted)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::store::Learned;

    fn cand(heard: &str, term: &str, kind: WordKind) -> Candidate {
        Candidate {
            term: term.into(),
            heard: heard.into(),
            kind,
        }
    }

    #[test]
    fn a_refused_word_waits_and_a_second_fix_activates_it() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = cand("polisses", "polish", WordKind::Misheard);
        assert_eq!(
            record_decision(&mut m, c.clone(), &Decision::Rejected("refused"), 0),
            None
        );
        assert_eq!(m.words.len(), 1);
        assert!(!m.words[0].active);
        let news = record_decision(&mut m, c, &Decision::Rejected("refused"), 1);
        assert!(matches!(news, Some(LearnedNews::Word { .. })));
        assert!(m.words[0].active);
    }

    #[test]
    fn a_refused_form_of_a_known_word_changes_nothing() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        record_decision(
            &mut m,
            cand("Quen", "Qwen", WordKind::Term),
            &Decision::Active,
            0,
        );
        let before = m.words.clone();
        let refused = cand("Zorblax", "Qwen", WordKind::Term);
        assert_eq!(
            record_decision(&mut m, refused, &Decision::Rejected("refused"), 1),
            None
        );
        assert_eq!(m.words, before);
        assert_eq!(
            crate::learning::replace_heard("Teste Zorblax", &m.words),
            "Teste Zorblax"
        );
    }

    #[test]
    fn one_dictation_counts_once_per_word() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let refused = |heard| {
            (
                cand(heard, "specs", WordKind::Misheard),
                Decision::Rejected("refused"),
            )
        };
        assert!(record_batch(
            &mut m,
            vec![refused("spikes"), refused("spics")],
            "",
            &[],
            0
        )
        .is_empty());
        assert_eq!((m.words[0].count, m.words[0].active), (1, false));
    }

    #[test]
    fn a_mixed_verdict_does_not_depend_on_order() {
        use crate::validator::Decision;
        let refused = (
            cand("spikes", "specs", WordKind::Misheard),
            Decision::Rejected("refused"),
        );
        let accepted = (cand("spics", "specs", WordKind::Misheard), Decision::Active);
        for batch in [
            vec![refused.clone(), accepted.clone()],
            vec![accepted, refused],
        ] {
            let mut m = Memory::default();
            record_batch(&mut m, batch, "", &[], 0);
            assert_eq!(m.words[0].heard, vec!["spics".to_string()]);
            assert_eq!((m.words[0].count, m.words[0].active), (1, true));
        }
    }

    #[test]
    fn a_skipped_repeat_never_lowers_the_count() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        // A pair the user undid is not recorded again, and the count stays.
        m.refused.push(("spikes".into(), "specs".into()));
        let first = (cand("spics", "specs", WordKind::Misheard), Decision::Active);
        let undone = (
            cand("spikes", "specs", WordKind::Misheard),
            Decision::Active,
        );
        record_batch(&mut m, vec![first, undone], "", &[], 0);
        assert_eq!(m.words[0].count, 1);
    }

    #[test]
    fn a_hint_remembers_where_it_was_corrected() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let mods = |heard| (cand(heard, "mods", WordKind::Misheard), Decision::Active);
        record_batch(&mut m, vec![mods("modes")], "Code.exe", &[], 0);
        assert_eq!(m.words[0].apps, vec!["Code.exe".to_string()]);
        record_batch(&mut m, vec![mods("mode")], "chrome.exe", &[], 1);
        assert_eq!(
            m.words[0].apps,
            vec!["Code.exe".to_string(), "chrome.exe".into()]
        );
        // Learned before the rule (no app): stays everywhere.
        m.words[0].apps.clear();
        record_batch(&mut m, vec![mods("modds")], "Code.exe", &[], 2);
        assert!(m.words[0].apps.is_empty());
    }

    #[test]
    fn a_refused_form_adds_no_app() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let mods = |heard, d| (cand(heard, "mods", WordKind::Misheard), d);
        record_batch(
            &mut m,
            vec![mods("modes", Decision::Active)],
            "Code.exe",
            &[],
            0,
        );
        let refused = mods("mode", Decision::Rejected("refused"));
        record_batch(&mut m, vec![refused], "chrome.exe", &[], 1);
        assert_eq!(m.words[0].apps, vec!["Code.exe".to_string()]);
    }

    #[test]
    fn a_known_correction_in_a_new_app_extends_its_hint() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let modes = cand("modes", "mods", WordKind::Misheard);
        record_batch(
            &mut m,
            vec![(modes.clone(), Decision::Active)],
            "Code.exe",
            &[],
            0,
        );
        assert_eq!(
            screen_candidate(&mut m, modes, "chrome.exe", 1),
            Err("known")
        );
        assert_eq!(
            m.words[0].apps,
            vec!["Code.exe".to_string(), "chrome.exe".into()]
        );
    }

    #[test]
    fn undoing_a_dictation_takes_one_correction_off() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let qwen = |heard| (cand(heard, "Qwen", WordKind::Term), Decision::Active);
        record_batch(&mut m, vec![qwen("Quen")], "", &[], 0);
        let news = record_batch(&mut m, vec![qwen("Coen"), qwen("Kwen")], "", &[], 1);
        assert_eq!((m.words[0].count, news.len()), (2, 2));
        crate::learning::words::drop_forms(&mut m, &news);
        assert_eq!(m.words[0].heard, vec!["Quen".to_string()]);
        assert_eq!((m.words[0].count, m.words[0].active), (1, true));
    }

    #[test]
    fn an_emptied_field_confirms_no_trial_word() {
        use crate::learning::watch::End;
        assert!(!crate::learning::confirms_trial(End::Emptied, true));
        assert!(!crate::learning::confirms_trial(End::Window, false));
        assert!(crate::learning::confirms_trial(End::Sent, true));
        assert!(crate::learning::confirms_trial(End::NextDictation, true));
    }

    #[test]
    fn context_words_are_not_revalidated_at_startup() {
        let mut m = Memory::default();
        let a = cand("clause", "Claude", WordKind::Term);
        crate::learning::words::note_context(&mut m, &[a], 0);
        assert!(pending_candidates(&m).is_empty());
    }

    #[test]
    fn learning_from_the_screen_needs_all_three_switches() {
        let mut s = crate::settings::AppSettings::default();
        s.learning_enabled = true;
        s.context_send_enabled = true;
        s.rewrite_context.screen = true;
        s.context_enabled = true;
        assert!(crate::learning::context_allowed(&s));
        for off in 0..4 {
            let mut t = s.clone();
            match off {
                0 => t.learning_enabled = false,
                1 => t.context_send_enabled = false,
                2 => t.context_enabled = false,
                _ => t.rewrite_context.screen = false,
            }
            assert!(!crate::learning::context_allowed(&t));
        }
    }

    #[test]
    fn an_excluded_destination_is_known_by_its_label() {
        let mut s = crate::settings::AppSettings::default();
        s.context_excluded_apps = vec!["keepass.exe".into()];
        s.context_excluded_domains = vec!["bank.com".into()];
        let excluded = |label| crate::learning::destination_excluded(label, &s);
        assert!(excluded("chrome.exe · bank.com"));
        assert!(excluded("KeePass.exe"));
        assert!(!excluded("chrome.exe · claude.ai"));
        assert!(!excluded(""));
    }

    #[test]
    fn a_past_dictation_of_an_app_excluded_since_is_never_an_example() {
        use crate::managers::history::PastDictation;
        let mut s = crate::settings::AppSettings::default();
        s.context_excluded_apps = vec!["slack.exe".into()];
        let past = |app: &str| PastDictation {
            text: "on se voit demain".into(),
            app: Some(app.into()),
            timestamp: 1,
        };
        let kept = crate::learning::allowed_past(vec![past("Slack.exe"), past("Code.exe")], &s);
        assert_eq!(kept, vec![past("Code.exe")]);
    }

    #[test]
    fn a_lesson_stops_when_one_of_its_examples_is_excluded_meanwhile() {
        use crate::managers::history::PastDictation;
        let mut s = crate::settings::AppSettings::default();
        let p = |text: &str, app: &str| PastDictation {
            text: text.into(),
            app: Some(app.into()),
            timestamp: 1,
        };
        // An example as sent may be masked or cut: every app it could come
        // from is checked, never a text match.
        let past = vec![p("salut  à toi", "Slack.exe"), p("cargo test", "Code.exe")];
        let apps = crate::learning::example_apps(&past);
        assert!(crate::learning::examples_allowed(&apps, &s));
        s.context_excluded_apps = vec!["slack.exe".into()];
        assert!(!crate::learning::examples_allowed(&apps, &s));
    }

    #[test]
    fn a_dictation_counts_once_across_field_and_history() {
        assert!(crate::learning::first_correction(9_001, "Mods"));
        assert!(!crate::learning::first_correction(9_001, "mods"));
        assert!(crate::learning::first_correction(9_002, "mods"));
    }

    #[test]
    fn a_known_form_and_a_new_one_are_one_correction() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let qwen = |heard| cand(heard, "Qwen", WordKind::Term);
        record_batch(&mut m, vec![(qwen("Quen"), Decision::Active)], "", &[], 0);
        // "Quen" again (counted by memory alone), "Coen" through the validator.
        assert_eq!(screen_candidate(&mut m, qwen("Quen"), "", 1), Err("known"));
        record_batch(
            &mut m,
            vec![(qwen("Coen"), Decision::Active)],
            "",
            &["Qwen".into()],
            1,
        );
        assert_eq!(m.words[0].count, 2);
        assert_eq!(m.words[0].heard, vec!["Quen".to_string(), "Coen".into()]);
    }

    #[tokio::test]
    async fn a_revoked_ask_stops_mid_flight() {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let f = flag.clone();
        let still = move || f.load(std::sync::atomic::Ordering::SeqCst);
        let slow = async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            "sent again"
        };
        let flip = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            flag.store(false, std::sync::atomic::Ordering::SeqCst);
        };
        let (out, ()) = tokio::join!(crate::judge::unless_revoked(slow, &still), flip);
        assert_eq!(out, None);
        assert_eq!(
            crate::judge::unless_revoked(async { 1 }, &|| true).await,
            Some(1)
        );
    }

    #[test]
    fn two_known_forms_in_one_dictation_are_one_correction() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let qwen = |heard| cand(heard, "Qwen", WordKind::Term);
        record_batch(&mut m, vec![(qwen("Quen"), Decision::Active)], "", &[], 0);
        record_batch(&mut m, vec![(qwen("Coen"), Decision::Active)], "", &[], 1);
        let before = m.words[0].count;
        let locals = vec![
            super::super::words::Local::Candidate(qwen("Quen")),
            super::super::words::Local::Candidate(qwen("Coen")),
        ];
        let (found, counted) = screen_all(&mut m, locals, None, "", 2);
        assert!(found.is_empty());
        assert_eq!(counted, vec!["Qwen".to_string()]);
        assert_eq!(m.words[0].count, before + 1);
    }

    #[test]
    fn a_refused_name_survives_pruning() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = cand("vu", "Vue", WordKind::Term);
        record_decision(&mut m, c.clone(), &Decision::Rejected("refused"), 0);
        crate::learning::prune(&mut m, 0);
        assert_eq!(m.words.len(), 1);
        assert!(!m.words[0].active);
        assert!(record_decision(&mut m, c, &Decision::Rejected("refused"), 1).is_some());
        assert_eq!((m.words[0].active, m.words[0].kind), (true, WordKind::Term));
    }

    #[test]
    fn a_refused_word_is_never_asked_again_at_startup() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = cand("polisses", "polish", WordKind::Misheard);
        record_decision(&mut m, c, &Decision::Rejected("refused"), 7);
        assert!(pending_candidates(&m).is_empty());
    }

    #[test]
    fn a_grammar_pair_never_activates() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = cand("et", "est", WordKind::Misheard);
        for d in [
            Decision::Rejected("refused"),
            Decision::Rejected("refused"),
            Decision::Active,
        ] {
            assert_eq!(record_decision(&mut m, c.clone(), &d, 0), None);
        }
        assert!(m.words.is_empty());
    }

    #[test]
    fn an_accepted_common_pair_stays_misheard() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = super::super::words::candidates(
            "Les modes du jeu marchent.",
            "Les mods du jeu marchent.",
        );
        assert_eq!(c.len(), 1);
        assert!(record_decision(&mut m, c[0].clone(), &Decision::Active, 0).is_some());
        assert_eq!(
            (m.words[0].active, m.words[0].kind),
            (true, WordKind::Misheard)
        );
        assert_eq!(
            crate::learning::replace_heard("Les modes du jeu.", &m.words),
            "Les modes du jeu."
        );
    }

    #[test]
    fn a_capitalised_name_is_not_common() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = super::super::words::candidates(
            "J'ai parlé à Stéphane hier.",
            "J'ai parlé à Stefan hier.",
        );
        assert_eq!(c.len(), 1);
        record_decision(&mut m, c[0].clone(), &Decision::Active, 0);
        assert_eq!((m.words[0].active, m.words[0].kind), (true, WordKind::Term));
    }

    #[test]
    fn a_sentence_start_capital_is_still_common() {
        use crate::validator::Decision;
        let mut m = Memory::default();
        let c = super::super::words::candidates(
            "Modes installés, le jeu démarre.",
            "Mods installés, le jeu démarre.",
        );
        assert_eq!(c.len(), 1);
        record_decision(&mut m, c[0].clone(), &Decision::Active, 0);
        assert_eq!(
            (m.words[0].active, m.words[0].kind),
            (true, WordKind::Misheard)
        );
    }

    #[test]
    fn vu_to_vue_is_still_learned() {
        let c = super::super::words::candidates(
            "J'utilise vu pour le front.",
            "J'utilise Vue pour le front.",
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, WordKind::Term);
    }

    #[test]
    fn a_corrected_name_is_active_at_once() {
        let mut m = Memory::default();
        let c = Candidate {
            term: "Stefan".into(),
            heard: "Stéphane".into(),
            kind: WordKind::Term,
        };
        let news = record_decision(&mut m, c, &crate::validator::Decision::Active, 0);
        assert!(matches!(news, Some(LearnedNews::Word { .. })));
        let w = &m.words[0];
        assert!(w.active);
        assert_eq!(w.heard, vec!["Stéphane".to_string()]);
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
            apps: Vec::new(),
            trial: false,
            kept_count: 0,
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
        let void = crate::validator::chat_decisions(&sent, "nope");
        assert!(apply_revalidation(&mut m, &sent, void.as_deref(), 5).is_empty());
        assert_eq!((m.words.len(), m.revalidated_at), (3, 0));
        let reply = r#"{"accepted":[{"heard":"spikes","term":"specs","kind":"technical"},
            {"heard":"slope","term":"slop","kind":"technical"}]}"#;
        let decided = crate::validator::chat_decisions(&sent, reply);
        let news = apply_revalidation(&mut m, &sent, decided.as_deref(), 5);
        assert_eq!(news.len(), 2);
        let terms: Vec<(&str, bool, WordKind)> = m
            .words
            .iter()
            .map(|w| (w.term.as_str(), w.active, w.kind))
            .collect();
        // Two common words stay a hint (rule 3); a refusal waits, never deletes.
        assert_eq!(
            terms,
            vec![
                ("specs", true, WordKind::Misheard),
                ("slop", true, WordKind::Misheard),
                ("devra correspondre", false, WordKind::Misheard)
            ]
        );
        assert_eq!(m.words[2].heard, vec!["devrait correspondre".to_string()]);
        assert_eq!(m.revalidated_at, 5);
        // Done once: nothing is sent again.
        assert!(pending_candidates(&m).is_empty());
        // A decision model's "wait" is not a refusal in the stats.
        let mut m = Memory {
            words: vec![pending("Qwen", "Quen")],
            ..Default::default()
        };
        let sent = pending_candidates(&m);
        let decided = vec![(sent[0].clone(), crate::validator::Decision::Pending)];
        assert!(apply_revalidation(&mut m, &sent, Some(&decided), 5).is_empty());
        assert!(m.events.iter().all(|e| !e.what.starts_with("rejected")));
        assert_eq!(m.revalidated_at, 5);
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

    #[test]
    fn learned_news_never_takes_the_pill_from_a_dictation() {
        let none = Duration::ZERO;
        assert!(pill_free(|| false, 3, none));
        // A dictation still on the pill after the wait: the pill is left alone.
        assert!(!pill_free(|| true, 3, none));
    }
}
