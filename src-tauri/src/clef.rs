//! Plan 4, task 8: a decision model (Cloudflare Clef) as the learning
//! validator. One question per candidate, answered with probabilities: no
//! text to parse. The thresholds and guards come from the bench of 01/12
//! (`docs/plans/termines/SUIVI-DETAILLE.md`, « Plan 4 : banc `clef-omni` »).

use crate::learning::Candidate;
use crate::validator::Decision;
use serde_json::{json, Value};

/// What the candidate is: a user's correction, or a word read on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Correction,
    Screen,
}

/// Corrections: learned at once from here, pending from `PENDING`.
const ACTIVE: f64 = 0.82;
const PENDING: f64 = 0.5;
/// Screen words: one threshold, no waiting (an accepted word goes on trial).
const SCREEN: f64 = 0.60;
/// Beyond this a swap is another word, not a mishearing.
const FAR: f64 = 0.6;

// The bench's wording, copied from `bench-clef-omni/variants.py` (variant
// `c8` for corrections, `s6` for the screen) and its request shape from
// `fam.py`: the thresholds only hold for this exact form.
const CORRECTION: &str = "A user corrected a dictated French text by hand. 'heard' is what the speech recognizer wrote, 'term' is the user's correction. What is 'term', given what was heard? Two different ordinary words or names that do not sound alike are a change of meaning: 'common'.";
const CORRECTION_KINDS: [(&str, &str); 4] = [
    (
        "name",
        "A proper name or another spelling of one: person, place, product, company, app.",
    ),
    (
        "technical",
        "A technical term: tool, file name, extension, command, acronym, code identifier, spoken symbol.",
    ),
    ("english", "An English word or jargon kept as is in a French text."),
    (
        "common",
        "A common French word, or a fix of grammar, agreement, accent, synonym, style, or a change of meaning.",
    ),
];
/// Signal B (`SCREEN_V5R` + `CRIT_SCREEN_V5`): accept or refuse.
const SCREEN_TERM: &str = "A word was read on the user's screen and kept in the text they dictated. Should the speech recognizer learn it? Accept a proper name (person, place, product, company, app, service, brand: also when it is an English word) or a technical term (tool, library, file name, command, acronym, code identifier). Refuse a common word and a menu, button or window label, in French or English, even with a capital letter.";
const SCREEN_TERM_KINDS: [(&str, &str); 2] = [
    (
        "accept",
        "Learn it: a name, brand, app or a technical term.",
    ),
    (
        "refuse",
        "Do not learn: a common word or an interface label.",
    ),
];
/// Signal A (`SCREEN_V4R` + `A_V4` + `SCREEN_KINDS`).
const SCREEN_SWAP: &str = "A word was read on the user's screen and kept in the French text they dictated. What is it? A capital letter alone does not make a name: menu and button labels are 'common'. Here the speech recognizer wrote 'heard' and the rewrite replaced it with this screen word: when 'heard' does not sound like it, the answer is 'swap'. Letters spelled out, or words run together, can sound like an acronym, a file name or a code identifier.";
const SCREEN_KINDS: [(&str, &str); 4] = [
    (
        "name",
        "A proper name: person, place, product, company, app, service or brand, even when it is also an English word.",
    ),
    (
        "technical",
        "A technical term: tool, library, file name, command, acronym, code identifier.",
    ),
    (
        "common",
        "A common word in any language, or a menu, button or window label (Copy, Paste, Quit).",
    ),
    (
        "swap",
        "The rewrite put a different word or name in place of what was heard: it does not sound like it.",
    ),
];
/// The question's name in the bench's requests. The bench always said the
/// text is French (`text_language` and the correction rule): so does Handy.
const Q: &str = "v";

/// A provider error without the body it quotes, which may echo the state.
pub fn status_line(e: &str) -> &str {
    e.split_once(':').map_or(e, |(head, _)| head).trim()
}

/// The model's run endpoint, next to the OpenAI-compatible base
/// (Cloudflare: `…/ai/v1` → `…/ai/run/<model>`).
pub fn run_url(base_url: &str, model: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}/run/{model}")
}

