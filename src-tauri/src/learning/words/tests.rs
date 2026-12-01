use super::*;
use crate::learning::test_support::word;
use crate::learning::text::{locate, region, Located};
use crate::learning::verdicts::{memory_guard, screen_candidate};
use std::time::{Duration, Instant};

#[test]
fn short_technical_terms_are_not_grammar() {
    assert!(!is_grammar_change("guite", "git"));
    assert!(!is_grammar_change("NPN", "npm"));
    // Both common short words: still grammar.
    assert!(is_grammar_change("et", "est"));
    assert!(is_grammar_change("ces", "ses"));
}

#[test]
fn a_known_word_corrected_again_is_applied_without_the_rewrite() {
    let mut m = Memory::default();
    let c = super::candidates("Merci Bérénisse, à demain.", "Merci Bérénice, à demain.");
    let mut term = c[0].clone();
    term.kind = WordKind::Term;
    record_word(&mut m, &term, 0);
    assert_eq!(replace_heard("Bérénisse", &m.words), "Bérénisse");
    // Corrected again: memory knows it, but it is one more confirmation.
    assert!(screen_candidate(&mut m, term, "", 1).is_err());
    assert_eq!(replace_heard("Bérénisse", &m.words), "Bérénice");
}

#[test]
fn undoing_an_activation_keeps_the_forms_learned_before() {
    let c = |heard: &str| Candidate {
        term: "Bérénice".into(),
        heard: heard.into(),
        kind: WordKind::Misheard,
    };
    let mut m = Memory::default();
    assert_eq!(record_word(&mut m, &c("Bérénisse"), 0), None);
    // The second correction activates the word: its news names that form.
    let news = record_word(&mut m, &c("Bérénise"), 1);
    let Some(LearnedNews::Word { term, heard }) = news else {
        panic!("{news:?}");
    };
    // The Undo drops this pair only, and the word is pending again.
    drop_form(&mut m, &term, &heard, true);
    assert_eq!(m.words[0].heard, vec!["Bérénisse"]);
    assert!(!m.words[0].active);
}

#[test]
fn undoing_a_new_word_refuses_its_pairs() {
    let mut m = Memory::default();
    let c = super::candidates("Merci Jeff, à demain.", "Merci Jev, à demain.");
    record_word(&mut m, &c[0], 0);
    forget_word(&mut m, "Jev");
    assert!(m.words.is_empty());
    assert_eq!(memory_guard(&m, &c[0]), Some("undone"));
}

