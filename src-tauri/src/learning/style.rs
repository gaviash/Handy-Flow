//! Plan 5: general style rules, one category of apps each, learned from the
//! user's corrections only (the judge, `judge.rs`). Pure functions on
//! `&mut Memory`; `learning.rs` and `verdicts.rs` do the I/O.

use super::store::{Lesson, Memory, StyleRule, Support};
use super::words::LearnedNews;
use crate::context::Content;
use crate::settings::StylePreference;

/// Distinct dictations, over at least two days, that make a rule active.
pub(crate) const ACTIVE_AT: usize = 3;
pub(crate) const RULE_CHARS: usize = 160;
pub(crate) const RULES_PER_CATEGORY: usize = 12;
pub(crate) const SUPPORTS_KEPT: usize = 10;
/// Rules one reply may create, and rules it may retire: a runaway reply
/// can't empty a category.
pub(crate) const MAX_PER_REPLY: usize = 3;
/// What the rewrite gets of a category's rules, at most.
pub(crate) const SENT_CHARS: usize = 600;
/// Refused rules shown to the judge, the latest of the category.
pub(crate) const REFUSED_SENT: usize = 20;
/// A rule holding this many words in a row of the dictation quotes it.
const QUOTED_WORDS: usize = 6;
const DAY: i64 = 86_400;

impl StyleRule {
    /// Kept by the user, or shown by 3 dictations over 2 days.
    pub fn active(&self) -> bool {
        if self.by_user {
            return true;
        }
        let mut ids: Vec<i64> = self.supports.iter().map(|s| s.history_id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut days: Vec<i64> = self.supports.iter().map(|s| s.at.div_euclid(DAY)).collect();
        days.sort_unstable();
        days.dedup();
        ids.len() >= ACTIVE_AT && days.len() >= 2
    }
}

/// The style category of an app: code and terminals write to an AI or a
/// shell alike, so they share their rules.
pub(crate) fn style_category(content: Content, terminal: bool) -> Content {
    if terminal || content == Content::Code {
        Content::Ai
    } else {
        content
    }
}

/// Words lowercased, without accents or punctuation.
fn words_of(text: &str) -> Vec<String> {
    // A decomposed accent (e + U+0301) is dropped like a composed one.
    let folded: String = text
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .map(crate::audio_toolkit::text::fold_accent)
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The texts differ only by the case of their first letter and their final
/// punctuation, which the app sets at the junction: no style to learn.
pub(crate) fn edges_only(pasted: &str, kept: &str) -> bool {
    let core = |s: &str| {
        // What the junction drops at the end, and nothing more.
        let mut s = s.trim().to_string();
        crate::junction::strip_end(&mut s);
        let s = s.trim_end();
        // The first letter, after an opening quote or parenthesis only: a
        // Markdown `#`, `- ` or `[` and what follows are the user's.
        let start = s
            .find(|c: char| !"«“‘„‹\"'( \u{a0}\u{202f}".contains(c))
            .unwrap_or(s.len());
        let (head, rest) = s.split_at(start);
        let mut chars = rest.chars();
        match chars.next() {
            Some(first) => format!("{head}{}{}", first.to_lowercase(), chars.as_str()),
            None => s.to_string(),
        }
    };
    core(pasted) == core(kept)
}

/// A rule's comparison key: case, accents and punctuation ignored.
pub(crate) fn normalized(rule: &str) -> String {
    words_of(rule).join(" ")
}

/// `rule` holds [`QUOTED_WORDS`] words in a row of `dictated`.
fn quotes(rule: &str, dictated: &str) -> bool {
    let (rule, text) = (words_of(rule), words_of(dictated));
    rule.windows(QUOTED_WORDS)
        .any(|run| text.windows(QUOTED_WORDS).any(|t| t == run))
}

/// The category's active rules for the rewrite: the user's first, whole
/// rules only, up to [`SENT_CHARS`].
pub(crate) fn rules_for(m: &Memory, category: Content) -> Vec<String> {
    let mut active: Vec<&StyleRule> = m
        .rules
        .iter()
        .filter(|r| r.category == category && r.active())
        .collect();
    // Stable: within each group, the stored order.
    active.sort_by_key(|r| !r.by_user);
    let mut used = 0;
    active
        .into_iter()
        .map(|r| r.rule.clone())
        .take_while(|r| {
            used += r.chars().count();
            used <= SENT_CHARS
        })
        .collect()
}

/// Plan 6: the style rules a dictation or a transformation gets in
/// `category`: the user's written preferences of the category, then those
/// for everywhere, then the learned ones (`learned`, read only when learning
/// is on), whole, up to [`SENT_CHARS`] in all. None in a terminal.
pub(crate) fn rules_sent(
    prefs: &[StylePreference],
    category: Content,
    terminal: bool,
    learning_on: bool,
    learned: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    let learned = if learning_on { learned() } else { Vec::new() };
    let mine: Vec<&str> = if terminal {
        Vec::new()
    } else {
        let of = |scope: Option<Content>| {
            prefs
                .iter()
                .filter(move |p| p.scope == scope)
                .map(|p| p.text.as_str())
        };
        of(Some(category)).chain(of(None)).collect()
    };
    if mine.is_empty() {
        // Exactly what was sent before plan 6 (`rules_for` already cut it).
        return learned;
    }
    // A line too long for what is left is skipped; the next may still fit.
    let mut used = 0;
    mine.into_iter()
        .map(str::to_string)
        .chain(learned)
        .filter(|r| {
            let n = r.chars().count();
            let fits = used + n <= SENT_CHARS;
            used += if fits { n } else { 0 };
            fits
        })
        .collect()
}

/// What the judge is shown of a category: its rules with their ids, and the
/// latest rules the user refused there.
pub(crate) fn judge_view(m: &Memory, category: Content) -> (Vec<(u64, String)>, Vec<String>) {
    let rules = m
        .rules
        .iter()
        .filter(|r| r.category == category)
        .map(|r| (r.id, r.rule.clone()))
        .collect();
    let mut refused: Vec<String> = m
        .refused_rules
        .iter()
        .rev()
        .filter(|(c, _)| *c == category)
        .take(REFUSED_SENT)
        .map(|(_, r)| r.clone())
        .collect();
    refused.reverse();
    (rules, refused)
}

/// Sentence spans of `text`: a sentence ends at a line break, or at `.`,
/// `!`, `?` or `…` followed by a blank (so "0.3.5" and URLs stay whole).
fn sentences(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut spans = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next_blank = chars.peek().is_none_or(|(_, n)| n.is_whitespace());
        let end = c == '\n' || (matches!(c, '.' | '!' | '?' | '…') && next_blank);
        if end {
            let stop = i + c.len_utf8();
            if !text[start..stop].trim().is_empty() {
                spans.push(start..stop);
            }
            start = stop;
        }
    }
    if !text[start..].trim().is_empty() {
        spans.push(start..text.len());
    }
    spans
}

/// The sentences that differ, with one sentence around them; the whole pair
/// when nothing tells them apart.
pub(crate) fn changed_sentences(pasted: &str, kept: &str) -> (String, String) {
    let (a, b) = (sentences(pasted), sentences(kept));
    let same = |x: &std::ops::Range<usize>, y: &std::ops::Range<usize>| {
        pasted[x.clone()].trim() == kept[y.clone()].trim()
    };
    let head = a.iter().zip(&b).take_while(|(x, y)| same(x, y)).count();
    if head == a.len() && head == b.len() {
        return (String::new(), String::new());
    }
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| same(x, y))
        .count();
    let slice = |text: &str, spans: &[std::ops::Range<usize>]| {
        let from = head.saturating_sub(1);
        let to = (spans.len() - tail + 1).min(spans.len());
        match (
            spans.get(from),
            to.checked_sub(1).and_then(|t| spans.get(t)),
        ) {
            (Some(f), Some(t)) if f.start <= t.end => text[f.start..t.end].trim().to_string(),
            _ => text.trim().to_string(),
        }
    };
    (slice(pasted, &a), slice(kept, &b))
}

