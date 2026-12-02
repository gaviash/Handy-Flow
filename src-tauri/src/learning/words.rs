//! Words learned from corrections: which changes are names or terms (not
//! meaning or grammar), and how the dictionary records, uses and forgets them.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;

use super::store::{add_heard, save, with_memory, Learned, Memory, Source, WordKind};
use super::text::{align, distance, letters, no_real_word, unify, Tag};

/// Corrections worth learning (F85–F87, EX-2.1): runs of 1 to 4 substituted
/// words between unchanged words. Each run is either a [`Candidate`] for the
/// validator, however far it sounds (`.env` ← « point oeuvre »), or
/// [`Local::Guarded`] by a rule that decides alone: rewrite, case only,
/// truncation or plural, possessive or contraction, meaning word, grammar.
/// Candidates that look like names come first, at most 4 per dictation.
pub fn local_candidates(inserted: &str, fin: &str) -> Vec<Local> {
    let a: Vec<&str> = inserted.split_whitespace().collect();
    let b: Vec<&str> = fin.split_whitespace().collect();
    let mut tags = align(&a, &b);
    // "point MD" → ".md": the alignment pairs "MD" with ".md" (same letters);
    // after a dropped word, a symbol written in front is part of the change.
    for k in 1..tags.len() {
        if let (Tag::Same | Tag::Case, Some(i), Some(j)) = tags[k] {
            let symbol = |w: &str| as_written(w).starts_with(['.', '/', '_']);
            if matches!(tags[k - 1].0, Tag::Del | Tag::Sub) && symbol(b[j]) && !symbol(a[i]) {
                tags[k].0 = Tag::Sub;
            }
        }
    }
    // Dictated words that changed; text typed after the dictation (Ins) is
    // no rewrite of it.
    let edited = tags
        .iter()
        .filter(|t| matches!(t.0, Tag::Sub | Tag::Del))
        .count();
    // A rewrite, not a correction (spec §8.7: > 30 words; or most of a
    // dictation long enough to tell).
    if edited > 30 || (a.len() >= 4 && edited * 2 > a.len()) {
        return vec![Local::Guarded("rewrite")];
    }
    let mut out = Vec::new();
    let mut k = 0;
    let changed = |t: &(Tag, Option<usize>, Option<usize>)| !matches!(t.0, Tag::Same | Tag::Case);
    // Punctuation after a word ends a term: "Quen, GEMA" → "Qwen, gemma" is two.
    let ends_item = |t: &(Tag, Option<usize>, Option<usize>)| {
        let w = t.2.map(|j| b[j]).or(t.1.map(|i| a[i])).unwrap_or("");
        w.ends_with([',', ';', ':', '.', '!', '?'])
    };
    while k < tags.len() {
        if !changed(&tags[k]) {
            k += 1;
            continue;
        }
        let start = k;
        while k < tags.len() && changed(&tags[k]) {
            k += 1;
            if ends_item(&tags[k - 1]) {
                break;
            }
        }
        let run = &tags[start..k];
        // A split or merge ("GPTOC" → "GPT OSS") still holds a substitution.
        if !run.iter().any(|t| t.0 == Tag::Sub) {
            out.push(Local::Guarded("no_substitution"));
            continue;
        }
        let bounded = |t: Option<&(Tag, Option<usize>, Option<usize>)>| {
            t.is_none_or(|t| matches!(t.0, Tag::Same | Tag::Case))
        };
        let after_item = start.checked_sub(1).is_some_and(|s| ends_item(&tags[s]));
        if run.len() > 4 {
            out.push(Local::Guarded("too_long"));
            continue;
        }
        if !(after_item || bounded(start.checked_sub(1).and_then(|s| tags.get(s))))
            || !(ends_item(&tags[k - 1]) || bounded(tags.get(k)))
        {
            out.push(Local::Guarded("unbounded"));
            continue;
        }
        // Rules 12–13: words said for a written symbol ("point MD" → ".md"),
        // read before the punctuation trim, which would drop a lone "/".
        let said = run
            .iter()
            .filter_map(|t| t.1)
            .map(|i| trim(a[i]))
            .collect::<Vec<_>>()
            .join(" ");
        let raw: Vec<&str> = run.iter().filter_map(|t| t.2).map(|j| b[j]).collect();
        let written = as_written(&raw.join(" "));
        if is_formula(&said, &written) {
            out.push(Local::Candidate(Candidate {
                term: written,
                heard: said,
                kind: WordKind::Spoken,
            }));
            continue;
        }
        let heard = run
            .iter()
            .filter_map(|t| t.1)
            .map(|i| trim(a[i]))
            .collect::<Vec<_>>()
            .join(" ");
        let term = run
            .iter()
            .filter_map(|t| t.2)
            .map(|j| trim(b[j]))
            .collect::<Vec<_>>()
            .join(" ");
        let (hk, tk) = (heard.to_lowercase(), term.to_lowercase());
        // A capital only marks a name when it doesn't just open a sentence.
        let opens = |first: Option<usize>, words: &[&str]| {
            first.is_none_or(|j| j == 0 || words[j - 1].ends_with(['.', '!', '?']))
        };
        let capital = |s: &str, opens: bool| {
            s.split(' ').enumerate().any(|(n, w)| {
                w.chars()
                    .enumerate()
                    .any(|(i, c)| c.is_uppercase() && (i > 0 || n > 0 || !opens))
            })
        };
        let term_opens = opens(run.iter().find_map(|t| t.2), &b);
        let heard_opens = opens(run.iter().find_map(|t| t.1), &a);
        // A name the ASR capitalized mid-sentence stays one when the user
        // writes it in lowercase ("Coen" → "qwen").
        let looks_like_term = capital(&term, term_opens)
            || capital(&heard, heard_opens)
            || term.chars().any(|c| c.is_ascii_digit() || c == '_')
            || term.starts_with('.');
        // A name may lengthen what was heard (Jordan → Jordane, E218), never
        // shorten it (E227). A common word's plural is grammar; another affix
        // (slope → slop, prêt → prête) is the validator's call.
        let affix = if looks_like_term {
            hk.starts_with(&tk) || hk.ends_with(&tk)
        } else {
            is_plural(&hk, &tk) || is_plural(&tk, &hk)
        };
        // EX-4 (L07): a name far from a single common word replaces that
        // word, it is not what the recognizer heard ("quelle" → "Kelmorine").
        let common_source = looks_like_term
            && !hk.contains(' ')
            && crate::lexicon::is_common(&hk)
            && distance(&hk, &tk) > 0.6;
        let guard = if term.is_empty() || heard.is_empty() {
            Some("no_substitution")
        } else if common_source {
            Some("common_source")
        } else if is_possessive_or_contraction(&hk, &tk) {
            Some("possessive")
        } else if affix {
            Some("affix")
        } else if looks_like_term {
            None
        } else if run.len() > 3 {
            Some("too_long")
        } else if merged(&hk, &tk) {
            // N8: small words heard for one ("de me" → "dummy"): the
            // validator decides, never the meaning-word or grammar guards.
            None
        } else if has_meaning_word(&hk) || has_meaning_word(&tk) {
            Some("meaning_word")
        } else if is_grammar_change(&hk, &tk) {
            Some("grammar")
        } else {
            None
        };
        out.push(match guard {
            Some(reason) => Local::Guarded(reason),
            None => Local::Candidate(Candidate {
                term,
                heard,
                kind: if looks_like_term {
                    WordKind::Term
                } else {
                    WordKind::Misheard
                },
            }),
        });
    }
    // Names first (Wispr E76), 4 candidates at most.
    let (mut names, rest): (Vec<Local>, Vec<Local>) = out
        .into_iter()
        .partition(|l| matches!(l, Local::Candidate(c) if c.kind == WordKind::Term));
    names.extend(rest);
    let mut sent = 0;
    names.retain(|l| match l {
        Local::Candidate(_) => {
            sent += 1;
            sent <= 4
        }
        Local::Guarded(_) => true,
    });
    names
}