#[test]
fn entries_say_where_they_come_from() {
    let mut m = Memory::default();
    record_word(
        &mut m,
        &super::candidates("Merci Jeff.", "Merci Jev.")[0],
        0,
    );
    assert_eq!(m.words[0].source, Source::UserEdits);
    // Older memory has no source: the user's edits.
    let l: Learned =
        serde_json::from_str(r#"{"term":"Qwen","heard":"Quen","count":1,"last_seen":0}"#).unwrap();
    assert_eq!(l.source, Source::UserEdits);
}

#[test]
fn tracks_the_dictation_with_wispr_anchors() {
    // Notepad: a space joined after the pasted text used to cut the region
    // at the first space of the field.
    let pasted = "Concernant le benchmark, est-il meilleur entre Gemma et Quen ?";
    let field = format!("{pasted} ");
    let Located::Found(b, a) = locate(&field, pasted, "", "") else {
        panic!("not found")
    };
    assert_eq!(region(&field, &b, &a), Some(pasted));
    let fixed = "Concernant le benchmark, est-il meilleur entre Gemma et Qwen ? ";
    let r = region(fixed, &b, &a).unwrap();
    assert_eq!(
        candidates(pasted, r.trim()),
        vec![("Qwen".into(), "Quen".into())]
    );
    // Text typed outside the dictation ends the tracking.
    assert_eq!(region("Bonjour, autre chose", "Bonjour, ", " Merci"), None);
    // A placeholder read at release doesn't matter: the field is searched.
    assert_eq!(
        locate("Salut Quinn.", "Salut Quinn.", "Écrire…", ""),
        Located::Found(String::new(), String::new())
    );
    // Two copies: the one between the anchors read at release.
    assert_eq!(
        locate("ok. ok. ok.", "ok.", "ok. ", " ok."),
        Located::Found("ok. ".into(), " ok.".into())
    );
}

#[test]
fn learns_the_users_vs_code_corrections() {
    assert_eq!(
        candidates(
            "Tu regarderas, j'ai écrit Gma, GPT, OSS, etc.",
            "Tu regarderas, j'ai écrit Gemma, GPT, OSS, etc."
        ),
        vec![("Gemma".into(), "Gma".into())]
    );
    // A lowercase correction of a name the ASR capitalized.
    assert_eq!(
        candidates(
            "Alors au final, Coen est meilleur que GPT OSS ou pas ?",
            "Alors au final, qwen est meilleur que GPT OSS ou pas ?"
        ),
        vec![("qwen".into(), "Coen".into())]
    );
    // One heard word split in two.
    assert_eq!(
        candidates(
            "Est-ce que GPTOC c'est mieux ou c'est GEMA le meilleur ?",
            "Est-ce que GPT OSS c'est mieux ou c'est gemma le meilleur ?"
        ),
        vec![
            ("GPT OSS".into(), "GPTOC".into()),
            ("gemma".into(), "GEMA".into())
        ]
    );
    // Two neighbouring fixes in a list stay two terms.
    assert_eq!(
        candidates(
            "Donc, au niveau du benchmark, entre Quen, GEMA et GPT OSS, c'est quoi le meilleur ?",
            "donc, au niveau du benchmark, entre Qwen, gemma et GPT OSS, c'est quoi le meilleur ?"
        ),
        vec![
            ("Qwen".into(), "Quen".into()),
            ("gemma".into(), "GEMA".into())
        ]
    );
    // Still nothing for a lowercase fix of a common word, or a sentence start.
    assert!(candidates("Je mange une pome ce soir.", "Je mange une pomme ce soir.").is_empty());
    assert!(candidates("Rapport prêt pour demain.", "Rappel prêt pour demain.").is_empty());
}

#[test]
fn learns_names_and_terms_a01_to_a06() {
    assert_eq!(
        candidates(
            "Nous installons Corvanti ce soir.",
            "Nous installons Quorvantis ce soir."
        ),
        vec![("Quorvantis".into(), "Corvanti".into())]
    );
    assert_eq!(
        candidates(
            "Je travaille avec Kazimierz Bignowski sur le projet.",
            "Je travaille avec Kasimir Zbignowski sur le projet."
        ),
        vec![("Kasimir Zbignowski".into(), "Kazimierz Bignowski".into())]
    );
    assert_eq!(
        candidates(
            "Le dossier est suivi par Aurélie Kenen.",
            "Le dossier est suivi par Aurélie Quennehen."
        ),
        vec![("Quennehen".into(), "Kenen".into())]
    );
    assert!(candidates("Je pars à Paris demain.", "Je pars à PARIS demain.").is_empty()); // A04
    assert!(candidates(
        "Nous devons absolument terminer le rapport avant la réunion de jeudi prochain avec Paul.",
        "Merci de m'envoyer les chiffres dès que possible, on en reparle ensemble."
    )
    .is_empty()); // A05
    assert!(candidates("Rien ne change ici.", "Rien ne change ici.").is_empty());
    // A06
}

#[test]
fn rejects_meaning_grammar_and_truncation() {
    assert!(candidates("La réunion est mardi matin.", "La réunion est jeudi matin.").is_empty()); // L04
    assert!(candidates("Le projet avance bien.", "Le projets avance bien.").is_empty()); // L05
    assert!(candidates(
        "Quelle heure est-il maintenant ?",
        "Kelmorine heure est-il maintenant ?"
    )
    .is_empty()); // L07
    assert!(candidates("Salut Maximilien, ça va ?", "Salut Max, ça va ?").is_empty()); // S42
    assert!(candidates("Projet avance bien.", "Projets avance bien.").is_empty());
    assert!(candidates("Merci Jean. Projet validé.", "Merci Jean. Projets validé.").is_empty());
    assert_eq!(
        candidates(
            "on migre la base postgéré demain",
            "on migre la base PostgreSQL demain"
        ),
        vec![("PostgreSQL".into(), "postgéré".into())]
    ); // L03
}

/// The name/term layer as the tests above knew it: misheard common words
/// (pending until seen twice) are covered by their own tests below.
fn candidates(inserted: &str, fin: &str) -> Vec<(String, String)> {
    super::candidates(inserted, fin)
        .into_iter()
        .filter(|c| c.kind == WordKind::Term)
        .map(|c| (c.term, c.heard))
        .collect()
}

#[test]
fn a_confirmed_term_replaces_a_heard_form_that_is_no_real_word() {
    let words = [word("Handy Flow", "RandyFlow", 2, 0, WordKind::Term, true)];
    assert_eq!(
        replace_heard("Ouvre RandyFlow.", &words),
        "Ouvre Handy Flow."
    );
    assert_eq!(replace_heard("ouvre randyflow", &words), "ouvre Handy Flow");
}

#[test]
fn a_heard_form_that_is_a_real_word_is_never_replaced_blindly() {
    // Without the LLM there is no context check: "cloud", "Jeff" stay.
    let words = [
        word("Claude", "Cloud", 5, 0, WordKind::Term, true),
        word("Jev", "Jeff", 5, 0, WordKind::Term, true),
    ];
    assert_eq!(
        replace_heard("On héberge ça dans le cloud. Merci Jeff.", &words),
        "On héberge ça dans le cloud. Merci Jeff."
    );
}

#[test]
fn pending_misheard_or_once_seen_words_never_replace() {
    let words = [
        word("Handy Flow", "RandyFlow", 1, 0, WordKind::Term, true),
        word("SuperApp", "SuprApp2", 3, 0, WordKind::Misheard, true),
        word("Broker Name", "BrokerName", 3, 0, WordKind::Term, false),
    ];
    let t = "RandyFlow SuprApp2 BrokerName";
    assert_eq!(replace_heard(t, &words), t);
}

#[test]
fn only_whole_words_are_replaced() {
    let words = [word("Handy Flow", "RandyFlow", 2, 0, WordKind::Term, true)];
    assert_eq!(replace_heard("RandyFlows", &words), "RandyFlows");
}

#[test]
fn adjacent_heard_forms_are_all_replaced() {
    let words = [word("Handy Flow", "RandyFlow", 2, 0, WordKind::Term, true)];
    assert_eq!(
        replace_heard("RandyFlow RandyFlow", &words),
        "Handy Flow Handy Flow"
    );
}

const A05_PASTED: &str =
    "Nous allons organiser une réunion la semaine prochaine pour parler du budget.";
const A05_EDITED: &str =
    "Finalement on annule tout et on reprend le dossier en janvier avec une autre equipe.";

#[test]
fn golden_alignment_cases() {
    let pair = |t: &str, h: &str| vec![(t.to_string(), h.to_string())];
    assert_eq!(
        candidates(
            "Nous installons Corvanti ce soir.",
            "Nous installons Quorvantis ce soir."
        ),
        pair("Quorvantis", "Corvanti")
    ); // A01
    assert_eq!(
        candidates(
            "Le dossier est suivi par Aurélie Kenen.",
            "Le dossier est suivi par Aurélie Quennehen."
        ),
        pair("Quennehen", "Kenen")
    ); // A03
    assert!(super::candidates("Je pars à Paris demain.", "Je pars à PARIS demain.").is_empty()); // A04
    assert!(super::candidates(A05_PASTED, A05_EDITED).is_empty()); // A05
}

#[test]
fn golden_a02_a_two_word_name_is_learned_as_one_phrase() {
    // Handy keeps phrase mode on (spec §9.2.0), unlike this Wispr account.
    assert_eq!(
        candidates(
            "Je travaille avec Kazimierz Bignowski sur le projet.",
            "Je travaille avec Kasimir Zbignowski sur le projet."
        ),
        vec![(
            "Kasimir Zbignowski".to_string(),
            "Kazimierz Bignowski".to_string()
        )]
    );
}

#[test]
fn a_one_word_dictation_can_be_corrected() {
    // Internal capital: a term even at the start of the field.
    assert_eq!(
        candidates("Postgre", "PostgreSQL"),
        vec![("PostgreSQL".to_string(), "Postgre".to_string())]
    );
}

#[test]
fn typing_after_the_dictation_is_not_a_rewrite() {
    assert_eq!(
        candidates(
            "Merci Jeff.",
            "Merci Jev. Et voici une longue suite tapée ensuite au clavier"
        ),
        vec![("Jev".to_string(), "Jeff".to_string())]
    );
}

#[test]
fn a_name_may_extend_what_was_heard_but_not_truncate_it() {
    // L01 (E218): Wispr learns Jordane←Jordan. E227: a truncated name is refused.
    assert_eq!(
        candidates("Merci Jordan, à demain.", "Merci Jordane, à demain."),
        vec![("Jordane".to_string(), "Jordan".to_string())]
    );
    assert!(super::candidates("Merci Jordane, à demain.", "Merci Jordan, à demain.").is_empty());
    // A common word keeps the plural/conjugation guard (L05).
    assert!(super::candidates("Le projet avance bien.", "Le projets avance bien.").is_empty());
}

#[test]
fn grammar_changes_are_never_misheard() {
    for (a, b) in [
        ("Il et parti hier soir.", "Il est parti hier soir."),
        ("Il a pris ces affaires.", "Il a pris ses affaires."),
        ("Je vais le voir demain.", "Je vais la voir demain."),
        ("On se voit ce soir.", "On se voit se soir."),
        ("Je l'ai envoyer hier.", "Je l'ai envoyé hier."),
        ("I think their right.", "I think they're right."),
        ("It was better then that.", "It was better than that."),
    ] {
        assert!(super::candidates(a, b).is_empty(), "{a} -> {b}");
    }
    // A misheard common word of 4+ letters still counts.
    assert_eq!(
        super::candidates("ouvre le fichier conflig", "ouvre le fichier config").len(),
        1
    );
    // Accepted trade-off: words under 4 letters are no longer learned.
    assert!(super::candidates("regarde le gag du serveur", "regarde le log du serveur").is_empty());
}

#[test]
fn saying_a_heard_form_keeps_the_word() {
    let mut m = Memory::default();
    m.words.push(Learned {
        term: "Qwen".into(),
        heard: vec!["Quen".into()],
        count: 1,
        last_seen: 0,
        kind: WordKind::Term,
        active: true,
        used: 0,
        source: Default::default(),
        apps: Vec::new(),
        trial: false,
        kept_count: 0,
    });
    assert!(mark_used(&mut m, "on compare quen et gemma", "", 500));
    assert_eq!(m.words[0].last_seen, 500);
    assert!(!mark_used(&mut m, "on compare queneau", "", 900)); // not a whole word
    assert_eq!(m.words[0].last_seen, 500);
}

#[test]
fn undo_a_new_form_keeps_the_word() {
    let c = |heard: &str| Candidate {
        term: "Qwen".into(),
        heard: heard.into(),
        kind: WordKind::Term,
    };
    let mut m = Memory::default();
    let word = LearnedNews::Word {
        term: "Qwen".into(),
        heard: "Quen".into(),
    };
    assert_eq!(record_word(&mut m, &c("Quen"), 0), Some(word));
    let form = LearnedNews::Form {
        term: "Qwen".into(),
        heard: "Quinn".into(),
    };
    assert_eq!(record_word(&mut m, &c("Quinn"), 1), Some(form));
    drop_form(&mut m, "Qwen", "Quinn", false);
    assert_eq!(m.words[0].heard, vec!["Quen"]);
    drop_form(&mut m, "qwen", "quen", true);
    assert!(m.words.is_empty());
}

#[test]
fn only_a_plural_or_a_shortened_name_is_guarded_as_an_affix() {
    // A plural stays local (L05); a name is never shortened (E227).
    assert!(super::candidates("Le projet avance bien.", "Le projets avance bien.").is_empty());
    assert!(super::candidates("Merci Jordane, à demain.", "Merci Jordan, à demain.").is_empty());
    // Another shortened common word goes to the validator.
    let c = super::candidates("C'est du slope pur.", "C'est du slop pur.");
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].heard.as_str(), c[0].term.as_str()), ("slope", "slop"));
}