/// Supports `r` with dictation `l`, once; the news when it becomes active.
/// A rule active once is left alone: the rewrite may have applied it.
fn support(r: &mut StyleRule, l: &Lesson, history_id: i64, now: i64) -> Option<LearnedNews> {
    r.last_seen = now;
    if r.ever_active || r.by_user {
        return None;
    }
    if !r.supports.iter().any(|s| s.history_id == history_id) {
        r.supports.push(Support {
            history_id,
            at: l.at,
        });
        let over = r.supports.len().saturating_sub(SUPPORTS_KEPT);
        r.supports.drain(..over);
    }
    r.active().then(|| {
        r.ever_active = true;
        LearnedNews::Rule {
            id: r.id,
            rule: r.rule.clone(),
        }
    })
}

/// Room for one more rule in `category`: the oldest pending rule of the
/// judge's leaves when it is full; `false` when only active rules are left.
fn make_room(m: &mut Memory, category: Content) -> bool {
    let of_category = m.rules.iter().filter(|r| r.category == category).count();
    if of_category < RULES_PER_CATEGORY {
        return true;
    }
    let oldest = m
        .rules
        .iter()
        .enumerate()
        .filter(|(_, r)| r.category == category && !r.active())
        .min_by_key(|(_, r)| r.last_seen)
        .map(|(i, _)| i);
    oldest.map(|i| m.rules.remove(i)).is_some()
}

/// The judge's answer to `l`, applied: rules created, supported or retired.
/// `sent` are the ids the judge was shown, `dictated` the texts it read.
pub(crate) fn apply(
    m: &mut Memory,
    v: &crate::judge::Verdicts,
    l: &Lesson,
    category: Content,
    sent: &[u64],
    dictated: &str,
    now: i64,
) -> Vec<LearnedNews> {
    // No dictation to stand for: nothing can count as a support.
    let Some(history_id) = l.history_id else {
        return Vec::new();
    };
    let mut news = Vec::new();
    // Only rules the judge was shown, still there: one deleted or refused
    // during the call never comes back.
    for id in v.reinforce.iter().filter(|id| sent.contains(id)) {
        if let Some(r) = m.rules.iter_mut().find(|r| r.id == *id) {
            news.extend(support(r, l, history_id, now));
        }
    }
    // Only rules that really go count against the cap.
    let mut retired = 0;
    for id in v.retire.iter().filter(|id| sent.contains(id)) {
        if retired == MAX_PER_REPLY {
            break;
        }
        let before = m.rules.len();
        m.rules
            .retain(|r| r.id != *id || r.ever_active || r.by_user);
        retired += before - m.rules.len();
    }
    // New rules last: a full category makes room only after the rules this
    // reply supports or retires, a `create` that repeats one included
    // (Codex reviews of tasks 1 and 2).
    let mut fresh: Vec<&str> = Vec::new();
    for text in &v.create {
        let text = text.trim();
        let key = normalized(text);
        if key.is_empty()
            || text.chars().count() > RULE_CHARS
            || m.refused_rules.contains(&(category, key.clone()))
            || quotes(text, dictated)
        {
            continue;
        }
        let same = m
            .rules
            .iter_mut()
            .find(|r| r.category == category && normalized(&r.rule) == key);
        match same {
            Some(r) => news.extend(support(r, l, history_id, now)),
            // Two new rules alike in one reply take one place.
            None if !fresh.iter().any(|f| normalized(f) == key) => fresh.push(text),
            None => {}
        }
    }
    for text in fresh.into_iter().take(MAX_PER_REPLY) {
        if !make_room(m, category) {
            continue;
        }
        let id = m.next_rule_id;
        m.next_rule_id += 1;
        m.rules.push(StyleRule {
            id,
            rule: text.to_string(),
            category,
            supports: vec![Support {
                history_id,
                at: l.at,
            }],
            by_user: false,
            last_seen: now,
            ever_active: false,
        });
    }
    news
}

/// The user undid or removed the rule: it goes, and never comes back.
pub(crate) fn refuse(m: &mut Memory, id: u64) {
    let Some(i) = m.rules.iter().position(|r| r.id == id) else {
        return;
    };
    let r = m.rules.remove(i);
    let refused = (r.category, normalized(&r.rule));
    if !m.refused_rules.contains(&refused) {
        m.refused_rules.push(refused);
    }
}