/// The candidates alone, guards logged by reason (never with their text).
#[cfg(test)]
pub fn candidates(inserted: &str, fin: &str) -> Vec<Candidate> {
    local_candidates(inserted, fin)
        .into_iter()
        .filter_map(|l| match l {
            Local::Candidate(c) => Some(c),
            Local::Guarded(reason) => {
                log::debug!("Learning: guarded ({reason})");
                None
            }
        })
        .collect()
}

/// A word as written, without the punctuation around it; a leading dot
/// stays: `.env` is a file name.
fn trim(w: &str) -> String {
    let w = w
        .trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_')
        .trim_start_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.');
    if w.chars().any(char::is_alphanumeric) {
        w.to_string()
    } else {
        String::new()
    }
}

/// N8: a candidate only the merge rule let through (a meaning-word or
/// grammar guard would have stopped it): learned on the validator's explicit
/// acceptance alone.
pub(crate) fn needs_validator(c: &Candidate) -> bool {
    let (h, t) = (c.heard.to_lowercase(), c.term.to_lowercase());
    c.kind == WordKind::Misheard
        && merged(&h, &t)
        && (has_meaning_word(&h) || has_meaning_word(&t) || is_grammar_change(&h, &t))
}

/// N8: several heard words for one written word, close once joined
/// ("de me" → "dummy").
pub(crate) fn merged(heard: &str, term: &str) -> bool {
    heard.contains(' ')
        && !term.contains(' ')
        && distance(&heard.replace(' ', ""), term) <= MERGED_DISTANCE
}

const MERGED_DISTANCE: f64 = 0.6;

/// A local verdict on one changed run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Local {
    Candidate(Candidate),
    Guarded(&'static str),
}

/// `long` is `short` with a plural ending.
fn is_plural(short: &str, long: &str) -> bool {
    long.strip_prefix(short)
        .is_some_and(|d| matches!(d, "s" | "x" | "es"))
}

/// "John" → "John's", "do not" → "don't": not a word to learn (Wispr §9.2).
fn is_possessive_or_contraction(heard: &str, term: &str) -> bool {
    let (h, t) = (heard.replace('’', "'"), term.replace('’', "'"));
    let possessive = |a: &str, b: &str| b.strip_suffix("'s").or(b.strip_suffix('\'')) == Some(a);
    let words = |s: &str| s.split(' ').count();
    possessive(&h, &t)
        || possessive(&t, &h)
        || (h.contains('\'') != t.contains('\'') && words(&h) != words(&t))
}