fn kinds(list: &[(&str, &str)]) -> Value {
    list.iter()
        .map(|(k, d)| (k.to_string(), json!(d)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// One question about one candidate, shaped as the bench asked it.
pub fn request(model: &str, ask: Ask, c: &Candidate, inserted: &str, kept: &str) -> Value {
    let name = model.rsplit('/').next().unwrap_or(model);
    let (state, rule, kinds_asked): (Value, &str, &[(&str, &str)]) = match ask {
        Ask::Correction => (
            json!({"text_language": "French", "heard": c.heard, "term": c.term, "pasted": inserted, "kept": kept}),
            CORRECTION,
            &CORRECTION_KINDS,
        ),
        Ask::Screen if c.heard.is_empty() => {
            (json!({"term": c.term}), SCREEN_TERM, &SCREEN_TERM_KINDS)
        }
        Ask::Screen => (
            json!({"heard": c.heard, "term": c.term}),
            SCREEN_SWAP,
            &SCREEN_KINDS,
        ),
    };
    let question = json!({"type": "choice", "instructions": rule, "criteria": kinds(kinds_asked)});
    json!({"model": name, "state": state, "questions": {Q: question}})
}

/// A file's name without the extension both share (`auth.py`, `billing.py`).
fn stems<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    match (a.rsplit_once('.'), b.rsplit_once('.')) {
        (Some((x, e)), Some((y, f)))
            if e.eq_ignore_ascii_case(f) && !x.is_empty() && !y.is_empty() =>
        {
            (x, y)
        }
        _ => (a, b),
    }
}

/// A heard form too far from its term to be a mishearing: never kept as a
/// hint (`1.c` stays apart from `1.json`).
pub fn far(a: &str, b: &str) -> bool {
    let (a, b) = stems(a, b);
    crate::learning::distance(&a.to_lowercase(), &b.to_lowercase()) > FAR
}

/// A word as the bench's guard compares it (`fam.py`, `k`): lower case,
/// without any file extension, letters and digits only.
fn key(w: &str) -> String {
    let stem = match w.rsplit_once('.') {
        Some((x, _)) if w.chars().skip(1).any(|ch| ch == '.') => x,
        _ => w,
    };
    // Lower case before filtering, on the whole stem (a final Σ is ς).
    let stem = stem.to_lowercase();
    stem.chars().filter(|ch| ch.is_alphanumeric()).collect()
}

/// The bench's guard: one word swapped for one far from it.
fn swapped(c: &Candidate) -> bool {
    !c.heard.is_empty()
        && !c.heard.contains(' ')
        && !c.term.contains(' ')
        && crate::learning::distance(&key(&c.heard), &key(&c.term)) > FAR
}

/// The decision on one candidate from the model's reply; `None` when the
/// reply holds no readable answer.
pub fn verdict(ask: Ask, c: &Candidate, reply: &Value) -> Option<Decision> {
    let answer = &reply.get("result").unwrap_or(reply).get("answers")?[Q];
    let unit = |v: &Value| v.as_f64().filter(|p| (0.0..=1.0).contains(p));
    // Every option asked must come back: a partial map is no answer.
    let sum = |asked: &[(&str, &str)], learned: &[&str]| -> Option<f64> {
        let p = answer.get("probabilities")?.as_object()?;
        let mut sum = 0.0;
        for (k, _) in asked {
            let v = unit(p.get(*k)?)?;
            if learned.contains(k) {
                sum += v;
            }
        }
        Some(sum)
    };
    let refused = Decision::Rejected("refused");
    Some(match ask {
        Ask::Correction => {
            let p = sum(&CORRECTION_KINDS, &["name", "technical", "english"])?;
            // Pierre → Paul: another name, not a mishearing, waits for a second fix.
            let capital = c.heard.chars().next().is_some_and(char::is_uppercase);
            if p >= ACTIVE && !(capital && swapped(c)) {
                Decision::Active
            } else if p >= PENDING {
                Decision::Pending
            } else {
                refused
            }
        }
        Ask::Screen if c.heard.is_empty() => {
            if sum(&SCREEN_TERM_KINDS, &["accept"])? >= SCREEN {
                Decision::Active
            } else {
                refused
            }
        }
        Ask::Screen => {
            let p = sum(&SCREEN_KINDS, &["name", "technical"])?;
            if p >= SCREEN && !swapped(c) {
                Decision::Active
            } else {
                refused
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::{Candidate, WordKind};
    use crate::validator::Decision;
    use serde_json::json;

    fn cand(heard: &str, term: &str) -> Candidate {
        Candidate {
            heard: heard.into(),
            term: term.into(),
            kind: WordKind::Term,
        }
    }

    fn choice(p: serde_json::Value) -> serde_json::Value {
        json!({"result": {"answers": {"v": {"type": "choice", "probabilities": p}}}})
    }

    #[test]
    fn the_run_url_comes_from_the_openai_base() {
        assert_eq!(
            run_url(
                "https://api.cloudflare.com/client/v4/accounts/abc/ai/v1/",
                "@cf/cloudflare/clef-omni"
            ),
            "https://api.cloudflare.com/client/v4/accounts/abc/ai/run/@cf/cloudflare/clef-omni"
        );
        assert_eq!(
            run_url("http://localhost:8080", "amos-small"),
            "http://localhost:8080/run/amos-small"
        );
    }

    #[test]
    fn a_correction_is_one_classification_with_the_text_language() {
        let body = request(
            "@cf/cloudflare/clef-omni",
            Ask::Correction,
            &cand("Quen", "Qwen"),
            "lance Quen",
            "lance Qwen",
        );
        assert_eq!(body["model"], "clef-omni");
        assert_eq!(body["state"]["text_language"], "French");
        assert_eq!(body["state"]["heard"], "Quen");
        assert_eq!(body["state"]["term"], "Qwen");
        assert_eq!(body["state"]["pasted"], "lance Quen");
        assert_eq!(body["state"]["kept"], "lance Qwen");
        let q = &body["questions"]["v"];
        assert_eq!(q["type"], "choice");
        let mut kinds: Vec<&String> = q["criteria"].as_object().unwrap().keys().collect();
        kinds.sort();
        assert_eq!(kinds, ["common", "english", "name", "technical"]);
        assert_eq!(body["questions"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn a_screen_term_alone_is_a_yes_no_question_and_a_swap_a_classification() {
        let b = request(
            "@cf/cloudflare/clef-omni",
            Ask::Screen,
            &cand("", "Codex"),
            "",
            "",
        );
        assert_eq!(b["questions"]["v"]["type"], "choice");
        let mut kinds: Vec<&String> = b["questions"]["v"]["criteria"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        kinds.sort();
        assert_eq!(kinds, ["accept", "refuse"]);
        // The screen state is the term alone, as in the bench: no language.
        assert_eq!(b["state"], json!({"term": "Codex"}));
        let a = request(
            "@cf/cloudflare/clef-omni",
            Ask::Screen,
            &cand("Conex", "Codex"),
            "",
            "",
        );
        let q = &a["questions"]["v"];
        assert_eq!(q["type"], "choice");
        let mut kinds: Vec<&String> = q["criteria"].as_object().unwrap().keys().collect();
        kinds.sort();
        assert_eq!(kinds, ["common", "name", "swap", "technical"]);
        assert_eq!(a["state"], json!({"heard": "Conex", "term": "Codex"}));
    }

    #[test]
    fn a_corrected_word_is_active_from_0_82_and_waits_from_0_5() {
        let c = cand("Quen", "Qwen");
        let p = |name: f64, technical: f64, english: f64| {
            let common = 1.0 - name - technical - english;
            choice(
                json!({"name": name, "technical": technical, "english": english, "common": common}),
            )
        };
        assert_eq!(
            verdict(Ask::Correction, &c, &p(0.5, 0.2, 0.15)),
            Some(Decision::Active)
        );
        assert_eq!(
            verdict(Ask::Correction, &c, &p(0.6, 0.1, 0.1)),
            Some(Decision::Pending)
        );
        assert_eq!(
            verdict(Ask::Correction, &c, &p(0.2, 0.1, 0.1)),
            Some(Decision::Rejected("refused"))
        );
    }

    #[test]
    fn a_capitalised_word_swapped_for_a_far_one_never_activates_at_once() {
        let sure = choice(json!({"name": 0.99, "technical": 0.0, "english": 0.0, "common": 0.01}));
        assert_eq!(
            verdict(Ask::Correction, &cand("Pierre", "Paul"), &sure),
            Some(Decision::Pending)
        );
        assert_eq!(
            verdict(Ask::Correction, &cand("Paris", "Lyon"), &sure),
            Some(Decision::Pending)
        );
        // Close spelling, or a lower-case heard form: as the model says.
        assert_eq!(
            verdict(Ask::Correction, &cand("Jordan", "Jordane"), &sure),
            Some(Decision::Active)
        );
        assert_eq!(
            verdict(Ask::Correction, &cand("de me", "dummy"), &sure),
            Some(Decision::Active)
        );
    }

    #[test]
    fn a_screen_word_is_kept_from_0_60() {
        let noul = |p: f64| choice(json!({"accept": p, "refuse": 1.0 - p}));
        let c = cand("", "Codex");
        assert_eq!(
            verdict(Ask::Screen, &c, &noul(0.61)),
            Some(Decision::Active)
        );
        assert_eq!(
            verdict(Ask::Screen, &c, &noul(0.59)),
            Some(Decision::Rejected("refused"))
        );
        let swap = |name: f64, swap: f64| {
            choice(
                json!({"name": name, "technical": 0.0, "common": 1.0 - name - swap, "swap": swap}),
            )
        };
        let a = cand("Clause", "Claude");
        assert_eq!(
            verdict(Ask::Screen, &a, &swap(0.7, 0.1)),
            Some(Decision::Active)
        );
        assert_eq!(
            verdict(Ask::Screen, &a, &swap(0.3, 0.6)),
            Some(Decision::Rejected("refused"))
        );
    }

    #[test]
    fn a_far_swap_from_the_screen_is_refused_whatever_the_model_says() {
        let sure = choice(json!({"name": 0.0, "technical": 0.99, "common": 0.01, "swap": 0.0}));
        // The shared extension doesn't make two files close.
        assert_eq!(
            verdict(Ask::Screen, &cand("auth.py", "billing.py"), &sure),
            Some(Decision::Rejected("refused"))
        );
        assert_eq!(
            verdict(Ask::Screen, &cand("Conex", "Codex"), &sure),
            Some(Decision::Active)
        );
        // Several heard words for one term (N8) are the model's call.
        assert_eq!(
            verdict(Ask::Screen, &cand("de me", "dummy"), &sure),
            Some(Decision::Active)
        );
    }

    #[test]
    fn an_unreadable_answer_is_no_verdict() {
        let c = cand("Quen", "Qwen");
        assert_eq!(verdict(Ask::Correction, &c, &json!({"result": {}})), None);
        assert_eq!(
            verdict(
                Ask::Correction,
                &c,
                &json!({"answers": {"v": {"accept": 0.9}}})
            ),
            None
        );
        assert_eq!(
            verdict(
                Ask::Screen,
                &cand("", "Codex"),
                &choice(json!({"accept": "x", "refuse": 0.1}))
            ),
            None
        );
        // An empty or partial map, or a value out of range, is not a refusal.
        assert_eq!(verdict(Ask::Correction, &c, &choice(json!({}))), None);
        let partial = choice(json!({"name": 0.9}));
        assert_eq!(
            verdict(Ask::Screen, &cand("Conex", "Codex"), &partial),
            None
        );
        let wild = choice(json!({"name": 1.5, "technical": 0.0, "english": 0.0, "common": 0.0}));
        assert_eq!(verdict(Ask::Correction, &c, &wild), None);
        let noul = choice(json!({"accept": 1.2, "refuse": 0.0}));
        assert_eq!(verdict(Ask::Screen, &cand("", "Codex"), &noul), None);
    }

    #[test]
    fn a_provider_error_is_logged_by_its_status_alone() {
        let e = r#"API request failed with status 400 Bad Request: {"errors":[{"message":"bad state: lance Quen"}]}"#;
        assert_eq!(
            status_line(e),
            "API request failed with status 400 Bad Request"
        );
        assert!(!status_line("HTTP request failed: lance Quen").contains("Quen"));
    }

    #[test]
    fn the_guard_compares_words_as_the_bench_did() {
        // Any extension is set aside, and only letters and digits count.
        assert!(!swapped(&cand("auth.py", "auth.ts")));
        assert!(swapped(&cand("auth.py", "billing.py")));
        assert!(!swapped(&cand("Next.js", "NextJS")));
        // Lower case on the whole word, as Python does (final sigma).
        assert!(!swapped(&cand("ΦΩΣ.json", "πως.json")));
        let sure = choice(json!({"name": 0.99, "technical": 0.0, "english": 0.0, "common": 0.01}));
        // A term of several words is never a swap: as the model says.
        assert_eq!(
            verdict(Ask::Correction, &cand("Paris", "Saint Malo"), &sure),
            Some(Decision::Active)
        );
    }

    #[test]
    fn a_heard_form_with_another_extension_stays_far() {
        // The hint filter keeps telling two files apart (1.c is not 1.json).
        assert!(far("1.c", "1.json"));
        assert!(far("auth.py", "billing.py"));
        assert!(!far("Conex", "Codex"));
    }
}