#[test]
fn a_short_technical_word_is_a_term_candidate() {
    // "vu" → "Vue": short, but a term for the validator, never a grammar fix.
    let c = super::candidates("on code en vu", "on code en Vue");
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].kind, WordKind::Term);
}

#[test]
fn misheard_common_word_is_learned_after_two_corrections() {
    let c = super::candidates(
        "regarde le conflig du serveur",
        "regarde le config du serveur",
    );
    assert_eq!(
        c,
        vec![Candidate {
            term: "config".into(),
            heard: "conflig".into(),
            kind: WordKind::Misheard
        }]
    );
    let mut m = Memory::default();
    assert!(record_word(&mut m, &c[0], 0).is_none());
    assert!(!m.words[0].active);
    assert!(record_word(&mut m, &c[0], 1).is_some());
    assert!(m.words[0].active);
}

#[test]
fn meaning_changes_are_never_learned() {
    assert!(super::candidates("la réunion est mardi", "la réunion est jeudi").is_empty());
    assert!(super::candidates("je dis oui merci", "je dis non merci").is_empty());
    assert!(super::candidates("on part à deux", "on part à trois").is_empty());
}

#[test]
fn a_word_fixed_twice_in_one_dictation_is_learned() {
    // "chefo" → "jevu" is far (0.8); with "jeffu" → "jevu" it is a second sighting.
    let c = super::candidates(
        "le chefo est prêt et le jeffu aussi",
        "le jevu est prêt et le jevu aussi",
    );
    assert_eq!(c.len(), 2, "{c:?}");
    let mut m = Memory::default();
    for x in &c {
        record_word(&mut m, x, 0);
    }
    assert_eq!(m.words.len(), 1);
    assert!(m.words[0].active);
    assert_eq!(m.words[0].heard, vec!["chefo", "jeffu"]);
    // Alone, "chefo" → "jevu" (0.8) goes to the validator; without one it waits.
    let alone = super::candidates("le chefo est prêt", "le jevu est prêt");
    assert_eq!(
        crate::validator::fallback(&alone[0]),
        crate::validator::Decision::Pending
    );
    // Case doesn't split a word in two.
    record_word(
        &mut m,
        &Candidate {
            term: "Jevu".into(),
            heard: "jefu".into(),
            kind: WordKind::Misheard,
        },
        1,
    );
    assert_eq!(m.words.len(), 1);
}

#[test]
fn dictating_a_learned_word_restarts_its_30_days() {
    let mut m = Memory::default();
    m.words
        .push(word("Qwen", "Quen", 1, 0, WordKind::Term, true));
    m.words
        .push(word("Node.js", "node jay s", 1, 0, WordKind::Term, true));
    m.words
        .push(word("config", "conflig", 1, 0, WordKind::Misheard, false));
    m.words
        .push(word("art", "hart", 1, 0, WordKind::Term, true));

    assert!(mark_used(
        &mut m,
        "J'utilise qwen et Node.js, le config dit partir.",
        "",
        9
    ));
    let seen = |t: &str| m.words.iter().find(|w| w.term == t).unwrap().last_seen;
    assert_eq!(seen("Qwen"), 9);
    assert_eq!(seen("Node.js"), 9);
    // Pending: dictating it proves nothing. Inside "partir": not the word.
    assert_eq!(seen("config"), 0);
    assert_eq!(seen("art"), 0);
    assert!(!mark_used(&mut m, "rien ici", "", 10));
}

#[test]
fn the_term_in_the_pasted_text_counts_one_use() {
    let mut m = Memory::default();
    m.words
        .push(word("Jev", "Jeff", 5, 0, WordKind::Term, true));
    assert!(mark_used(&mut m, "merci jeff", "Merci Jev.", 7));
    assert_eq!(m.words[0].used, 1);
}

#[test]
fn a_heard_form_alone_refreshes_but_does_not_count() {
    let mut m = Memory::default();
    m.words
        .push(word("Jev", "Jeff", 5, 0, WordKind::Term, true));
    assert!(mark_used(&mut m, "merci jeff", "Merci Jeff.", 7));
    assert_eq!((m.words[0].last_seen, m.words[0].used), (7, 0));
}