/// Dictation `history_id` was deleted by the user: it supports nothing any
/// more (the retention's deletions keep their supports, plan 5 C3).
pub(crate) fn drop_supports_of(m: &mut Memory, history_id: i64) -> bool {
    let mut dropped = false;
    for r in &mut m.rules {
        let before = r.supports.len();
        r.supports.retain(|s| s.history_id != history_id);
        dropped |= r.supports.len() < before;
    }
    dropped
}

/// How Settings shows a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    Active,
    Pending,
    // Kept by the user.
    Kept,
}

/// A style rule as Settings lists it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
pub struct StyleRuleView {
    pub id: u64,
    pub rule: String,
    pub category: Content,
    pub state: RuleState,
    /// Dictations that showed it (the latest [`SUPPORTS_KEPT`]).
    pub supports: u32,
}

pub(crate) fn view(r: &StyleRule) -> StyleRuleView {
    StyleRuleView {
        id: r.id,
        rule: r.rule.clone(),
        category: r.category,
        state: if r.by_user {
            RuleState::Kept
        } else if r.active() {
            RuleState::Active
        } else {
            RuleState::Pending
        },
        supports: r.supports.len() as u32,
    }
}

/// Plan 6: a written preference's length, and how many one scope holds.
pub(crate) const PREF_CHARS: usize = 200;
pub(crate) const PREFS_PER_SCOPE: usize = 20;

/// Why a list of written preferences was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PrefError {
    Empty,
    TooLong,
    MultiLine,
    TooMany,
    Duplicate,
    BadScope,
    NotSaved,
}

/// The preference at `index` is refused for `error` (`NotSaved`: the whole
/// list, `index` 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
pub struct PrefRejected {
    pub index: u32,
    pub error: PrefError,
}

/// The list as it will be kept, texts trimmed; the first preference refused
/// otherwise.
pub(crate) fn validate_preferences(
    list: &[StylePreference],
) -> Result<Vec<StylePreference>, PrefRejected> {
    let mut kept: Vec<StylePreference> = Vec::with_capacity(list.len());
    for (i, p) in list.iter().enumerate() {
        // A byte-order mark too: JavaScript trims it, Rust doesn't.
        let text = p
            .text
            .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let same_scope = || kept.iter().filter(|k| k.scope == p.scope);
        let error = if text.is_empty() {
            Some(PrefError::Empty)
        } else if text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            // One line each: a line break would make a line of its own in
            // the context block.
            Some(PrefError::MultiLine)
        } else if text.chars().count() > PREF_CHARS {
            Some(PrefError::TooLong)
        } else if p.scope == Some(Content::Code) {
            Some(PrefError::BadScope)
        } else if same_scope().any(|k| same_preference(&k.text, text)) {
            Some(PrefError::Duplicate)
        } else if same_scope().count() >= PREFS_PER_SCOPE {
            Some(PrefError::TooMany)
        } else {
            None
        };
        if let Some(error) = error {
            return Err(PrefRejected {
                index: i as u32,
                error,
            });
        }
        kept.push(StylePreference {
            text: text.to_string(),
            scope: p.scope,
        });
    }
    Ok(kept)
}

/// Two preferences that differ only by case, spacing or the final mark.
/// Punctuation inside stays: « -- » and « … » are what some are about.
fn same_preference(a: &str, b: &str) -> bool {
    let key = |s: &str| {
        s.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(['.', '!', '?'])
            .trim_end()
            .to_string()
    };
    key(a) == key(b)
}

