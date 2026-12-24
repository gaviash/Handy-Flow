//! Which names of the project a dictation says (plan 10, part D). Speech
//! glues, splits and misspells them, so letters are compared without spaces.
//! Only what is announced ("le fichier…", "la branche…") or said with its
//! extension counts: ordinary words never become a file name.

use super::index::{key, Index, Kind, Name};
use std::time::{Duration, Instant};

/// A name of the project and the words of the dictation that said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub name: String,
    pub said: String,
}

/// A word announcing a file, or a branch.
fn announces(word: &str) -> Option<Kind> {
    match word {
        "fichier" | "fichiers" | "file" | "files" | "composant" | "component" | "module"
        | "script" => Some(Kind::File),
        "branche" | "branch" => Some(Kind::Branch),
        _ => None,
    }
}

/// "Un fichier Excel", "une nouvelle branche": none of the project's.
const NOT_ONE_WE_KNOW: &[&str] = &["un", "une", "des", "a", "an", "nouveau", "nouvelle", "new"];

/// "Le module de paiement": what follows describes, it doesn't name.
const NOT_A_NAME: &[&str] = &[
    "de", "du", "des", "la", "le", "les", "qui", "que", "pour", "est", "of", "the", "for", "that",
    "is",
];

/// Separators said aloud: part of a name, not of its letters.
const SPOKEN_SEPARATORS: &[&str] = &["point", "dot", "slash", "tiret", "underscore"];

/// Words a name may be cut into.
const NAME_WORDS: usize = 6;

struct Word<'a> {
    text: &'a str,
    key: String,
    start: usize,
    end: usize,
    /// What separates it from the word before.
    gap: &'a str,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let (mut last_end, mut start) = (0, None);
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push(Word {
                    text: &text[s..i],
                    key: key(&text[s..i]).into_iter().collect(),
                    start: s,
                    end: i,
                    gap: &text[last_end..s],
                });
                (last_end, start) = (i, None);
            }
            _ => {}
        }
    }
    words
}

impl Word<'_> {
    /// A sentence or a part of one ends before this word.
    fn opens(&self) -> bool {
        self.gap.contains(['.', '!', '?', ',', ';', ':', '\n'])
            && self.gap.contains(char::is_whitespace)
    }

    fn separates(&self) -> bool {
        SPOKEN_SEPARATORS.contains(&self.key.as_str())
    }
}

/// How far the closest name of `ix` is from words `from..to`, and that name
/// when it is alone at this distance. At most one letter in five differs.
fn closest<'a>(
    ix: &'a Index,
    words: &[Word],
    fits: impl Fn(&Name) -> bool,
) -> Option<(usize, Option<&'a Name>)> {
    let said: Vec<char> = words
        .iter()
        .filter(|w| !w.separates())
        .flat_map(|w| w.key.chars())
        .collect();
    let mut best: Option<(usize, Option<&Name>)> = None;
    for name in ix.names.iter().filter(|n| fits(n)) {
        let allowed = said.len().max(name.stem.len()) / 5;
        let allowed = best.map_or(allowed, |(d, _)| d.min(allowed));
        if said.len().abs_diff(name.stem.len()) > allowed {
            continue;
        }
        let distance = strsim::generic_levenshtein(&said, &name.stem);
        if distance <= allowed {
            let twin = best.is_some_and(|(d, _)| d == distance);
            best = Some((distance, (!twin).then_some(name)));
        }
    }
    best
}

/// Words `from..to`, how far the closest name is, and that name.
type Span<'a> = (usize, usize, usize, Option<&'a Name>);