/// Plan 3, rule 16: identical ends are skipped, so a long text with one
/// word changed aligns as before, and fast.
#[test]
fn alignment_skips_identical_ends() {
    let head = "un mot ".repeat(2_500);
    let a = format!("{head}Grok est là {head}");
    let b = format!("{head}Groq est là {head}");
    let (a, b): (Vec<&str>, Vec<&str>) = (
        a.split_whitespace().collect(),
        b.split_whitespace().collect(),
    );
    let started = Instant::now();
    let tags = align(&a, &b);
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(tags.len(), a.len());
    let changed: Vec<_> = tags.iter().filter(|t| t.0 != Tag::Same).collect();
    assert_eq!(changed, vec![&(Tag::Sub, Some(5_000), Some(5_000))]);
    // A repeated word keeps the full table's choice (Codex review of task 1).
    assert_eq!(
        align(&["a"], &["a", "a"]),
        vec![(Tag::Ins, None, Some(0)), (Tag::Same, Some(0), Some(1))]
    );
    assert_eq!(
        candidates("Grok Groq", "Grok Grok Grok"),
        vec![("Grok".into(), "Groq".into())]
    );
    // Same result as the full alignment on a short text.
    assert_eq!(
        align(&["a", "Grok", "b", "a"], &["a", "Groq", "b", "c", "a"]),
        vec![
            (Tag::Same, Some(0), Some(0)),
            (Tag::Sub, Some(1), Some(1)),
            (Tag::Same, Some(2), Some(2)),
            (Tag::Ins, None, Some(3)),
            (Tag::Same, Some(3), Some(4)),
        ]
    );
}

#[test]
fn undoing_a_new_form_keeps_an_accepted_hint_usable() {
    let mut m = Memory::default();
    let hint = |heard: &str| Candidate {
        term: "mods".into(),
        heard: heard.into(),
        kind: WordKind::Misheard,
    };
    record_word_as(&mut m, &hint("modes"), true, 0);
    let news = record_word_as(&mut m, &hint("moods"), true, 1);
    assert!(matches!(news, Some(LearnedNews::Form { .. })));
    drop_form(&mut m, "mods", "moods", false);
    assert_eq!(m.words[0].heard, vec!["modes"]);
    assert!(m.words[0].active);
}

fn terms(m: &Memory) -> Vec<(&str, Vec<&str>, bool, Source)> {
    m.words
        .iter()
        .map(|w| {
            let heard = w.heard.iter().map(String::as_str).collect();
            (w.term.as_str(), heard, w.active, w.source)
        })
        .collect()
}