/// The user keeps the rule: active, the judge never retires it.
pub(crate) fn keep(m: &mut Memory, id: u64) {
    if let Some(r) = m.rules.iter_mut().find(|r| r.id == id) {
        r.by_user = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::Verdicts;

    const D: i64 = DAY;

    fn rule(id: u64, text: &str, category: Content) -> StyleRule {
        StyleRule {
            id,
            rule: text.into(),
            category,
            supports: Vec::new(),
            by_user: false,
            last_seen: 0,
            ever_active: false,
        }
    }

    fn lesson(id: i64, at: i64) -> Lesson {
        Lesson {
            inserted: "a".into(),
            kept: "b".into(),
            app: "code".into(),
            at,
            tries: 0,
            history_id: Some(id),
        }
    }

    fn verdicts(create: &[&str], reinforce: &[u64], retire: &[u64]) -> Verdicts {
        Verdicts {
            create: create.iter().map(|s| s.to_string()).collect(),
            reinforce: reinforce.to_vec(),
            retire: retire.to_vec(),
        }
    }

    const PUIS: &str = "Écrire « puis » plutôt que « et ensuite ».";

    #[test]
    fn old_rules_are_dropped_and_words_kept() {
        let json = br#"{"words":[{"term":"Qwen","heard":["Quen"],"count":2,"last_seen":1}],
            "rules":[{"rule":"Toujours vouvoyer.","count":2,"active":true,"last_seen":1,"apps":[]}]}"#;
        let m: Memory = serde_json::from_slice(json).unwrap();
        assert!(m.rules.is_empty());
        assert_eq!(m.words[0].term, "Qwen");
        let out = serde_json::to_string(&m).unwrap();
        assert!(
            out.contains("\"style\"") && !out.contains("\"rules\""),
            "{out}"
        );
    }

    /// The Memory of flow-v0.3.5, its words and rules only: a rollback reads
    /// the new file and writes it back without losing a word.
    #[test]
    fn old_memory_is_still_read_by_0_3_5() {
        #[derive(serde::Deserialize, serde::Serialize)]
        struct OldRule {
            rule: String,
            count: u32,
            active: bool,
            last_seen: i64,
            #[serde(default)]
            apps: Vec<String>,
        }
        #[derive(serde::Deserialize, serde::Serialize)]
        struct OldMemory {
            words: Vec<super::super::store::Learned>,
            #[serde(default)]
            rules: Vec<OldRule>,
        }
        let mut m: Memory = serde_json::from_slice(
            br#"{"words":[{"term":"Qwen","heard":["Quen"],"count":2,"last_seen":1}]}"#,
        )
        .unwrap();
        m.rules.push(rule(0, PUIS, Content::Ai));
        let old: OldMemory = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert!(old.rules.is_empty());
        let back: Memory = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(back.words, m.words);
    }

    #[test]
    fn three_dictations_on_two_days_activate() {
        let mut r = rule(0, PUIS, Content::Ai);
        let s = |history_id, at| Support { history_id, at };
        r.supports = vec![s(1, 10), s(2, 20), s(3, 30)];
        assert!(!r.active(), "three on one day");
        r.supports[2].at = D + 30;
        assert!(r.active());
        r.supports = vec![s(1, 10), s(1, D + 10)];
        assert!(!r.active(), "one dictation is one support");
        let mut mine = rule(1, PUIS, Content::Ai);
        mine.by_user = true;
        assert!(mine.active());
    }

    #[test]
    fn style_category_groups_code_and_terminals_with_ai() {
        assert_eq!(style_category(Content::Code, false), Content::Ai);
        assert_eq!(style_category(Content::Other, true), Content::Ai);
        assert_eq!(style_category(Content::Ai, false), Content::Ai);
        assert_eq!(style_category(Content::Email, false), Content::Email);
        assert_eq!(style_category(Content::Other, false), Content::Other);
    }

    #[test]
    fn category_of_a_history_label() {
        let of = super::super::rule_category;
        assert_eq!(of("chrome · mail.google.com"), Content::Email);
        assert_eq!(of("code"), Content::Ai);
        assert_eq!(of("windowsterminal"), Content::Ai);
        assert_eq!(of("chrome · chatgpt.com"), Content::Ai);
        assert_eq!(of(""), Content::Other);
    }

    #[test]
    fn normalized_ignores_case_accents_and_punctuation() {
        assert_eq!(
            normalized("Éviter « donc », en début."),
            normalized("eviter donc en DEBUT")
        );
        assert_eq!(normalized("l'été"), "l ete");
    }

    #[test]
    fn only_the_category_rules_are_sent() {
        let active = |id, text: &str, c| {
            let mut r = rule(id, text, c);
            r.supports = vec![
                Support {
                    history_id: 1,
                    at: 0,
                },
                Support {
                    history_id: 2,
                    at: 0,
                },
                Support {
                    history_id: 3,
                    at: D,
                },
            ];
            r
        };
        let mut mine = rule(3, "Tutoyer.", Content::Ai);
        mine.by_user = true;
        let m = Memory {
            rules: vec![
                active(0, "Vouvoyer.", Content::Email),
                active(1, PUIS, Content::Ai),
                rule(2, "En attente.", Content::Ai),
                mine,
                active(4, &"x".repeat(590), Content::Ai),
            ],
            ..Default::default()
        };
        // Whole rules only: the long one doesn't fit after the first two.
        assert_eq!(
            rules_for(&m, Content::Ai),
            vec!["Tutoyer.".to_string(), PUIS.into()]
        );
        assert_eq!(rules_for(&m, Content::Email), vec!["Vouvoyer.".to_string()]);
        assert!(rules_for(&m, Content::Document).is_empty());
    }

    #[test]
    fn the_judge_sees_the_category_and_its_latest_refusals() {
        let mut m = Memory {
            rules: vec![
                rule(0, "Vouvoyer.", Content::Email),
                rule(1, PUIS, Content::Ai),
            ],
            ..Default::default()
        };
        for i in 0..25 {
            m.refused_rules.push((Content::Ai, format!("r{i}")));
        }
        m.refused_rules.push((Content::Email, "autre".into()));
        let (rules, refused) = judge_view(&m, Content::Ai);
        assert_eq!(rules, vec![(1, PUIS.to_string())]);
        assert_eq!(refused.len(), REFUSED_SENT);
        assert_eq!(refused.last().map(String::as_str), Some("r24"));
    }

    #[test]
    fn only_changed_sentences_are_sent() {
        let pasted = "Un. Deux. Trois et ensuite. Quatre. Cinq.";
        let kept = "Un. Deux. Trois puis. Quatre. Cinq.";
        assert_eq!(
            changed_sentences(pasted, kept),
            (
                "Deux. Trois et ensuite. Quatre.".into(),
                "Deux. Trois puis. Quatre.".into()
            )
        );
        // An added and a removed sentence, at a line break.
        assert_eq!(
            changed_sentences("Un.\nDeux.\nTrois.", "Un.\nDeux.\nAjout.\nTrois."),
            ("Deux.\nTrois.".into(), "Deux.\nAjout.\nTrois.".into())
        );
        assert_eq!(
            changed_sentences("Un. Deux. Trois.", "Un. Trois."),
            ("Un. Deux. Trois.".into(), "Un. Trois.".into())
        );
        // A version and a URL are not sentence ends.
        assert_eq!(
            changed_sentences(
                "Voir 0.3.5 sur https://a.b/c. Fin.",
                "Voir 0.3.6 sur https://a.b/c. Fin."
            ),
            (
                "Voir 0.3.5 sur https://a.b/c. Fin.".into(),
                "Voir 0.3.6 sur https://a.b/c. Fin.".into()
            )
        );
        // One sentence: the whole pair.
        assert_eq!(
            changed_sentences("et ensuite", "puis"),
            ("et ensuite".into(), "puis".into())
        );
        assert_eq!(
            changed_sentences("Même.", "Même."),
            (String::new(), String::new())
        );
    }

    #[test]
    fn three_corrections_on_two_days_activate_a_rule() {
        let mut m = Memory::default();
        let v = verdicts(&[PUIS], &[], &[]);
        assert!(apply(&mut m, &v, &lesson(1, 0), Content::Ai, &[], "a b", 0).is_empty());
        assert_eq!((m.rules.len(), m.rules[0].id, m.next_rule_id), (1, 0, 1));
        let again = verdicts(&[], &[0], &[]);
        assert!(apply(&mut m, &again, &lesson(2, 10), Content::Ai, &[0], "a b", 10).is_empty());
        let news = apply(&mut m, &again, &lesson(3, D), Content::Ai, &[0], "a b", D);
        assert_eq!(
            news,
            vec![LearnedNews::Rule {
                id: 0,
                rule: PUIS.into()
            }]
        );
        assert!(m.rules[0].active() && m.rules[0].ever_active);
        // The same text created again counts as support, in its category only.
        let mut m = Memory::default();
        apply(&mut m, &v, &lesson(1, 0), Content::Ai, &[], "", 0);
        apply(
            &mut m,
            &verdicts(&["ecrire puis plutot que et ensuite"], &[], &[]),
            &lesson(2, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert_eq!((m.rules.len(), m.rules[0].supports.len()), (1, 2));
        apply(&mut m, &v, &lesson(3, 0), Content::Email, &[], "", 0);
        assert_eq!(m.rules.len(), 2);
    }

    #[test]
    fn answers_on_one_day_count_the_dictation_days() {
        let mut m = Memory::default();
        let now = 10 * D;
        apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &lesson(1, 7 * D),
            Content::Ai,
            &[],
            "",
            now,
        );
        apply(
            &mut m,
            &verdicts(&[], &[0], &[]),
            &lesson(2, 7 * D),
            Content::Ai,
            &[0],
            "",
            now,
        );
        let news = apply(
            &mut m,
            &verdicts(&[], &[0], &[]),
            &lesson(3, 8 * D),
            Content::Ai,
            &[0],
            "",
            now,
        );
        assert_eq!(news.len(), 1);
    }

    #[test]
    fn an_active_rule_gains_no_support_and_is_not_retired() {
        let mut m = Memory {
            rules: vec![rule(0, PUIS, Content::Ai)],
            next_rule_id: 1,
            ..Default::default()
        };
        m.rules[0].ever_active = true;
        m.rules[0].supports = vec![Support {
            history_id: 1,
            at: 0,
        }];
        let v = verdicts(&[], &[0], &[0]);
        assert!(apply(&mut m, &v, &lesson(2, D), Content::Ai, &[0], "", 5).is_empty());
        assert_eq!(m.rules.len(), 1);
        assert_eq!((m.rules[0].supports.len(), m.rules[0].last_seen), (1, 5));
        let v = verdicts(&[], &[], &[0]);
        apply(&mut m, &v, &lesson(3, D), Content::Ai, &[0], "", 5);
        assert_eq!(m.rules.len(), 1, "an active rule leaves by the user only");
    }

    #[test]
    fn a_pending_rule_is_retired_by_the_judge() {
        let mut m = Memory {
            rules: vec![rule(0, PUIS, Content::Ai), rule(1, "Tutoyer.", Content::Ai)],
            next_rule_id: 2,
            ..Default::default()
        };
        m.rules[1].by_user = true;
        apply(
            &mut m,
            &verdicts(&[], &[], &[0, 1]),
            &lesson(2, 0),
            Content::Ai,
            &[0, 1],
            "",
            0,
        );
        let ids: Vec<u64> = m.rules.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![1], "by_user rules are never retired");
        assert!(m.refused_rules.is_empty(), "retired, not refused");
    }

    #[test]
    fn a_rule_quoting_the_text_is_refused() {
        let dictated = "on se voit jeudi à quatorze heures au bureau";
        let mut m = Memory::default();
        let quote = "Écrire « on se voit jeudi à quatorze heures ».";
        apply(
            &mut m,
            &verdicts(&[quote], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            dictated,
            0,
        );
        assert!(m.rules.is_empty());
        let five = "Préférer « se voit jeudi à quatorze » au futur.";
        apply(
            &mut m,
            &verdicts(&[five], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            dictated,
            0,
        );
        assert_eq!(m.rules.len(), 1);
    }

    #[test]
    fn a_long_or_empty_rule_is_refused() {
        let mut m = Memory::default();
        let long = "a ".repeat(RULE_CHARS);
        apply(
            &mut m,
            &verdicts(&[&long, " ", "« »"], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert!(m.rules.is_empty());
    }

    #[test]
    fn a_refused_rule_never_returns() {
        let mut m = Memory::default();
        apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        refuse(&mut m, 0);
        assert!(m.rules.is_empty());
        assert_eq!(m.refused_rules, vec![(Content::Ai, normalized(PUIS))]);
        let paraphrase = "ecrire PUIS plutot que et ensuite";
        apply(
            &mut m,
            &verdicts(&[paraphrase], &[], &[]),
            &lesson(2, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert!(m.rules.is_empty());
        apply(
            &mut m,
            &verdicts(&[paraphrase], &[], &[]),
            &lesson(2, 0),
            Content::Email,
            &[],
            "",
            0,
        );
        assert_eq!(m.rules.len(), 1, "refused in its category only");
    }

    #[test]
    fn a_rule_refused_during_the_call_stays_refused() {
        let mut m = Memory::default();
        for _ in 0..8 {
            m.next_rule_id += 1;
        }
        apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert_eq!(m.rules[0].id, 8);
        refuse(&mut m, 8);
        let late = verdicts(&[PUIS], &[8], &[]);
        apply(&mut m, &late, &lesson(2, 0), Content::Ai, &[8], "", 0);
        assert!(m.rules.is_empty());
        apply(
            &mut m,
            &verdicts(&["Tutoyer."], &[], &[]),
            &lesson(3, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert_eq!(m.rules[0].id, 9, "an id is never reused");
    }

    #[test]
    fn an_unknown_id_is_ignored() {
        let mut m = Memory {
            rules: vec![rule(0, PUIS, Content::Ai)],
            next_rule_id: 1,
            ..Default::default()
        };
        // Not shown to the judge: neither supported nor retired.
        apply(
            &mut m,
            &verdicts(&[], &[0, 99], &[0, 42]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert_eq!(m.rules.len(), 1);
        assert!(m.rules[0].supports.is_empty());
    }

    #[test]
    fn a_full_category_creates_only_by_dropping_a_pending_rule() {
        let mut m = Memory::default();
        for i in 0..RULES_PER_CATEGORY as u64 {
            let mut r = rule(i, &format!("Règle {i}."), Content::Ai);
            r.last_seen = i as i64;
            r.by_user = i > 0;
            m.rules.push(r);
        }
        m.next_rule_id = RULES_PER_CATEGORY as u64;
        apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert!(
            m.rules.iter().all(|r| r.id != 0),
            "the pending rule made room"
        );
        assert_eq!(m.rules.len(), RULES_PER_CATEGORY);
        // Only kept rules left: nothing is created.
        keep(&mut m, RULES_PER_CATEGORY as u64);
        apply(
            &mut m,
            &verdicts(&["Tutoyer."], &[], &[]),
            &lesson(2, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        assert!(m.rules.iter().all(|r| r.rule != "Tutoyer."));
    }

    /// Final review: a runaway reply can't empty a full category at once.
    #[test]
    fn one_reply_creates_three_rules_at_most() {
        let mut m = Memory::default();
        for i in 0..RULES_PER_CATEGORY as u64 {
            let mut r = rule(i, &format!("Règle {i}."), Content::Ai);
            r.last_seen = i as i64;
            m.rules.push(r);
        }
        m.next_rule_id = RULES_PER_CATEGORY as u64;
        let many: Vec<String> = (0..12)
            .map(|i| format!("Nouvelle règle numéro {i}."))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        apply(
            &mut m,
            &verdicts(&many, &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            "",
            // Later than every old rule: the new ones are never the oldest.
            100,
        );
        let old = m
            .rules
            .iter()
            .filter(|r| r.id < RULES_PER_CATEGORY as u64)
            .count();
        // A literal: raising the cap must fail here (Codex final review).
        assert_eq!(old, 9);
    }

    /// Codex final review: a runaway reply can't retire a whole category
    /// of pending rules either.
    #[test]
    fn one_reply_retires_three_rules_at_most() {
        let mut m = Memory::default();
        for i in 0..RULES_PER_CATEGORY as u64 {
            m.rules.push(rule(i, &format!("Règle {i}."), Content::Ai));
        }
        let all: Vec<u64> = (0..RULES_PER_CATEGORY as u64).collect();
        apply(
            &mut m,
            &verdicts(&[], &[], &all),
            &lesson(1, 0),
            Content::Ai,
            &all,
            "",
            100,
        );
        assert_eq!(m.rules.len(), 9);
    }

    /// Codex review of the fixes: only rules that really go count, so a
    /// reply naming protected or repeated ids still retires pending ones.
    #[test]
    fn retires_that_change_nothing_leave_the_cap_alone() {
        let mut m = Memory::default();
        for i in 1..=6 {
            m.rules.push(rule(i, &format!("Règle {i}."), Content::Ai));
        }
        m.rules[0].ever_active = true;
        m.rules[1].by_user = true;
        let all: Vec<u64> = (1..=6).collect();
        apply(
            &mut m,
            &verdicts(&[], &[], &[1, 1, 2, 3, 4, 5, 6]),
            &lesson(1, 0),
            Content::Ai,
            &all,
            "",
            100,
        );
        let left: Vec<u64> = m.rules.iter().map(|r| r.id).collect();
        assert_eq!(left, [1, 2, 6]);
    }

    /// Codex final review: three wordings of one new rule take one place,
    /// not the reply's three, so a distinct fourth proposal still gets in.
    #[test]
    fn wordings_of_one_new_rule_take_one_place() {
        let mut m = Memory::default();
        let v = verdicts(
            &[
                "Écrire « puis ».",
                "écrire puis",
                "Ecrire « puis » !",
                "Tutoyer.",
                "Phrases courtes.",
            ],
            &[],
            &[],
        );
        apply(&mut m, &v, &lesson(1, 0), Content::Ai, &[], "", 0);
        let rules: Vec<&str> = m.rules.iter().map(|r| r.rule.as_str()).collect();
        assert_eq!(rules, ["Écrire « puis ».", "Tutoyer.", "Phrases courtes."]);
    }

    #[test]
    fn supports_are_capped() {
        let mut m = Memory::default();
        apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &lesson(0, 0),
            Content::Ai,
            &[],
            "",
            0,
        );
        for i in 1..=SUPPORTS_KEPT as i64 {
            apply(
                &mut m,
                &verdicts(&[], &[0], &[]),
                &lesson(i, 0),
                Content::Ai,
                &[0],
                "",
                0,
            );
        }
        assert_eq!(m.rules[0].supports.len(), SUPPORTS_KEPT);
        assert_eq!(m.rules[0].supports[0].history_id, 1, "the oldest leaves");
    }

    #[test]
    fn a_lesson_without_a_dictation_teaches_nothing() {
        let mut m = Memory::default();
        let mut l = lesson(1, 0);
        l.history_id = None;
        assert!(apply(
            &mut m,
            &verdicts(&[PUIS], &[], &[]),
            &l,
            Content::Ai,
            &[],
            "",
            0
        )
        .is_empty());
        assert!(m.rules.is_empty());
    }

    /// Codex review of task 1: a full category makes room only after the
    /// reply's supports, so the rule it completes is never the one evicted.
    #[test]
    fn a_full_category_supports_before_making_room() {
        let mut m = Memory::default();
        for i in 0..RULES_PER_CATEGORY as u64 {
            let mut r = rule(i, &format!("Règle {i}."), Content::Ai);
            r.last_seen = i as i64;
            r.by_user = i > 1;
            m.rules.push(r);
        }
        m.rules[0].supports = vec![
            Support {
                history_id: 1,
                at: 0,
            },
            Support {
                history_id: 2,
                at: D,
            },
        ];
        m.next_rule_id = RULES_PER_CATEGORY as u64;
        let v = verdicts(&[PUIS], &[0], &[]);
        let news = apply(&mut m, &v, &lesson(3, D), Content::Ai, &[0], "", D);
        assert_eq!(news.len(), 1, "rule 0 got its third dictation");
        let ids: Vec<u64> = m.rules.iter().map(|r| r.id).collect();
        assert!(ids.contains(&0) && !ids.contains(&1), "{ids:?}");
        assert!(m.rules.iter().any(|r| r.rule == PUIS));
        // Codex review of task 2: the same through a `create` that repeats
        // rule 0, listed after a new rule.
        let mut m = Memory::default();
        for i in 0..RULES_PER_CATEGORY as u64 {
            let mut r = rule(i, &format!("Règle {i}."), Content::Ai);
            r.last_seen = i as i64;
            r.by_user = i > 1;
            m.rules.push(r);
        }
        m.rules[0].supports = vec![
            Support {
                history_id: 1,
                at: 0,
            },
            Support {
                history_id: 2,
                at: D,
            },
        ];
        m.next_rule_id = RULES_PER_CATEGORY as u64;
        let v = verdicts(&[PUIS, "règle 0"], &[], &[]);
        let news = apply(&mut m, &v, &lesson(3, D), Content::Ai, &[0], "", D);
        assert_eq!(news.len(), 1, "rule 0 got its third dictation");
        assert!(m.rules.iter().any(|r| r.id == 0));
    }

    /// Lab of task 3: the judge learned "no capital letter" from a case-only
    /// change, which the app's junction makes. Such a change is never sent.
    #[test]
    fn a_change_of_first_letter_or_final_mark_is_not_a_lesson() {
        assert!(edges_only(
            "Lance les tests unitaires.",
            "lance les tests unitaires"
        ));
        assert!(edges_only(
            "Super, c'est en prod !",
            "super, c'est en prod."
        ));
        assert!(edges_only("  Fini.\n", "fini"));
        assert!(!edges_only(
            "Lance les tests et ensuite.",
            "Lance les tests puis."
        ));
        assert!(!edges_only(
            "Super, c'est en prod !",
            "Super ! C'est en prod"
        ));
        assert!(!edges_only("Bonjour Marc", "bonjour marc"));
        // The junction only drops `.`, `!` and `?`: a colon is the user's.
        assert!(!edges_only("Verdict :", "Verdict."));
    }

    /// Codex final review: the first letter after an opening quote is an
    /// edge too, but not after a Markdown mark, and a CJK final mark is the
    /// user's (the junction only sets `.`, `!` and `?`).
    fn pref(text: &str, scope: Option<Content>) -> StylePreference {
        StylePreference {
            text: text.into(),
            scope,
        }
    }

    fn refused(list: &[StylePreference]) -> Option<(u32, PrefError)> {
        validate_preferences(list).err().map(|r| (r.index, r.error))
    }

    fn learned() -> Vec<String> {
        vec![PUIS.to_string()]
    }

    #[test]
    fn category_then_everywhere_then_learned() {
        let prefs = [
            pref("Partout.", None),
            pref("Pour le mail.", Some(Content::Email)),
            pref("Pour l'IA.", Some(Content::Ai)),
        ];
        assert_eq!(
            rules_sent(&prefs, Content::Ai, false, true, learned),
            vec!["Pour l'IA.".to_string(), "Partout.".into(), PUIS.into()]
        );
    }

    #[test]
    fn a_mail_preference_stays_out_of_slack() {
        let prefs = [pref("Vouvoyer.", Some(Content::Email))];
        assert_eq!(
            rules_sent(&prefs, Content::WorkChat, false, true, learned),
            learned()
        );
    }

    #[test]
    fn nothing_in_a_terminal_even_everywhere() {
        let prefs = [
            pref("Partout.", None),
            pref("Pour l'IA.", Some(Content::Ai)),
        ];
        // The terminal keeps its learned rules, as before plan 6.
        assert_eq!(
            rules_sent(&prefs, Content::Ai, true, true, learned),
            learned()
        );
    }

    #[test]
    fn learning_off_still_sends_preferences() {
        let prefs = [pref("Partout.", None)];
        let mut asked = false;
        let sent = rules_sent(&prefs, Content::Email, false, false, || {
            asked = true;
            learned()
        });
        assert_eq!(sent, vec!["Partout.".to_string()]);
        assert!(!asked, "learned rules are not even read");
    }

    #[test]
    fn without_preferences_learned_rules_are_unchanged() {
        let many: Vec<String> = (0..5).map(|i| format!("{i}{}", "x".repeat(150))).collect();
        assert_eq!(
            rules_sent(&[], Content::Ai, false, true, || many.clone()),
            many,
            "rules_for already cut them: nothing moves"
        );
        assert!(rules_sent(&[], Content::Ai, false, false, learned).is_empty());
    }

    #[test]
    fn the_budget_keeps_whole_rules() {
        let long = |c: char| c.to_string().repeat(PREF_CHARS);
        let prefs = [
            pref(&long('a'), None),
            pref(&long('b'), None),
            pref(&long('c'), None),
        ];
        // 600 chars of preferences: the learned rule has no room left.
        assert_eq!(
            rules_sent(&prefs, Content::Ai, false, true, learned),
            vec![long('a'), long('b'), long('c')]
        );
        let prefs = [pref(&long('a'), None), pref(&"b".repeat(150), None)];
        let sent = rules_sent(&prefs, Content::Ai, false, true, || {
            vec!["x".repeat(300), "y".repeat(10)]
        });
        // 200 + 150 + 300 > 600: the 300 is skipped, the 10 still fits.
        assert_eq!(sent, vec![long('a'), "b".repeat(150), "y".repeat(10)]);
    }

    #[test]
    fn a_preference_is_one_line_of_200_chars_at_most() {
        let ok = "é".repeat(PREF_CHARS);
        let kept = validate_preferences(&[pref(&format!("  {ok} "), None)]).unwrap();
        assert_eq!(kept, vec![pref(&ok, None)], "trimmed, counted in chars");
        let long = "é".repeat(PREF_CHARS + 1);
        assert_eq!(
            refused(&[pref("Tutoyer.", None), pref(&long, None)]),
            Some((1, PrefError::TooLong))
        );
        assert_eq!(refused(&[pref("   ", None)]), Some((0, PrefError::Empty)));
        assert_eq!(
            refused(&[pref("Tutoyer.\nVouvoyer.", None)]),
            Some((0, PrefError::MultiLine))
        );
        assert_eq!(
            refused(&[pref("Tutoyer.\rVouvoyer.", None)]),
            Some((0, PrefError::MultiLine))
        );
        // Unicode line and paragraph separators, a tab: a model may read a
        // line break there too.
        for sep in ['\u{2028}', '\u{2029}', '\u{85}', '\t'] {
            assert_eq!(
                refused(&[pref(&format!("Tutoyer.{sep}Vouvoyer."), None)]),
                Some((0, PrefError::MultiLine)),
                "{sep:?}"
            );
        }
    }

    #[test]
    fn twenty_per_scope() {
        let full: Vec<_> = (0..PREFS_PER_SCOPE)
            .map(|i| pref(&format!("Règle {i}"), Some(Content::Email)))
            .collect();
        assert!(validate_preferences(&full).is_ok());
        let mut more = full.clone();
        more.push(pref("Une de trop", Some(Content::Email)));
        assert_eq!(
            refused(&more),
            Some((PREFS_PER_SCOPE as u32, PrefError::TooMany))
        );
        // Another scope has its own room.
        let mut other = full;
        other.push(pref("Une de trop", None));
        assert!(validate_preferences(&other).is_ok());
    }

    #[test]
    fn code_is_not_a_scope() {
        // Code shares the AI category's rules (style_category).
        assert_eq!(
            refused(&[pref("Tutoyer.", Some(Content::Code))]),
            Some((0, PrefError::BadScope))
        );
    }

    #[test]
    fn duplicates_are_refused() {
        assert_eq!(
            refused(&[
                pref("Pas de tiret long.", None),
                pref("pas de TIRET long", None)
            ]),
            Some((1, PrefError::Duplicate))
        );
        // An invisible byte-order mark is not a word.
        assert_eq!(
            refused(&[pref("\u{feff}Tutoyer.", None), pref("Tutoyer.", None)]),
            Some((1, PrefError::Duplicate))
        );
        // French puts a space before `!`.
        assert_eq!(
            refused(&[pref("Faire court !", None), pref("Faire court", None)]),
            Some((1, PrefError::Duplicate))
        );
        // The same words in another scope are another preference.
        assert!(validate_preferences(&[
            pref("Pas de tiret long.", None),
            pref("Pas de tiret long.", Some(Content::Email))
        ])
        .is_ok());
        // Punctuation inside is what such a preference is about.
        assert!(validate_preferences(&[
            pref("Remplacer « -- » par « — ».", None),
            pref("Remplacer « … » par « ... ».", None)
        ])
        .is_ok());
    }

    #[test]
    fn an_ellipsis_is_not_an_edge() {
        // The junction keeps a final `..` run, so the user changed it.
        assert!(!edges_only("D'accord...", "D'accord."));
        assert!(!edges_only("On verra..", "On verra"));
        assert!(edges_only("On verra?!", "on verra"));
        // The junction drops ` ?` and keeps the ellipsis before it.
        assert!(edges_only("On verra... ?", "On verra..."));
        assert!(!edges_only("On verra... ?", "On verra."));
    }

    #[test]
    fn a_quoted_first_letter_is_an_edge() {
        assert!(edges_only("« Bonjour. »", "« bonjour. »"));
        assert!(edges_only("(Voir plus bas.)", "(voir plus bas.)"));
        assert!(!edges_only("« Bonjour Marc. »", "« bonjour marc. »"));
        assert!(!edges_only(
            "## bilan de la semaine",
            "## Bilan de la semaine"
        ));
        assert!(!edges_only(
            "- bilan de la semaine",
            "- Bilan de la semaine"
        ));
        assert!(!edges_only("確認しました。", "確認しました！"));
        assert!(!edges_only("説明します。", "説明します"));
    }

    #[test]
    fn a_decomposed_accent_is_the_same_word() {
        let composed = "Départ mardi avant midi au bureau";
        let decomposed = "De\u{301}part mardi avant midi au bureau";
        assert_eq!(normalized(composed), normalized(decomposed));
        let mut m = Memory::default();
        let quote = format!("Écrire « {decomposed} ».");
        apply(
            &mut m,
            &verdicts(&[&quote], &[], &[]),
            &lesson(1, 0),
            Content::Ai,
            &[],
            composed,
            0,
        );
        assert!(m.rules.is_empty());
    }

    #[test]
    fn the_rule_budget_counts_every_rule() {
        let active = |id: u64| {
            let mut r = rule(id, &format!("{id}{}", "r".repeat(159)), Content::Ai);
            r.by_user = true;
            r
        };
        let m = Memory {
            rules: (0..4).map(active).collect(),
            ..Default::default()
        };
        assert_eq!(rules_for(&m, Content::Ai).len(), 3, "4 × 160 > 600");
    }

    #[test]
    fn deleting_a_dictation_removes_its_support() {
        let s = |history_id, at| Support { history_id, at };
        let mut active = rule(0, PUIS, Content::Ai);
        active.supports = vec![s(1, 0), s(2, 0), s(3, D)];
        active.ever_active = true;
        let mut mine = rule(1, "Tutoyer.", Content::Ai);
        mine.by_user = true;
        mine.supports = vec![s(3, D)];
        let mut m = Memory {
            rules: vec![active, mine],
            ..Default::default()
        };
        assert!(drop_supports_of(&mut m, 3));
        assert!(!m.rules[0].active(), "under 3 dictations: pending again");
        assert_eq!(m.rules[0].supports.len(), 2);
        assert!(m.rules[1].active() && m.rules[1].supports.is_empty());
        let before = m.clone().rules;
        assert!(!drop_supports_of(&mut m, 3));
        assert_eq!(m.rules, before);
    }

    #[test]
    fn a_rule_view_says_its_state() {
        let mut r = rule(4, PUIS, Content::Email);
        r.supports = vec![Support {
            history_id: 1,
            at: 0,
        }];
        let v = view(&r);
        assert_eq!(
            (v.id, v.state, v.supports, v.category),
            (4, RuleState::Pending, 1, Content::Email)
        );
        r.supports.push(Support {
            history_id: 2,
            at: 0,
        });
        r.supports.push(Support {
            history_id: 3,
            at: D,
        });
        assert_eq!(view(&r).state, RuleState::Active);
        r.by_user = true;
        assert_eq!(view(&r).state, RuleState::Kept);
    }

    #[test]
    fn keeping_a_rule_activates_it() {
        let mut m = Memory {
            rules: vec![rule(0, PUIS, Content::Ai)],
            ..Default::default()
        };
        keep(&mut m, 0);
        assert!(m.rules[0].by_user && m.rules[0].active());
        apply(
            &mut m,
            &verdicts(&[], &[], &[0]),
            &lesson(1, 0),
            Content::Ai,
            &[0],
            "",
            0,
        );
        assert_eq!(m.rules.len(), 1);
    }
}