/// A correction the layer may learn (F85–F87).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub term: String,
    pub heard: String,
    pub kind: WordKind,
}

/// Words whose swap changes the meaning ("mardi" → "jeudi", "oui" → "non"):
/// never learned as misheard, however close they sound.
const MEANING_WORDS: &[&str] = &[
    // numbers
    "zéro",
    "zero",
    "un",
    "une",
    "deux",
    "trois",
    "quatre",
    "cinq",
    "six",
    "sept",
    "huit",
    "neuf",
    "dix",
    "onze",
    "douze",
    "treize",
    "quatorze",
    "quinze",
    "seize",
    "vingt",
    "trente",
    "cent",
    "mille",
    "one",
    "two",
    "three",
    "four",
    "five",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "twenty",
    "hundred",
    "thousand",
    // yes / no / negation
    "oui",
    "non",
    "si",
    "yes",
    "no",
    "ne",
    "pas",
    "jamais",
    "rien",
    "plus",
    "not",
    "never",
    // personal pronouns
    "je",
    "tu",
    "il",
    "elle",
    "on",
    "nous",
    "vous",
    "ils",
    "elles",
    "moi",
    "toi",
    "lui",
    "eux",
    "i",
    "you",
    "he",
    "she",
    "we",
    "they",
    "me",
    "him",
    "her",
    "us",
    "them",
    // English days and months (French ones come from adaptive)
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Pairs a user fixes for grammar, not because the recognizer misheard.
const GRAMMAR_PAIRS: &[(&str, &str)] = &[
    ("their", "they're"),
    ("there", "their"),
    ("there", "they're"),
    ("then", "than"),
    ("your", "you're"),
    ("were", "where"),
    ("quand", "quant"),
    ("peut", "peux"),
    ("voie", "voix"),
    ("près", "prêt"),
    ("leur", "leurs"),
    ("quel", "quelle"),
];

/// French verb endings, longest first: "envoyer" and "envoyé" share "envoy".
const VERB_ENDINGS: &[&str] = &[
    "aient", "ées", "ais", "ait", "ant", "ée", "és", "er", "ez", "ai", "é",
];

/// A grammar fix, never a misheard word: two common words, one under 4 letters
/// (et/est, ces/ses, le/la; not guite/git or npn/npm), the same verb with
/// another ending, or a known pair.
pub(super) fn is_grammar_change(heard: &str, term: &str) -> bool {
    let (h, t) = (heard.to_lowercase(), term.to_lowercase());
    let stem = |w: &str| {
        VERB_ENDINGS
            .iter()
            .find_map(|e| w.strip_suffix(e).filter(|s| !s.is_empty()))
            .unwrap_or(w)
            .to_string()
    };
    let short = |w: &str| letters(w).chars().count() < 4;
    ((short(&h) || short(&t)) && crate::lexicon::is_common(&h) && crate::lexicon::is_common(&t))
        || stem(&h) == stem(&t)
        || GRAMMAR_PAIRS
            .iter()
            .any(|&(a, b)| (h == a && t == b) || (h == b && t == a))
}

fn has_meaning_word(s: &str) -> bool {
    s.split_whitespace()
        .any(|w| MEANING_WORDS.contains(&w) || crate::adaptive::FR_COMMON_NAMES.contains(&w))
}

/// Whether `text` holds `word` as a whole word; both already lowercased.
pub(crate) fn contains_word(text: &str, word: &str) -> bool {
    !word.is_empty()
        && text.match_indices(word).any(|(i, _)| {
            let before = text[..i].chars().next_back();
            let after = text[i + word.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

/// Restarts the 30 days of every active word the user said: its term or one
/// of its heard forms, as a whole word in `spoken` (the raw transcription).
/// Counts one use of each term written in `kept`, the pasted text (Wispr
/// `frequencyUsed`, E78). Pending words still need a second correction.
/// `true` when a word changed.
pub(crate) fn mark_used(m: &mut Memory, spoken: &str, kept: &str, now: i64) -> bool {
    let text = unify(spoken).to_lowercase();
    let kept = unify(kept).to_lowercase();
    let mut changed = false;
    for w in m.words.iter_mut().filter(|w| w.active) {
        let said = std::iter::once(&w.term)
            .chain(&w.heard)
            .any(|f| contains_word(&text, &unify(f).to_lowercase()));
        if said {
            w.last_seen = now;
            changed = true;
        }
        if contains_word(&kept, &unify(&w.term).to_lowercase()) {
            w.used += 1;
            changed = true;
        }
    }
    changed
}

/// Learning without a correction, from a dictation the user kept. Signal A
/// (N10): the rewrite swapped one word for a term on screen ("clause" →
/// "Claude"). Signal B (N11, Wispr `app_context`): a term on screen is in
/// the text. Both need the term in what the user kept; B leaves out a single
/// everyday word, the screen's noise ("Feux").
pub(crate) fn context_candidates(
    raw: &str,
    rewritten: &str,
    kept: &str,
    screen: &[String],
) -> Vec<Candidate> {
    let kept = unify(kept).to_lowercase();
    let in_kept = |t: &str| contains_word(&kept, &unify(t).to_lowercase());
    // No screen term in the kept text: nothing to learn, no alignment to run.
    if !screen.iter().any(|t| in_kept(t)) {
        return Vec::new();
    }
    let on_screen = |t: &str| screen.iter().any(|s| same_term(s, t));
    let (a, b): (Vec<&str>, Vec<&str>) = (
        raw.split_whitespace().collect(),
        rewritten.split_whitespace().collect(),
    );
    let tags = align(&a, &b);
    let unchanged = |k: Option<usize>| {
        k.and_then(|k| tags.get(k))
            .is_none_or(|t| matches!(t.0, Tag::Same | Tag::Case))
    };
    let mut out: Vec<Candidate> = Vec::new();
    for (k, t) in tags.iter().enumerate() {
        let (Tag::Sub, Some(i), Some(j)) = *t else {
            continue;
        };
        let (heard, term) = (trim(a[i]), trim(b[j]));
        if unchanged(k.checked_sub(1))
            && unchanged(Some(k + 1))
            && !heard.is_empty()
            && on_screen(&term)
            && in_kept(&term)
            && !out.iter().any(|c| same_term(&c.term, &term))
        {
            out.push(Candidate {
                term,
                heard,
                kind: WordKind::Term,
            });
        }
    }
    for t in screen {
        let noise = !t.contains(' ') && crate::lexicon::is_common(t);
        if !noise && in_kept(t) && !out.iter().any(|c| same_term(&c.term, t)) {
            out.push(Candidate {
                term: t.clone(),
                heard: String::new(),
                kind: WordKind::Term,
            });
        }
    }
    out
}

/// A written form without the sentence's punctuation around it: ".md." at
/// a sentence end is ".md".
fn as_written(w: &str) -> String {
    let w = w
        .trim_start_matches(['(', '"', '«', '“'])
        .trim_end_matches([',', ';', ':', '!', '?', ')', '"', '»', '”']);
    let w = match w.strip_suffix('.') {
        Some(rest) if rest.chars().any(char::is_alphanumeric) => rest,
        _ => w,
    };
    w.to_string()
}

/// Rule 12: several spoken words written as one form that opens with a dot,
/// a slash or an underscore (".md", "/help", "_id"). A single word ("slash"
/// → "/") is only added by hand (rule 13); a name with a dot or a digit
/// inside ("Node.js", "GPT-4") stays a name, for Whisper too.
fn is_formula(said: &str, written: &str) -> bool {
    said.contains(' ')
        && said
            .chars()
            .all(|c| c.is_alphabetic() || c == ' ' || c == '\'')
        && !written.contains(' ')
        && written.starts_with(['.', '/', '_'])
}

/// The confirmed formulas said in `transcription`, longest first: what is
/// written locally when no rewrite ran (rule 13).
pub fn spoken_forms(words: &[Learned], transcription: &str) -> Vec<(String, String)> {
    let mut forms: Vec<(String, String)> = words
        .iter()
        .filter(|w| {
            w.active
                && !w.trial
                && w.kind == WordKind::Spoken
                && (w.count >= 2 || w.source == Source::Manual)
        })
        .flat_map(|w| w.heard.iter().map(|h| (h.clone(), w.term.clone())))
        .filter(|(said, _)| says(transcription, said))
        .collect();
    forms.sort_by_key(|(said, _)| std::cmp::Reverse(said.chars().count()));
    forms
}

/// Writes each formula said in `text`, in whole words and whatever the case.
pub fn apply_spoken(text: &str, forms: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (said, written) in forms {
        if let Some(re) = said_regex(said) {
            out = re.replace_all(&out, regex::NoExpand(written)).into_owned();
        }
    }
    out
}

/// A formula said as whole words, whatever the case and spacing: the one
/// rule for hinting it and for writing it ("mon_point MD" is not it).
fn said_regex(said: &str) -> Option<regex::Regex> {
    let words: Vec<String> = said.split_whitespace().map(regex::escape).collect();
    (!words.is_empty())
        .then(|| regex::Regex::new(&format!(r"(?i)\b{}\b", words.join(r"\s+"))).ok())
        .flatten()
}

/// `text` says the formula `said`.
pub(crate) fn says(text: &str, said: &str) -> bool {
    said_regex(said).is_some_and(|re| re.is_match(text))
}

/// No rewrite ran: the confirmed formulas, then the learned names, written
/// locally. A written formula is no word for the names to rewrite
/// ("/corvanti" stays when "corvanti" is a name's heard form): each is held
/// as a private-use mark meanwhile.
pub(crate) fn written_locally(words: &[Learned], text: &str) -> String {
    let forms = spoken_forms(words, text);
    // No word character in a mark: no learned form can reach into it.
    let mark = |i: usize| format!("\u{E001}{}\u{E001}", "\u{E000}".repeat(i + 1));
    let marked: Vec<(String, String)> = forms
        .iter()
        .enumerate()
        .map(|(i, (said, _))| (said.clone(), mark(i)))
        .collect();
    let mut out = replace_heard(&apply_spoken(text, &marked), words);
    for (i, (_, written)) in forms.iter().enumerate() {
        out = out.replace(&mark(i), written);
    }
    out
}

/// What the validator gets of context words: the terms alone, never a
/// dictated word (signal A's heard form stays here).
pub(crate) fn judged_alone(cands: &[Candidate]) -> Vec<Candidate> {
    cands
        .iter()
        .map(|c| Candidate {
            heard: String::new(),
            ..c.clone()
        })
        .collect()
}

/// N11: a context word is noted as pending; seen in a second kept
/// dictation, it goes to the validator (returned). A word already known
/// (the user's, learned, or in use) or refused is left alone.
pub(crate) fn note_context(m: &mut Memory, cands: &[Candidate], now: i64) -> Vec<Candidate> {
    let mut ask = Vec::new();
    for c in cands {
        let pair = (c.heard.to_lowercase(), c.term.to_lowercase());
        if m.refused.contains(&pair) || m.context_refused.contains(&pair.1) {
            continue;
        }
        match m.words.iter_mut().find(|w| same_term(&w.term, &c.term)) {
            Some(w) if w.source == Source::AppContext && !w.active => {
                w.count += 1;
                w.last_seen = now;
                if !c.heard.is_empty() {
                    add_heard(w, c.heard.clone());
                }
                // Five a dictation at most; the others wait for the next one.
                if w.count >= 2 && ask.len() < CONTEXT_ASKED {
                    ask.push(c.clone());
                }
            }
            Some(_) => {}
            None => m.words.push(Learned {
                term: c.term.clone(),
                heard: (!c.heard.is_empty())
                    .then(|| c.heard.clone())
                    .into_iter()
                    .collect(),
                count: 1,
                last_seen: now,
                kind: WordKind::Term,
                active: false,
                used: 0,
                source: Source::AppContext,
                apps: Vec::new(),
                trial: false,
                kept_count: 0,
            }),
        }
    }
    ask
}

const CONTEXT_ASKED: usize = 5;

/// The validator's answer on context words (`None`: no answer, asked again
/// next time). Accepted: usable, on trial (N14). Refused: forgotten and
/// never asked again.
pub(crate) fn record_context(m: &mut Memory, sent: &[Candidate], accepted: Option<&[Candidate]>) {
    let Some(accepted) = accepted else {
        return;
    };
    for c in sent {
        let pending = |w: &Learned| {
            w.source == Source::AppContext && !w.active && same_term(&w.term, &c.term)
        };
        if accepted.iter().any(|a| same_term(&a.term, &c.term)) {
            if let Some(w) = m.words.iter_mut().find(|w| pending(w)) {
                w.active = true;
                w.trial = true;
                // A heard word far from the term was a swap (auth.py →
                // billing.py), not a mishearing: never a hint.
                let term = w.term.clone();
                w.heard
                    .retain(|h| h.contains(' ') || !crate::clef::far(h, &term));
            }
        } else {
            m.words.retain(|w| !pending(w));
            let term = c.term.to_lowercase();
            if !m.context_refused.contains(&term) {
                m.context_refused.push(term);
            }
        }
    }
}

/// N14: one dictation the user kept, with each word on trial it holds
/// intact; three confirm the word. `true` when a word changed.
pub(crate) fn note_kept(m: &mut Memory, kept: &str) -> bool {
    let kept = unify(kept).to_lowercase();
    let mut changed = false;
    for w in m.words.iter_mut().filter(|w| w.trial) {
        if contains_word(&kept, &unify(&w.term).to_lowercase()) {
            w.kept_count += 1;
            w.trial = w.kept_count < KEPT_TO_CONFIRM;
            changed = true;
        }
    }
    changed
}

const KEPT_TO_CONFIRM: u32 = 3;

/// After a dictation: keeps the learned words the user said for 30 more
/// days and counts the ones the pasted text holds. `spoken` is the raw
/// transcription: a word the rewrite writes on its own must not keep itself
/// alive.
pub fn touch_used(app: &AppHandle, spoken: &str, kept: &str) {
    with_memory(app, |m| {
        if mark_used(m, spoken, kept, chrono::Utc::now().timestamp()) {
            let _ = save(app, m);
        }
    });
}

/// Rule 3 (M3): a pair of two everyday words ("modes" → "mods"). Its kind
/// comes from the candidate (`looks_like_term`: a capital past the sentence
/// start, a digit…), since the lexicon also holds first names.
pub(crate) fn both_common(c: &Candidate) -> bool {
    let common = |s: &str| s.split_whitespace().all(crate::lexicon::is_common);
    c.kind == WordKind::Misheard && common(&c.heard) && common(&c.term)
}

pub(super) fn same_term(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What just became usable, as announced to the user and undone exactly by
/// the notification's Undo: a new word, a new heard form of a known word, or
/// a style rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LearnedNews {
    Word { term: String, heard: String },
    Form { term: String, heard: String },
    Rule { id: u64, rule: String },
}

impl LearnedNews {
    /// The text shown on the pill and in the notification.
    pub fn label(&self) -> &str {
        match self {
            Self::Word { term, .. } | Self::Form { term, .. } => term,
            Self::Rule { rule, .. } => rule,
        }
    }
}

/// Records a sighting; the news when the word becomes usable or a usable
/// word gains a form. A misheard word is pending until seen twice.
pub(crate) fn record_word(m: &mut Memory, c: &Candidate, now: i64) -> Option<LearnedNews> {
    record_word_as(m, c, c.kind == WordKind::Term, now)
}

/// [`record_word`] with the activation decided apart from the kind: an
/// accepted pair of two common words is usable, yet stays a hint.
pub(crate) fn record_word_as(
    m: &mut Memory,
    c: &Candidate,
    usable: bool,
    now: i64,
) -> Option<LearnedNews> {
    match m.words.iter_mut().find(|l| same_term(&l.term, &c.term)) {
        // Learning never turns the user's formula into a word, nor the
        // reverse: their kind is theirs.
        Some(l) if l.source == Source::Manual && l.kind != c.kind && l.kind == WordKind::Spoken => {
            None
        }
        Some(l) => {
            // A context word the user now corrects: its sightings were no
            // corrections, the count starts here and its unchecked forms go.
            if l.source == Source::AppContext && !l.active {
                l.source = Source::UserEdits;
                l.count = 0;
                l.heard.clear();
            }
            l.count += 1;
            l.last_seen = now;
            // N14: the user's own correction confirms a word on trial.
            l.trial = false;
            if c.kind == WordKind::Term {
                l.kind = WordKind::Term;
            }
            let new_form = add_heard(l, c.heard.clone());
            let activated = !l.active && (usable || l.count >= 2);
            l.active |= activated;
            if activated {
                Some(LearnedNews::Word {
                    term: l.term.clone(),
                    heard: c.heard.clone(),
                })
            } else {
                (l.active && new_form).then(|| LearnedNews::Form {
                    term: l.term.clone(),
                    heard: c.heard.clone(),
                })
            }
        }
        None => {
            let active = usable;
            m.words.push(Learned {
                term: c.term.clone(),
                heard: vec![c.heard.clone()],
                count: 1,
                last_seen: now,
                kind: c.kind,
                active,
                used: 0,
                source: Source::UserEdits,
                apps: Vec::new(),
                trial: false,
                kept_count: 0,
            });
            active.then(|| LearnedNews::Word {
                term: c.term.clone(),
                heard: c.heard.clone(),
            })
        }
    }
}

/// Undoes one heard form: [`drop_forms`] for a single news (tests' shorthand).
#[cfg(test)]
pub(crate) fn drop_form(m: &mut Memory, term: &str, heard: &str, activated: bool) {
    let (term, heard) = (term.to_string(), heard.to_string());
    let news = if activated {
        LearnedNews::Word { term, heard }
    } else {
        LearnedNews::Form { term, heard }
    };
    drop_forms(m, &[news]);
}

/// The notification's Undo: the forms one announcement brought, refused from
/// now on; a word left with none goes. One correction comes off each word,
/// however many forms it brought. A word this made usable (a new word) is
/// pending again unless still confirmed twice; a new form of a word in use
/// leaves it usable.
pub(crate) fn drop_forms(m: &mut Memory, news: &[LearnedNews]) {
    let mut done: Vec<&str> = Vec::new();
    for n in news {
        let (LearnedNews::Word { term, heard } | LearnedNews::Form { term, heard }) = n else {
            continue;
        };
        refuse(m, heard, term);
        let first = !done.iter().any(|t| same_term(t, term));
        done.push(term);
        let activated = matches!(n, LearnedNews::Word { .. });
        for w in m.words.iter_mut().filter(|w| same_term(&w.term, term)) {
            let had = w.heard.len();
            w.heard.retain(|h| !same_term(h, heard));
            // Undone twice: the second time removes nothing, counts nothing.
            if first && w.heard.len() < had {
                w.count = w.count.saturating_sub(1);
            }
            if activated && w.source != Source::Manual {
                w.active = w.count >= 2;
            }
        }
    }
    m.words
        .retain(|w| !w.heard.is_empty() || w.source != Source::UserEdits);
}

/// Deletes a word (the Undo of a new word, or the list's delete); its pairs are
/// refused so the same correction doesn't learn it back.
pub(crate) fn forget_word(m: &mut Memory, term: &str) {
    let heard: Vec<String> = m
        .words
        .iter()
        .filter(|w| w.term == term)
        .flat_map(|w| w.heard.clone())
        .collect();
    for h in heard {
        refuse(m, &h, term);
    }
    m.words.retain(|w| w.term != term);
}

fn refuse(m: &mut Memory, heard: &str, term: &str) {
    let pair = (heard.to_lowercase(), term.to_lowercase());
    if !m.refused.contains(&pair) {
        m.refused.push(pair);
    }
}

/// Why a word the user adds is not kept.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", content = "word", rename_all = "snake_case")]
pub enum AddError {
    Empty,
    TooLong,
    TooManyForms,
    /// A learned pair already goes the other way (W33).
    Contradicts(String),
    /// A formula ("said → written") needs what is said.
    NoForm,
    /// `;`, `|` or `=>`: the word list's separators.
    Separator,
    /// The word list could not be written: nothing changed.
    NotSaved,
}

/// [`add_manual`], kept only once `save` succeeds; a refused word writes nothing.
pub(crate) fn add_saved(
    m: &mut Memory,
    term: &str,
    heard: &[String],
    kind: WordKind,
    now: i64,
    save: impl FnOnce(&mut Memory) -> Result<(), String>,
) -> Result<(), AddError> {
    let before = m.clone();
    add_manual(m, term, heard, kind, now)?;
    save(m).map_err(|_| {
        *m = before;
        AddError::NotSaved
    })
}

/// 50 characters a field, 10 heard forms a word (W8).
const MANUAL_CHARS: usize = 50;
const MANUAL_FORMS: usize = 10;

/// The word that a pair `heard → term` would undo: a word spelled `heard`
/// that is heard as `term`.
pub(crate) fn contradicts(words: &[Learned], heard: &str, term: &str) -> Option<String> {
    words
        .iter()
        .find(|w| same_term(&w.term, heard) && w.heard.iter().any(|h| same_term(h, term)))
        .map(|w| w.term.clone())
}

/// Adds a word of the user's, with the forms it is heard as; one already
/// learned becomes theirs and keeps its forms.
pub(crate) fn add_manual(
    m: &mut Memory,
    term: &str,
    heard: &[String],
    kind: WordKind,
    now: i64,
) -> Result<(), AddError> {
    let term = term.trim();
    let heard: Vec<&str> = heard
        .iter()
        .map(|h| h.trim())
        .filter(|h| !h.is_empty() && !same_term(h, term))
        .collect();
    if term.is_empty() {
        return Err(AddError::Empty);
    }
    if std::iter::once(term)
        .chain(heard.iter().copied())
        .any(|f| f.chars().count() > MANUAL_CHARS)
    {
        return Err(AddError::TooLong);
    }
    let known: &[String] = m
        .words
        .iter()
        .find(|w| same_term(&w.term, term))
        .map_or(&[], |w| &w.heard);
    let mut forms: Vec<&str> = known.iter().map(String::as_str).collect();
    for h in &heard {
        if !forms.iter().any(|f| same_term(f, h)) {
            forms.push(h);
        }
    }
    if forms.len() > MANUAL_FORMS {
        return Err(AddError::TooManyForms);
    }
    if kind == WordKind::Spoken && forms.is_empty() {
        return Err(AddError::NoForm);
    }
    if let Some(w) = heard.iter().find_map(|h| contradicts(&m.words, h, term)) {
        return Err(AddError::Contradicts(w));
    }
    // Forms learned before and not confirmed yet keep waiting: the user's
    // forms then wait with them rather than confirm them.
    let pending_forms = m
        .words
        .iter()
        .any(|w| same_term(&w.term, term) && !w.heard.is_empty() && w.count + w.used < 2);
    let i = match m.words.iter().position(|w| same_term(&w.term, term)) {
        Some(i) => i,
        None => {
            m.words.push(Learned {
                term: term.to_string(),
                heard: Vec::new(),
                count: 1,
                last_seen: now,
                kind: WordKind::Term,
                active: true,
                used: 0,
                source: Source::Manual,
                apps: Vec::new(),
                trial: false,
                kept_count: 0,
            });
            m.words.len() - 1
        }
    };
    let w = &mut m.words[i];
    w.source = Source::Manual;
    w.kind = kind;
    w.active = true;
    let mut given = false;
    for h in heard {
        if !w.heard.iter().any(|x| same_term(x, h)) {
            w.heard.push(h.to_string());
            given = true;
        }
    }
    // A form the user gives is confirmed: it replaces without waiting. Forms
    // learned before keep needing their second correction.
    if given && !pending_forms {
        w.count = w.count.max(2);
    }
    Ok(())
}

/// The forms the user gives that are everyday words ("modes"): worth a
/// warning, since such a word is also said for itself.
pub(crate) fn common_forms(heard: &[String]) -> Vec<String> {
    heard
        .iter()
        .filter(|h| !h.trim().contains(' ') && crate::lexicon::is_common(h.trim()))
        .cloned()
        .collect()
}

/// When a pending word is forgotten (30 days unseen); `None` for a word in
/// use or the user's.
pub(crate) fn expires_at(w: &Learned) -> Option<i64> {
    (!w.active && w.source != Source::Manual)
        .then_some(w.last_seen + super::store::PENDING_DAYS * 86_400)
}

/// The word list as text, one word a line: `term ; heard | heard`, and
/// `said | said => written` for a formula. The user's words and the learned
/// ones in use.
pub(crate) fn format_word_list(words: &[Learned]) -> String {
    let mut out = String::new();
    for w in words.iter().filter(|w| {
        (w.source == Source::Manual || (w.active && !w.trial && w.kind != WordKind::Misheard))
            && !has_separator(
                &std::iter::once(w.term.as_str())
                    .chain(w.heard.iter().map(String::as_str))
                    .collect::<Vec<_>>(),
            )
    }) {
        let forms = w.heard.join(" | ");
        let line = match (w.kind, forms.is_empty()) {
            (WordKind::Spoken, _) => format!("{forms} => {}", w.term),
            (_, true) => w.term.clone(),
            (_, false) => format!("{} ; {forms}", w.term),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A word list's lines (`format_word_list`): each word with its forms and
/// kind, and how many lines could not be read. Blank lines and `#` notes
/// are skipped.
pub(crate) fn parse_word_list(text: &str) -> (Vec<(String, Vec<String>, WordKind)>, usize) {
    let forms = |s: &str| -> Vec<String> {
        s.split('|')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(String::from)
            .collect()
    };
    let (mut lines, mut bad) = (Vec::new(), 0);
    for line in text.lines().map(str::trim) {
        // A note: "#" then a space; "#tag" is a word.
        if line.is_empty() || line == "#" || line.starts_with("# ") {
            continue;
        }
        // One separator kind, once: anything else is ambiguous.
        let arrows = line.matches("=>").count();
        let semis = line.matches(';').count();
        let parsed = match (arrows, semis) {
            (1, 0) => line
                .split_once("=>")
                .map(|(said, written)| (written.trim().to_string(), forms(said), WordKind::Spoken))
                .filter(|(w, _, _)| !w.contains('|')),
            (0, 0 | 1) => {
                let (term, heard) = line.split_once(';').unwrap_or((line, ""));
                Some((term.trim().to_string(), forms(heard), WordKind::Term))
                    .filter(|(t, _, _)| !t.contains('|'))
            }
            _ => None,
        };
        match parsed {
            Some((term, heard, kind))
                if !term.is_empty() && (kind == WordKind::Term || !heard.is_empty()) =>
            {
                lines.push((term, heard, kind));
            }
            _ => bad += 1,
        }
    }
    (lines, bad)
}

/// A word the user corrects in a past dictation (N9): the correction it
/// makes, judged like one made in the field, and the corrected text. `None`
/// when `heard` is not a whole word of `text` or nothing would be learned.
pub(crate) fn history_correction(
    text: &str,
    heard: &str,
    term: &str,
) -> Option<(Candidate, String)> {
    let (heard, term) = (heard.trim(), term.trim());
    // Past the judged length, a dictation is not sent (as in the field).
    if heard.is_empty() || term.is_empty() || heard == term {
        return None;
    }
    let re = regex::Regex::new(&format!(r"\b{}\b", regex::escape(heard))).ok()?;
    let found = re.find(text)?;
    let fixed = format!("{}{term}{}", &text[..found.start()], &text[found.end()..]);
    // Both versions within the judged length, as in the field.
    if !super::text::worth_judging(text, &fixed) {
        return None;
    }
    let c = local_candidates(text, &fixed)
        .into_iter()
        .find_map(|l| match l {
            Local::Candidate(c) => Some(c),
            Local::Guarded(_) => None,
        })?;
    Some((c, fixed))
}

/// The custom words follow a word of the user's: a word is in the list, a
/// formula never (Whisper and the fuzzy pass would get ".md"). `true` when
/// the list changed.
pub(crate) fn mirror(custom: &mut Vec<String>, term: &str, kind: WordKind) -> bool {
    if kind == WordKind::Spoken {
        return unlist(custom, term);
    }
    if custom.iter().any(|w| same_term(w, term)) {
        return false;
    }
    custom.push(term.trim().to_string());
    true
}

/// A file's lines that are text, and how many are not (one bad byte spoils
/// its line, not the file).
pub(crate) fn readable_lines(bytes: &[u8]) -> (String, usize) {
    let (mut text, mut bad) = (String::new(), 0);
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        match std::str::from_utf8(line) {
            Ok(l) => {
                text.push_str(l.trim_end_matches('\r'));
                text.push('\n');
            }
            Err(_) => bad += 1,
        }
    }
    (text, bad)
}

/// Takes a deleted word of the user's off the custom words list. `true` when
/// the list changed.
pub(crate) fn unlist(custom: &mut Vec<String>, term: &str) -> bool {
    let before = custom.len();
    custom.retain(|w| !same_term(w, term));
    custom.len() != before
}

/// The word list's separators (`;`, `|`, `=>`) in a word or a form: such a
/// word is not added from the page or an import, and not exported.
pub(crate) fn has_separator(words: &[&str]) -> bool {
    words
        .iter()
        .any(|f| f.contains([';', '|']) || f.contains("=>"))
}

/// Mirrors the custom words list (`settings.custom_words`, what transcription
/// and the rewrite read) into memory, where their heard forms live: a listed
/// word becomes the user's, an unlisted one of theirs is forgotten. `true`
/// when memory changed.
pub(crate) fn sync_manual(m: &mut Memory, terms: &[String], now: i64) -> bool {
    let before = m.words.clone();
    let gone: Vec<String> = m
        .words
        .iter()
        // A formula of the user's is no custom word: the list never holds it.
        .filter(|w| {
            w.source == Source::Manual
                && w.kind != WordKind::Spoken
                && !terms.iter().any(|t| same_term(t, &w.term))
        })
        .map(|w| w.term.clone())
        .collect();
    for term in gone {
        forget_word(m, &term);
    }
    for term in terms {
        let known = m
            .words
            .iter()
            .any(|w| w.source == Source::Manual && same_term(&w.term, term));
        if !known {
            // A listed word that doesn't fit (too long) stays a custom word only.
            let _ = add_manual(m, term, &[], WordKind::Term, now);
        }
    }
    m.words != before
}

// ---------------------------------------------------------------- memory

/// Spec §6 rule 5, §9.4: when no rewrite ran, a confirmed name replaces its
/// heard forms, as whole words, case-insensitively.
/// Only forms that can't be a real word are replaced ("cloud" is left to the
/// rewrite's context check).
pub(crate) fn replace_heard(text: &str, words: &[Learned]) -> String {
    let mut out = text.to_string();
    for w in words
        .iter()
        .filter(|w| w.active && !w.trial && w.kind == WordKind::Term && w.count + w.used >= 2)
    {
        for h in w.heard.iter().filter(|h| no_real_word(h)) {
            // `\b` does not consume the separator: "RandyFlow RandyFlow" both match.
            let re = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(h)));
            if let Ok(re) = re {
                out = re.replace_all(&out, regex::NoExpand(&w.term)).into_owned();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