fn list(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn a_word_not_saved_is_not_kept() {
    let mut m = Memory::default();
    let heard = list(&["Quen"]);
    let failed = add_saved(&mut m, "Qwen", &heard, WordKind::Term, 0, |_| {
        Err("disk full".into())
    });
    assert_eq!(failed, Err(AddError::NotSaved));
    assert!(m.words.is_empty());
    assert_eq!(
        add_saved(&mut m, "Qwen", &heard, WordKind::Term, 0, |_| Ok(())),
        Ok(())
    );
    assert_eq!(m.words.len(), 1);
    // A refused word writes nothing: the user sees why it was refused.
    let refused = add_saved(&mut m, " ", &heard, WordKind::Term, 0, |_| {
        panic!("nothing to save")
    });
    assert_eq!(refused, Err(AddError::Empty));
}

#[test]
fn custom_words_become_manual_words_once() {
    let mut m = Memory::default();
    m.words
        .push(word("Qwen", "Quen", 1, 0, WordKind::Misheard, false));
    assert!(sync_manual(&mut m, &list(&["Gavriel", "Qwen"]), 5));
    assert_eq!(
        terms(&m),
        vec![
            ("Qwen", vec!["Quen"], true, Source::Manual),
            ("Gavriel", vec![], true, Source::Manual),
        ]
    );
    let before = m.words.clone();
    assert!(!sync_manual(&mut m, &list(&["Gavriel", "Qwen"]), 6));
    assert_eq!(m.words, before);
}

#[test]
fn a_word_removed_from_the_list_is_forgotten() {
    let mut m = Memory::default();
    sync_manual(&mut m, &list(&["Gavriel", "Qwen"]), 0);
    assert!(sync_manual(&mut m, &list(&["Qwen"]), 1));
    assert_eq!(terms(&m), vec![("Qwen", vec![], true, Source::Manual)]);
    // A learned word is never touched by the list.
    m.words
        .push(word("Codex", "Conex", 1, 0, WordKind::Term, true));
    sync_manual(&mut m, &list(&["Qwen"]), 2);
    assert_eq!(m.words.len(), 2);
}

#[test]
fn a_manual_word_is_never_pruned_or_renamed() {
    let mut m = Memory::default();
    sync_manual(&mut m, &list(&["Gavriel"]), 0);
    crate::learning::prune(&mut m, 400 * 86_400);
    let misheard = Candidate {
        term: "Gavriel".into(),
        heard: "Gabriel".into(),
        kind: WordKind::Misheard,
    };
    record_word(&mut m, &misheard, 1);
    assert_eq!((m.words[0].kind, m.words[0].active), (WordKind::Term, true));
    assert_eq!(m.words[0].source, Source::Manual);
    // Over the cap, the user's words stay whatever their use.
    let mut many: Vec<Learned> = (0..crate::learning::store::WORDS_MAX + 5)
        .map(|i| word(&format!("w{i}"), "x", 1, i as i64, WordKind::Term, true))
        .collect();
    many.iter_mut().for_each(|w| w.used = 9);
    m.words.extend(many);
    crate::learning::prune(&mut m, 0);
    assert!(m.words.iter().any(|w| w.term == "Gavriel"));
}

#[test]
fn a_manual_word_without_heard_form_survives() {
    let mut m = Memory::default();
    add_manual(&mut m, "Qwen", &list(&["Quen"]), WordKind::Term, 0).unwrap();
    drop_form(&mut m, "Qwen", "Quen", false);
    crate::learning::prune(&mut m, 0);
    assert_eq!(terms(&m), vec![("Qwen", vec![], true, Source::Manual)]);
}

#[test]
fn adding_a_learned_word_merges_forms() {
    let mut m = Memory::default();
    m.words
        .push(word("Qwen", "Quen", 1, 0, WordKind::Misheard, false));
    add_manual(&mut m, "qwen", &list(&["Coen", "quen"]), WordKind::Term, 1).unwrap();
    assert_eq!(
        terms(&m),
        vec![("Qwen", vec!["Quen", "Coen"], true, Source::Manual)]
    );
}

#[test]
fn a_chain_back_is_refused() {
    let mut m = Memory::default();
    m.words
        .push(word("Gavriel", "Gabriel", 1, 0, WordKind::Term, true));
    assert_eq!(
        add_manual(&mut m, "Gabriel", &list(&["Gavriel"]), WordKind::Term, 1),
        Err(AddError::Contradicts("Gavriel".into()))
    );
    assert_eq!(m.words.len(), 1);
}

#[test]
fn a_manual_word_is_checked_before_it_is_kept() {
    let mut m = Memory::default();
    assert_eq!(
        add_manual(&mut m, "  ", &[], WordKind::Term, 0),
        Err(AddError::Empty)
    );
    let long = "x".repeat(51);
    assert_eq!(
        add_manual(&mut m, &long, &[], WordKind::Term, 0),
        Err(AddError::TooLong)
    );
    assert_eq!(
        add_manual(&mut m, "Qwen", &list(&[&long]), WordKind::Term, 0),
        Err(AddError::TooLong)
    );
    let forms: Vec<String> = (0..11).map(|i| format!("q{i}")).collect();
    assert_eq!(
        add_manual(&mut m, "Qwen", &forms, WordKind::Term, 0),
        Err(AddError::TooManyForms)
    );
    assert!(m.words.is_empty());
}

#[test]
fn a_manual_form_is_replaced_without_waiting() {
    let mut m = Memory::default();
    add_manual(&mut m, "Qwen", &list(&["Kwenn"]), WordKind::Term, 0).unwrap();
    assert_eq!(replace_heard("Lance Kwenn.", &m.words), "Lance Qwen.");
}

#[test]
fn migrating_keeps_a_pending_form_unconfirmed() {
    let mut m = Memory::default();
    m.words.push(word(
        "HandyFlow",
        "RandyFlow",
        1,
        0,
        WordKind::Misheard,
        false,
    ));
    sync_manual(&mut m, &list(&["HandyFlow"]), 1);
    assert_eq!(
        replace_heard("Ouvre RandyFlow.", &m.words),
        "Ouvre RandyFlow."
    );
}

#[test]
fn deleting_a_word_matches_its_list_entry() {
    let mut custom = list(&["Gavriel", "qwen"]);
    assert!(unlist(&mut custom, "Qwen"));
    assert_eq!(custom, list(&["Gavriel"]));
    assert!(!unlist(&mut custom, "Codex"));
}

#[test]
fn undoing_a_form_keeps_later_confirmations() {
    let c = |heard: &str| Candidate {
        term: "Bérénice".into(),
        heard: heard.into(),
        kind: WordKind::Misheard,
    };
    let mut m = Memory::default();
    record_word(&mut m, &c("Bérénisse"), 0);
    record_word(&mut m, &c("Bérénise"), 1);
    record_word(&mut m, &c("Bérénisse"), 2);
    drop_form(&mut m, "Bérénice", "Bérénise", true);
    assert!(m.words[0].active);
}

#[test]
fn a_given_form_never_confirms_a_pending_one() {
    let mut m = Memory::default();
    m.words.push(word(
        "HandyFlow",
        "RandyFlow",
        1,
        0,
        WordKind::Misheard,
        false,
    ));
    add_manual(
        &mut m,
        "HandyFlow",
        &list(&["HendyFlow"]),
        WordKind::Term,
        1,
    )
    .unwrap();
    assert_eq!(
        replace_heard("Ouvre RandyFlow.", &m.words),
        "Ouvre RandyFlow."
    );
}

#[test]
fn merged_forms_are_capped_at_ten() {
    let mut m = Memory::default();
    add_manual(&mut m, "Qwen", &list(&["q0"]), WordKind::Term, 0).unwrap();
    let more: Vec<String> = (1..=10).map(|i| format!("q{i}")).collect();
    assert_eq!(
        add_manual(&mut m, "Qwen", &more, WordKind::Term, 1),
        Err(AddError::TooManyForms)
    );
    assert_eq!(m.words[0].heard, list(&["q0"]));
}

fn trial(term: &str) -> Learned {
    let mut w = word(term, "Fhoo", 1, 0, WordKind::Term, true);
    w.source = Source::AppContext;
    w.trial = true;
    w
}

#[test]
fn three_kept_dictations_confirm_a_trial_word() {
    let mut m = Memory::default();
    m.words.push(trial("Feux"));
    assert!(note_kept(&mut m, "Le Feux brille."));
    assert!(note_kept(&mut m, "Encore Feux."));
    assert!(m.words[0].trial);
    note_kept(&mut m, "feux, enfin.");
    assert!(!m.words[0].trial);
}

#[test]
fn a_pasted_then_erased_word_is_not_counted() {
    let mut m = Memory::default();
    m.words.push(trial("Feux"));
    assert!(!note_kept(&mut m, "Le feu est vert."));
    assert!(!note_kept(&mut m, "Les Feuxx."));
    assert_eq!(m.words[0].kept_count, 0);
}

#[test]
fn a_correction_confirms_a_trial_word() {
    let mut m = Memory::default();
    m.words.push(trial("Feux"));
    let c = Candidate {
        term: "Feux".into(),
        heard: "Fhoo".into(),
        kind: WordKind::Term,
    };
    record_word(&mut m, &c, 1);
    assert!(!m.words[0].trial);
}

#[test]
fn de_me_becomes_dummy() {
    let c = super::candidates(
        "Crée un fichier de me pour tester.",
        "Crée un fichier dummy pour tester.",
    );
    assert_eq!(c.len(), 1);
    assert_eq!(
        (c[0].heard.as_str(), c[0].term.as_str()),
        ("de me", "dummy")
    );
    assert_eq!(c[0].kind, WordKind::Misheard);
}

#[test]
fn a_merged_word_needs_the_validator_when_a_guard_would_stop_it() {
    use crate::learning::verdicts::record_decision;
    use crate::validator::{fallback, Decision};
    let c = super::candidates(
        "Crée un fichier de me pour tester.",
        "Crée un fichier dummy pour tester.",
    );
    assert_eq!(fallback(&c[0]), Decision::Pending);
    let mut m = Memory::default();
    for _ in 0..2 {
        assert_eq!(
            record_decision(&mut m, c[0].clone(), &Decision::Pending, 0),
            None
        );
    }
    assert!(!m.words.iter().any(|w| w.active));
    // A merge no guard ever stopped falls back as before.
    let c = super::candidates(
        "On installe pi torch ce soir.",
        "On installe pytorch ce soir.",
    );
    assert_eq!(fallback(&c[0]), Decision::Active);
}

fn screen(terms: &[&str]) -> Vec<String> {
    list(terms)
}

#[test]
fn signal_a_needs_the_screen_and_the_kept_text() {
    let (raw, rewritten) = ("demande à clause de relire", "Demande à Claude de relire.");
    let a = context_candidates(raw, rewritten, rewritten, &screen(&["Claude"]));
    assert_eq!(
        a,
        vec![Candidate {
            term: "Claude".into(),
            heard: "clause".into(),
            kind: WordKind::Term,
        }]
    );
    assert!(context_candidates(raw, rewritten, rewritten, &[]).is_empty());
    let erased = "Demande à quelqu'un de relire.";
    assert!(context_candidates(raw, rewritten, erased, &screen(&["Claude"])).is_empty());
}

#[test]
fn signal_b_takes_a_name_from_the_screen_kept_in_the_text() {
    let text = "On lance Codex Sol demain, le feux passe.";
    let b = context_candidates(text, text, text, &screen(&["Codex Sol", "Feux", "Gmail"]));
    // A single common word is noise ("Feux"); absent from the text: nothing.
    assert_eq!(
        b,
        vec![Candidate {
            term: "Codex Sol".into(),
            heard: String::new(),
            kind: WordKind::Term,
        }]
    );
}

#[test]
fn signal_b_needs_two_dictations_then_the_validator() {
    let mut m = Memory::default();
    let b = Candidate {
        term: "Codex Sol".into(),
        heard: String::new(),
        kind: WordKind::Term,
    };
    assert!(note_context(&mut m, std::slice::from_ref(&b), 0).is_empty());
    assert_eq!(
        (m.words[0].active, m.words[0].source),
        (false, Source::AppContext)
    );
    assert_eq!(
        note_context(&mut m, std::slice::from_ref(&b), 1),
        vec![b.clone()]
    );
    // A word already known, the user's or learned, is never a context word.
    let mut m = Memory::default();
    add_manual(&mut m, "Codex Sol", &[], WordKind::Term, 0).unwrap();
    assert!(note_context(&mut m, &[b], 1).is_empty());
    assert_eq!(m.words[0].source, Source::Manual);
}

#[test]
fn a_context_word_is_on_trial_once_accepted() {
    let mut m = Memory::default();
    let b = |term: &str| Candidate {
        term: term.into(),
        heard: String::new(),
        kind: WordKind::Term,
    };
    for _ in 0..2 {
        note_context(&mut m, &[b("Codex Sol"), b("Raycast")], 0);
    }
    record_context(
        &mut m,
        &[b("Codex Sol"), b("Raycast")],
        Some(&[b("Codex Sol")]),
    );
    assert_eq!(
        terms(&m),
        vec![("Codex Sol", vec![], true, Source::AppContext)]
    );
    assert!(m.words[0].trial);
    // Refused: forgotten, and never asked again.
    for _ in 0..2 {
        assert!(note_context(&mut m, &[b("Raycast")], 1).is_empty());
    }
    // No reply: nothing decided, asked again next time.
    note_context(&mut m, &[b("Linear")], 2);
    let sent = note_context(&mut m, &[b("Linear")], 3);
    record_context(&mut m, &sent, None);
    assert_eq!(note_context(&mut m, &[b("Linear")], 4), sent);
}

#[test]
fn a_far_swap_seen_before_never_becomes_a_heard_form() {
    let mut m = Memory::default();
    let c = |heard: &str| Candidate {
        term: "billing.py".into(),
        heard: heard.into(),
        kind: WordKind::Term,
    };
    // Signal A once (auth.py → billing.py), then signal B on the term alone.
    note_context(&mut m, &[c("auth.py")], 0);
    note_context(&mut m, &[c("bilin.py")], 1);
    let sent = note_context(&mut m, &[c("")], 2);
    record_context(&mut m, &sent, Some(&sent));
    assert_eq!(
        terms(&m),
        vec![("billing.py", vec!["bilin.py"], true, Source::AppContext)]
    );
}

#[test]
fn a_context_word_is_judged_without_what_was_dictated() {
    let a = Candidate {
        term: "Claude".into(),
        heard: "438271".into(),
        kind: WordKind::Term,
    };
    let sent = judged_alone(&[a]);
    assert!(!crate::validator::message("", "", &sent).contains("438271"));
    assert_eq!(sent[0].term, "Claude");
}

#[test]
fn a_context_refusal_never_blocks_a_correction() {
    let mut m = Memory::default();
    let a = Candidate {
        term: "Claude".into(),
        heard: "clause".into(),
        kind: WordKind::Term,
    };
    for _ in 0..2 {
        note_context(&mut m, std::slice::from_ref(&a), 0);
    }
    record_context(&mut m, std::slice::from_ref(&a), Some(&[]));
    assert_eq!(crate::learning::verdicts::memory_guard(&m, &a), None);
    // The term stays refused as a context word, whatever the signal.
    let b = Candidate {
        heard: String::new(),
        ..a
    };
    for _ in 0..3 {
        assert!(note_context(&mut m, std::slice::from_ref(&b), 1).is_empty());
    }
}

#[test]
fn a_correction_on_a_context_word_starts_its_own_count() {
    use crate::learning::verdicts::record_decision;
    use crate::validator::Decision;
    let mut m = Memory::default();
    let b = Candidate {
        term: "Codex Sol".into(),
        heard: String::new(),
        kind: WordKind::Term,
    };
    note_context(&mut m, &[b], 0);
    let fix = Candidate {
        term: "Codex Sol".into(),
        heard: "codex sole".into(),
        kind: WordKind::Term,
    };
    record_decision(&mut m, fix, &Decision::Pending, 1);
    assert!(!m.words[0].active);
    assert_eq!(m.words[0].source, Source::UserEdits);
}

#[test]
fn context_words_are_counted_once_and_asked_five_at_most() {
    let rewritten = "Claude et Claude relisent.";
    let a = context_candidates(
        "clause et cloze relisent",
        rewritten,
        rewritten,
        &screen(&["Claude"]),
    );
    assert_eq!(a.len(), 1);
    let mut m = Memory::default();
    let b: Vec<Candidate> = (0..7)
        .map(|i| Candidate {
            term: format!("Outil{i}"),
            heard: String::new(),
            kind: WordKind::Term,
        })
        .collect();
    note_context(&mut m, &b, 0);
    assert_eq!(note_context(&mut m, &b, 1).len(), 5);
}

#[test]
fn undoing_twice_takes_one_correction_off() {
    let mut m = Memory::default();
    let qwen = |heard: &str| Candidate {
        term: "Qwen".into(),
        heard: heard.into(),
        kind: WordKind::Term,
    };
    record_word(&mut m, &qwen("Quen"), 0);
    let news = record_word(&mut m, &qwen("Coen"), 1).unwrap();
    drop_forms(&mut m, std::slice::from_ref(&news));
    drop_forms(&mut m, &[news]);
    assert_eq!(m.words[0].count, 1);
}

fn spoken(said: &str, written: &str, count: u32) -> Learned {
    word(written, said, count, 0, WordKind::Spoken, true)
}

#[test]
fn a_spoken_formula_is_learned_from_a_correction() {
    let c = super::candidates("Crée un point MD pour la doc.", "Crée un .md pour la doc.");
    assert_eq!(
        c,
        vec![Candidate {
            term: ".md".into(),
            heard: "point MD".into(),
            kind: WordKind::Spoken,
        }]
    );
    let c = super::candidates("Tape slash help ici.", "Tape /help ici.");
    assert_eq!((c[0].term.as_str(), c[0].kind), ("/help", WordKind::Spoken));
    // A name with a digit stays a name (Whisper keeps getting it).
    let c = super::candidates("On teste GPT quatre ce soir.", "On teste GPT-4 ce soir.");
    assert_eq!(c[0].kind, WordKind::Term);
}

#[test]
fn a_one_common_word_formula_is_never_learned() {
    assert!(super::candidates("Tape slash ici.", "Tape / ici.").is_empty());
}

#[test]
fn a_confirmed_formula_is_applied_in_whole_words() {
    let words = vec![spoken("point MD", ".md", 2)];
    let apply = |t: &str| apply_spoken(t, &spoken_forms(&words, t));
    assert_eq!(apply("crée un point MD"), "crée un .md");
    assert_eq!(
        apply("Crée un Point md, puis relis."),
        "Crée un .md, puis relis."
    );
    assert_eq!(apply("c'est un point MDR"), "c'est un point MDR");
    assert_eq!(apply("un point important"), "un point important");
}

#[test]
fn an_unconfirmed_formula_is_not_applied_locally() {
    let words = vec![spoken("point MD", ".md", 1)];
    assert!(spoken_forms(&words, "crée un point MD").is_empty());
}

#[test]
fn a_formula_is_said_to_the_rewrite_and_never_to_whisper() {
    use crate::recall::{asr_terms, relevant_terms};
    let words = vec![spoken("point MD", ".md", 2)];
    assert!(asr_terms(&words).is_empty());
    assert_eq!(
        relevant_terms(&words, "crée un point MD", "", 0, 80),
        vec![r#".md (heard as "point MD")"#]
    );
    assert!(relevant_terms(&words, "bonjour", "", 0, 80).is_empty());
}

#[test]
fn an_accepted_formula_stays_a_formula() {
    use crate::learning::verdicts::record_decision;
    let mut m = Memory::default();
    let c = super::candidates("Crée un point MD.", "Crée un .md.");
    record_decision(&mut m, c[0].clone(), &crate::validator::Decision::Active, 0);
    assert_eq!(
        (m.words[0].kind, m.words[0].active),
        (WordKind::Spoken, true)
    );
}

#[test]
fn accented_names_are_replaced() {
    let mut m = Memory::default();
    add_manual(&mut m, "Élo", &list(&["Eloh"]), WordKind::Term, 0).unwrap();
    assert_eq!(replace_heard("Merci Eloh.", &m.words), "Merci Élo.");
    let fixed = crate::audio_toolkit::apply_custom_words("merci elo", &list(&["Élo"]), 0.18);
    assert_eq!(fixed, "merci Élo");
}

#[test]
fn a_name_with_a_dot_inside_stays_a_name() {
    let c = super::candidates(
        "Demain j'installe Node Jay S sur le serveur.",
        "Demain j'installe Node.js sur le serveur.",
    );
    assert_eq!(c[0].kind, WordKind::Term);
    let c = super::candidates("Tape point MD ici.", "Tape (.md) ici.");
    assert_eq!((c[0].term.as_str(), c[0].kind), (".md", WordKind::Spoken));
}

#[test]
fn a_formula_hint_needs_the_formula_itself() {
    use crate::recall::relevant_terms;
    let words = vec![
        spoken("point MD", ".md", 2),
        spoken("slash alpha bravo", "/alpha/bravo", 2),
    ];
    assert!(relevant_terms(&words, "c'est un point MDR", "", 0, 80).is_empty());
    assert_eq!(
        relevant_terms(&words, "tape slash alpha bravo", "", 0, 80),
        vec![r#"/alpha/bravo (heard as "slash alpha bravo")"#]
    );
}

#[test]
fn a_formula_needs_two_corrections_not_a_paste() {
    let mut w = spoken("point MD", ".md", 1);
    w.used = 1;
    assert!(spoken_forms(&[w], "crée un point MD").is_empty());
}

#[test]
fn a_written_formula_is_left_alone_by_learned_names() {
    let words = vec![
        spoken("slash corvanti", "/corvanti", 2),
        word("Corvantix", "corvanti", 2, 0, WordKind::Term, true),
    ];
    assert_eq!(
        written_locally(&words, "tape slash corvanti puis corvanti"),
        "tape /corvanti puis Corvantix"
    );
}

#[test]
fn an_accented_everyday_word_keeps_its_meaning() {
    let fixed = crate::audio_toolkit::apply_custom_words(
        "Le pécheur se repent.",
        &list(&["pêcheur"]),
        0.18,
    );
    assert_eq!(fixed, "Le pécheur se repent.");
}

#[test]
fn a_user_formula_is_kept_out_of_the_custom_words() {
    let mut m = Memory::default();
    add_manual(&mut m, ".md", &list(&["point MD"]), WordKind::Spoken, 0).unwrap();
    assert!(!sync_manual(&mut m, &[], 1));
    assert_eq!(
        (m.words[0].kind, m.words[0].source),
        (WordKind::Spoken, Source::Manual)
    );
    let words = m.words.clone();
    assert_eq!(written_locally(&words, "crée un point MD"), "crée un .md");
    // A formula needs what is said.
    assert_eq!(
        add_manual(&mut m, ".env", &[], WordKind::Spoken, 0),
        Err(AddError::NoForm)
    );
}

#[test]
fn everyday_forms_are_pointed_out() {
    assert_eq!(
        common_forms(&list(&["modes", "Kwenn", "point MD"])),
        list(&["modes"])
    );
}

#[test]
fn word_lists_round_trip() {
    let mut m = Memory::default();
    add_manual(&mut m, "Qwen", &list(&["Quen", "Coen"]), WordKind::Term, 0).unwrap();
    add_manual(&mut m, "Gavriel", &[], WordKind::Term, 0).unwrap();
    add_manual(&mut m, ".md", &list(&["point MD"]), WordKind::Spoken, 0).unwrap();
    let text = format_word_list(&m.words);
    assert_eq!(text, "Qwen ; Quen | Coen\nGavriel\npoint MD => .md\n");
    let (lines, bad) = parse_word_list(&text);
    assert_eq!(bad, 0);
    assert_eq!(
        lines,
        vec![
            ("Qwen".to_string(), list(&["Quen", "Coen"]), WordKind::Term),
            ("Gavriel".to_string(), vec![], WordKind::Term),
            (".md".to_string(), list(&["point MD"]), WordKind::Spoken),
        ]
    );
}

#[test]
fn bad_lines_are_counted_not_fatal() {
    let (lines, bad) = parse_word_list("Qwen ; Quen\n ; orphan\n=> .md\n\n# note\nClaude");
    assert_eq!(lines.len(), 2);
    assert_eq!(bad, 2);
}

#[test]
fn a_pending_word_says_when_it_is_forgotten() {
    let mut w = word("Qwen", "Quen", 1, 100, WordKind::Misheard, false);
    assert_eq!(expires_at(&w), Some(100 + 30 * 86_400));
    w.active = true;
    assert_eq!(expires_at(&w), None);
}

#[test]
fn a_word_corrected_in_the_history_is_a_correction() {
    let (c, fixed) = history_correction("Merci Jeff, à demain.", "Jeff", "Jev").unwrap();
    assert_eq!(fixed, "Merci Jev, à demain.");
    assert_eq!((c.heard.as_str(), c.term.as_str()), ("Jeff", "Jev"));
    assert!(history_correction("Merci Jeffrey.", "Jeff", "Jev").is_none());
    assert!(history_correction("Merci Jeff.", "Jeff", "Jeff").is_none());
}

#[test]
fn a_formula_mark_survives_a_digit_form() {
    let words = vec![
        spoken("point MD", ".md", 2),
        word("Zéro", "0", 2, 0, WordKind::Term, true),
    ];
    assert_eq!(written_locally(&words, "crée un point MD"), "crée un .md");
}

#[test]
fn an_elided_accented_word_keeps_its_meaning() {
    let fixed = crate::audio_toolkit::apply_custom_words("Prends l'été.", &list(&["l'ete"]), 0.18);
    assert_eq!(fixed, "Prends l'été.");
}

#[test]
fn a_formula_of_the_users_leaves_the_custom_words() {
    let mut custom = list(&["Qwen", ".md"]);
    assert!(mirror(&mut custom, ".md", WordKind::Spoken));
    assert_eq!(custom, list(&["Qwen"]));
    assert!(mirror(&mut custom, "Claude", WordKind::Term));
    assert!(!mirror(&mut custom, "claude", WordKind::Term));
    assert_eq!(custom, list(&["Qwen", "Claude"]));
}

#[test]
fn ambiguous_lines_are_refused() {
    let (lines, bad) =
        parse_word_list("point MD => .md => .txt\na ; b ; c\n#tag\n# note\nx | y => .z ; w");
    assert_eq!(lines, vec![("#tag".to_string(), vec![], WordKind::Term)]);
    assert_eq!(bad, 3);
    assert!(has_separator(&["a;b"]));
    assert!(has_separator(&["Qwen", "a|b"]));
    assert!(!has_separator(&["Qwen", "Quen"]));
}

#[test]
fn a_formula_glued_to_a_word_is_not_hinted() {
    let words = vec![spoken("point MD", ".md", 2)];
    assert!(crate::recall::relevant_terms(&words, "mon_point MD", "", 0, 80).is_empty());
    assert!(spoken_forms(&words, "mon_point MD").is_empty());
}

#[test]
fn an_accented_everyday_word_is_never_fuzzed() {
    let fixed = crate::audio_toolkit::apply_custom_words(
        "Les développeurs codent.",
        &list(&["Developpeurs"]),
        0.18,
    );
    assert_eq!(fixed, "Les développeurs codent.");
}

#[test]
fn learning_never_rewrites_a_users_formula() {
    use crate::learning::verdicts::record_decision;
    let mut m = Memory::default();
    add_manual(&mut m, ".md", &list(&["point MD"]), WordKind::Spoken, 0).unwrap();
    let fix = Candidate {
        term: ".md".into(),
        heard: "axme".into(),
        kind: WordKind::Term,
    };
    assert_eq!(
        record_decision(&mut m, fix, &crate::validator::Decision::Active, 1),
        None
    );
    assert_eq!(m.words[0].kind, WordKind::Spoken);
    assert_eq!(m.words[0].heard, list(&["point MD"]));
}

#[test]
fn a_context_draft_form_is_dropped_by_a_correction() {
    use crate::learning::verdicts::record_decision;
    let mut m = Memory::default();
    let a = Candidate {
        term: "Corvantis".into(),
        heard: "Kravento".into(),
        kind: WordKind::Term,
    };
    note_context(&mut m, &[a], 0);
    let fix = Candidate {
        term: "Corvantis".into(),
        heard: "Corvante".into(),
        kind: WordKind::Term,
    };
    record_decision(&mut m, fix, &crate::validator::Decision::Active, 1);
    assert_eq!(m.words[0].heard, list(&["Corvante"]));
}

#[test]
fn a_long_dictation_is_not_corrected_from_history() {
    let long = format!("Merci Jeff. {}", "mot ".repeat(2_000));
    assert!(history_correction(&long, "Jeff", "Jev").is_none());
}

#[test]
fn a_listed_word_with_a_separator_stays_visible() {
    let mut m = Memory::default();
    sync_manual(&mut m, &list(&["ACME | Labs", "Qwen"]), 0);
    assert_eq!(m.words.len(), 2);
    assert_eq!(format_word_list(&m.words), "Qwen\n");
}

#[test]
fn an_unreadable_line_is_skipped_not_fatal() {
    let bytes = b"Qwen ; Quen\n\xff\xfe bad\nClaude\n";
    let (text, bad) = readable_lines(bytes);
    assert_eq!(text, "Qwen ; Quen\nClaude\n");
    assert_eq!(bad, 1);
}

#[test]
fn an_everyday_word_is_not_given_a_custom_accent() {
    let custom = list(&["sûr", "Élo"]);
    let fix = |t: &str| crate::audio_toolkit::apply_custom_words(t, &custom, 0.18);
    assert_eq!(fix("Il est sur la table."), "Il est sur la table.");
    let orange = |t: &str| crate::audio_toolkit::apply_custom_words(t, &list(&["orangé"]), 0.18);
    assert_eq!(orange("Une orange a disparu."), "Une orange a disparu.");
    assert_eq!(orange("Oh orange."), "Oh orange.");
    assert_eq!(fix("merci elo"), "merci Élo");
}

#[test]
fn a_protected_word_does_not_block_its_neighbours() {
    // 0.3.3 gave "ChargeBee sur": the guard on "sur" covers "sur" only.
    let custom = list(&["ChargeBee", "sûr"]);
    let fix = |t: &str| crate::audio_toolkit::apply_custom_words(t, &custom, 0.18);
    assert_eq!(fix("charge bee sur"), "ChargeBee sur");
}

#[test]
fn a_history_correction_stays_within_the_judged_length() {
    let text = format!("{}Jeff", "ab ".repeat(1_332));
    assert_eq!(text.chars().count(), 4_000);
    assert!(history_correction(&text, "Jeff", "Jeffren").is_none());
}

#[test]
fn several_forms_of_a_word_in_one_dictation_all_go() {
    let mut admitted = Vec::new();
    assert!(crate::learning::admit(Some(9_101), "Qwen", &mut admitted));
    assert!(crate::learning::admit(Some(9_101), "Qwen", &mut admitted));
    // The next look at the same dictation: already counted.
    assert!(!crate::learning::admit(
        Some(9_101),
        "qwen",
        &mut Vec::new()
    ));
    assert!(crate::learning::admit(None, "Qwen", &mut Vec::new()));
}