/// The project's names said in `transcription`, in the order they were said;
/// none when looking takes longer than `budget` (some 2 ms per look at worst,
/// with twenty thousand names much alike): the rewrite waits for this.
pub fn heard<'a>(ix: &'a Index, transcription: &str, budget: Duration) -> Vec<Heard> {
    let started = Instant::now();
    let words = words(transcription);
    let mut found: Vec<Span<'a>> = Vec::new();
    let mut keep = |spans: Vec<Span<'a>>| {
        // The closest, then the longest; never over words already taken.
        let best = spans
            .into_iter()
            .min_by_key(|(from, to, distance, _)| (*distance, usize::MAX - (to - from)));
        if let Some(b) = best {
            if !found.iter().any(|f| b.0 < f.1 && f.0 < b.1) {
                found.push(b);
            }
        }
    };
    let is_extension = |key: &str| {
        crate::context::CODE_EXTENSIONS.contains(&key)
            || ix
                .names
                .iter()
                .any(|n| n.extension.iter().copied().eq(key.chars()))
    };
    // Said with its extension: `actions.rs`, "actions point rs".
    for e in 1..words.len() {
        let dotted = words[e].gap == ".";
        let spoken = e >= 2
            && ["point", "dot"].contains(&words[e - 1].key.as_str())
            && !words[e - 1].opens()
            && !words[e].opens();
        if !(dotted || spoken) || !is_extension(&words[e].key) {
            continue;
        }
        let to = if dotted { e } else { e - 1 };
        let extension: Vec<char> = words[e].key.chars().collect();
        let mut spans = Vec::new();
        for from in (to.saturating_sub(NAME_WORDS)..to).rev() {
            if started.elapsed() > budget {
                return Vec::new();
            }
            if !words[from].separates() {
                let name = closest(ix, &words[from..to], |n| n.extension == extension);
                spans.extend(name.map(|(d, n)| (from, e + 1, d, n)));
            }
            if words[from].opens() {
                break;
            }
        }
        keep(spans);
    }
    // Announced: "le fichier asr context", "la branche fix lesson retries".
    for cue in 0..words.len() {
        let Some(kind) = announces(&words[cue].key) else {
            continue;
        };
        let from = cue + 1;
        let before = cue.checked_sub(1).map_or("", |i| words[i].key.as_str());
        // French "la file" is a queue.
        let queue = words[cue].key == "file" && ["la", "une", "cette", "en"].contains(&before);
        let unknown = queue || NOT_ONE_WE_KNOW.contains(&before);
        let named = words.get(from).is_some_and(|w| {
            // "La file d'attente".
            w.key.chars().count() > 1
                && !w.opens()
                && !w.separates()
                && !NOT_A_NAME.contains(&w.key.as_str())
        });
        if unknown || !named {
            continue;
        }
        // Another extension than the project's was said: another file.
        let extended = |i: usize| {
            kind == Kind::File
                && words.get(i).is_some_and(|w| {
                    let spoken = ["point", "dot"].contains(&w.key.as_str())
                        && words
                            .get(i + 1)
                            .is_some_and(|e| !e.opens() && is_extension(&e.key));
                    w.gap == "." || spoken
                })
        };
        let mut spans = Vec::new();
        for to in from + 1..=words.len().min(from + NAME_WORDS) {
            if words[to - 1].opens() || extended(to - 1) {
                break;
            }
            if extended(to) || words[to - 1].separates() {
                continue;
            }
            if started.elapsed() > budget {
                return Vec::new();
            }
            // "Le fichier audio": one everyday word says nothing, and keeps
            // "audio a…" from being the closest.
            let ordinary = || to == from + 1 && crate::lexicon::is_common(words[from].text);
            let name = closest(ix, &words[from..to], |n| n.kind == kind);
            spans.extend(name.map(|(d, n)| (from, to, d, n.filter(|_| !ordinary()))));
        }
        keep(spans);
    }
    found.sort_by_key(|f| f.0);
    let mut out: Vec<Heard> = Vec::new();
    for (from, to, _, name) in found {
        let said = &transcription[words[from].start..words[to - 1].end];
        // Two names as close: neither. Already right: nothing to say.
        let Some(name) = name.filter(|n| n.text != said) else {
            continue;
        };
        if !out.iter().any(|h| h.name == name.text) {
            out.push(Heard {
                name: name.text.clone(),
                said: said.to_string(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn index(files: &[&str], branches: &[&str]) -> Index {
        let branches = branches.iter().map(|b| Name::new(b, Kind::Branch));
        let files = files.iter().map(|f| Name::new(f, Kind::File));
        Index {
            names: branches.chain(files).collect(),
            slow: false,
        }
    }

    /// Names shaped like a real project's, with traps.
    fn project() -> Index {
        index(
            &[
                "asr_context.rs",
                "tsconfig.json",
                "invoice_service.py",
                "UserSessionStore.ts",
                "docker-compose.yaml",
                "ContextPage.tsx",
                "réunion_budget.md",
                "kelmorine-parser.ts",
                "claude-code.md",
                "attente_unique.rs",
                "CLAUDE.md",
                "cours_kubernetes.md",
                "test.rs",
                "audio.rs",
                "text.rs",
                "attente.rs",
                "paiement.rs",
                "actions.rs",
                "settings.rs",
                "excel.rs",
            ],
            &["main", "feat/payment-gateway", "fix/lesson-retries"],
        )
    }

    fn check(text: &str, expected: &[(&str, &str)]) {
        let got = heard(&project(), text, LONG);
        let got: Vec<(&str, &str)> = got
            .iter()
            .map(|h| (h.name.as_str(), h.said.as_str()))
            .collect();
        assert_eq!(got, expected, "{text}");
    }

    #[test]
    fn announced_names_are_found() {
        // Forms two local models wrote for synthetic speech (plan 10, B).
        for (text, name, said) in [
            (
                "Ouvre le fichier asr context.",
                "asr_context.rs",
                "asr context",
            ),
            (
                "Le fichier asr contexte est long.",
                "asr_context.rs",
                "asr contexte",
            ),
            (
                "Ouvre le fichier ASRCanText et regarde.",
                "asr_context.rs",
                "ASRCanText",
            ),
            (
                "Open the file ASRContext and check.",
                "asr_context.rs",
                "ASRContext",
            ),
            ("Corrige le fichier TSConfig.", "tsconfig.json", "TSConfig"),
            (
                "Corrige le fichier ts config.",
                "tsconfig.json",
                "ts config",
            ),
            (
                "Passe sur la branche fixLessonRetry tries.",
                "fix/lesson-retries",
                "fixLessonRetry tries",
            ),
            (
                "Passe sur la branche fixe lesson retrize.",
                "fix/lesson-retries",
                "fixe lesson retrize",
            ),
            (
                "Va sur la branche Fit Payment Gateway.",
                "feat/payment-gateway",
                "Fit Payment Gateway",
            ),
            (
                "La branche feat slash payment tiret gateway.",
                "feat/payment-gateway",
                "feat slash payment tiret gateway",
            ),
            (
                "Renomme le composant Cantext page.",
                "ContextPage.tsx",
                "Cantext page",
            ),
            (
                "Le script Kelmorin Parse plante.",
                "kelmorine-parser.ts",
                "Kelmorin Parse",
            ),
            (
                "Ouvre le fichier Claude Code.",
                "claude-code.md",
                "Claude Code",
            ),
        ] {
            check(text, &[(name, said)]);
        }
    }

    #[test]
    fn a_said_extension_is_enough() {
        for (text, name, said) in [
            (
                "Dans invoiceservice.py, ajoute un test.",
                "invoice_service.py",
                "invoiceservice.py",
            ),
            ("Ouvre actions point rs.", "actions.rs", "actions point rs"),
            ("Ouvre Actions.rs.", "actions.rs", "Actions.rs"),
            (
                "Regarde Docker compose.yaml.",
                "docker-compose.yaml",
                "Docker compose.yaml",
            ),
            (
                "Lis réunion budget point md.",
                "réunion_budget.md",
                "réunion budget point md",
            ),
            (
                "Le fichier reunion budget.md est là.",
                "réunion_budget.md",
                "reunion budget.md",
            ),
        ] {
            check(text, &[(name, said)]);
        }
        // Another extension is another file.
        check("Regarde docker compose point yml.", &[]);
        check("Le fichier asr context.py.", &[]);
        check("Le fichier asr context point py.", &[]);
        // An everyday word for the lexicon, an extension here.
        check("Le fichier asr context point md.", &[]);
        // "Point" said as punctuation.
        check(
            "Ouvre le fichier asr context point",
            &[("asr_context.rs", "asr context")],
        );
    }

    #[test]
    fn several_names_in_one_dictation() {
        check(
            "Dans le fichier asr context, sur la branche fix lesson retries.",
            &[
                ("asr_context.rs", "asr context"),
                ("fix/lesson-retries", "fix lesson retries"),
            ],
        );
        check(
            "Le fichier asr context, puis encore le fichier asr contexte.",
            &[("asr_context.rs", "asr context")],
        );
    }

    #[test]
    fn a_cue_only_gives_its_kind() {
        let ix = index(&["lesson_retries.rs"], &["lesson-retries"]);
        let names =
            |t: &str| -> Vec<String> { heard(&ix, t, LONG).into_iter().map(|h| h.name).collect() };
        assert_eq!(names("la branche lesson retries"), ["lesson-retries"]);
        assert_eq!(names("le fichier lesson retries"), ["lesson_retries.rs"]);
    }

    #[test]
    fn ordinary_words_are_left_alone() {
        for text in [
            "Lance le test et dis-moi si la page d'accueil marche.",
            "C'est un fichier audio.",
            "Le fichier audio est trop long.",
            "Le fichier audio a disparu.",
            "Je regarde les actions. Point RS.",
            "Ouvre le fichier, asr context, puis le reste.",
            "Le fichier asr, context et le reste.",
            "Ouvre le fichier texte.",
            "Crée un fichier Excel.",
            "Je prépare un cours Kubernetes.",
            "Regarde les actions et les settings.",
            "Demande à Claude Code de relire.",
            "Regarde asr context.",
            "La file d'attente est pleine.",
            "La file attente unique énerve tout le monde.",
            "Le module de paiement est lent.",
            "Merge dans la branche main.",
            "Crée une nouvelle branche fix lesson retry.",
            "Le fichier. Asr context.",
            "Le fichier est prêt, on peut y aller.",
            "",
        ] {
            check(text, &[]);
        }
    }

    #[test]
    fn a_name_already_right_gives_nothing() {
        for text in [
            "Ouvre asr_context.rs.",
            "Le fichier asr_context.rs est long.",
            "Passe sur la branche fix/lesson-retries.",
        ] {
            check(text, &[]);
        }
    }

    #[test]
    fn twins_give_nothing() {
        let ix = index(&["asr_context.rs", "asr_context.md"], &[]);
        assert_eq!(heard(&ix, "ouvre le fichier asr context", LONG), []);
        assert_eq!(heard(&ix, "ouvre asr context point md", LONG).len(), 1);
    }

    #[test]
    fn out_of_time_gives_nothing() {
        let files: Vec<String> = (0..20_000).map(|i| format!("zorblax_{i}.rs")).collect();
        let ix = index(&files.iter().map(String::as_str).collect::<Vec<_>>(), &[]);
        let text = "alors le fichier zorblax 12 ne marche pas ".repeat(200);
        let started = Instant::now();
        assert_eq!(heard(&ix, &text, Duration::ZERO), []);
        // The rest is one look at the names, unoptimized.
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }
}
