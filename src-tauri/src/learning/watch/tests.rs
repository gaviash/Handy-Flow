use super::*;
use crate::learning::text::worth_judging;

/// Drives a watch: `t(ms)` is `ms` after it started.
fn watch(inserted: &str, before: &str, after: &str) -> (Watch, impl Fn(u64) -> Instant) {
    let t0 = Instant::now();
    (Watch::new(inserted, false, before, after, t0), move |ms| {
        t0 + Duration::from_millis(ms)
    })
}

/// The finish cases of plan 1 (O01–O08), on the plan 3 watch.
#[test]
fn an_observation_ends_with_a_final_reading() {
    let (mut w, t) = watch("Jef", "Salut ", " !");
    assert_eq!(w.read(t(250), Some("Salut Jef !")), None);
    let kept = |end, fin: Option<&str>| w.kept(end, fin);
    // O01: the window closes; the final reading holds a later fix.
    assert_eq!(
        kept(End::Window, Some("Salut Jev !")),
        (End::Window, Some("Jev".into()))
    );
    // O02 / L08: fixed then sent at once; the final reading wins.
    assert_eq!(
        kept(End::Emptied, Some("Salut Jev !")),
        (End::Emptied, Some("Jev".into()))
    );
    // Sent: the field is empty now, the last reading is what was sent.
    assert_eq!(
        kept(End::Emptied, Some("")),
        (End::Emptied, Some("Jef".into()))
    );
    // O03: a newer dictation ends it; one immediate reading.
    assert_eq!(
        kept(End::NextDictation, Some("Salut Jev !")),
        (End::NextDictation, Some("Jev".into()))
    );
    // The final reading failed: uncertain, nothing learned (R7).
    assert_eq!(kept(End::Window, None), (End::Window, None));
    // O06: text typed around it, anchors bounded on both sides: last reading.
    assert_eq!(
        kept(End::Window, Some("Bon. Salut Jef ! Ok")),
        (End::AroundChanged, Some("Jef".into()))
    );
    // O08: never found, or no longer readable: nothing.
    for end in [End::NotFound, End::Unreadable, End::Ambiguous, End::TooLong] {
        assert_eq!(kept(end, Some("Salut Jev !")), (end, None));
    }
    // Unbounded region, the pasted text still there: last reading; gone: nothing.
    let (mut w, t) = watch("Jef", "Bon. ", "");
    w.read(t(250), Some("Bon. Jef"));
    assert_eq!(
        w.kept(End::Window, Some("Ah. Jef ! Ok")),
        (End::AroundChanged, Some("Jef".into()))
    );
    assert_eq!(
        w.kept(End::Window, Some("Tout autre chose")),
        (End::AroundChanged, None)
    );
}

#[test]
fn interval_is_fast_after_a_change_then_slow() {
    let s = Duration::from_secs;
    assert_eq!(interval(s(5), s(5)), Duration::from_millis(300));
    // Final review: every 300 ms for the first minute, as before plan 3,
    // so a fix made just before sending is read.
    assert_eq!(interval(s(30), s(30)), Duration::from_millis(300));
    assert_eq!(interval(s(70), s(70)), Duration::from_secs(2));
    assert_eq!(interval(s(70), s(5)), Duration::from_millis(300));
    let (w, t) = watch("Salut", "", "");
    assert_eq!(w.wait(t(0)), Duration::from_millis(250), "first reading");
}

#[test]
fn two_failed_reads_then_a_good_one_goes_on() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    assert_eq!(w.read(t(250), Some("Salut Jev !")), None);
    assert_eq!(w.read(t(550), None), None);
    assert_eq!(w.read(t(850), None), None);
    assert_eq!(w.read(t(1_150), Some("Salut Jeff !")), None);
    assert_eq!(
        w.kept(End::Window, Some("Salut Jeff !")),
        (End::Window, Some("Salut Jeff !".into()))
    );
}

#[test]
fn eight_seconds_without_a_read_end_unreadable() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    w.read(t(250), Some("Salut Jev !"));
    for ms in (550..8_250).step_by(300) {
        assert_eq!(w.read(t(ms), None), None, "{ms}");
    }
    assert_eq!(w.read(t(8_300), None), Some(End::Unreadable));
}

/// A read stuck past its deadline returns nothing: it counts as failed.
#[test]
fn a_slow_read_counts_as_failed() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    w.read(t(250), Some("Salut Jev !"));
    assert_eq!(w.read(t(4_000), None), None);
    assert_eq!(w.read(t(8_300), None), Some(End::Unreadable));
}

#[test]
fn a_fix_at_three_minutes_is_kept() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    w.read(t(250), Some("Salut Jev !"));
    assert_eq!(w.read(t(180_000), Some("Salut Jeff !")), None);
    assert_eq!(w.read(t(299_000), Some("Salut Jeff !")), None);
    assert_eq!(w.read(t(300_100), Some("Salut Jeff !")), Some(End::Window));
    assert_eq!(
        w.kept(End::Window, Some("Salut Jeff !")),
        (End::Window, Some("Salut Jeff !".into()))
    );
}

#[test]
fn enter_then_empty_is_sent() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    w.read(t(250), Some("Salut Jev !"));
    w.read(t(550), Some("Salut Jeff !"));
    w.enter(t(700));
    assert_eq!(w.read(t(900), Some("")), Some(End::Sent));
    assert_eq!(
        w.kept(End::Sent, Some("")),
        (End::Sent, Some("Salut Jeff !".into()))
    );
    // Enter with the text still there (a new line in a mail): it goes on.
    let (mut w, t) = watch("Bonjour Paul,", "", "");
    w.read(t(250), Some("Bonjour Paul,"));
    w.enter(t(400));
    assert_eq!(w.read(t(600), Some("Bonjour Paul,\n")), None);
}

#[test]
fn emptied_by_hand_keeps_nothing() {
    let (mut w, t) = watch("Je vais utiliser Langfuse pour ça.", "", "");
    w.read(t(250), Some("Je vais utiliser Langfuse pour ça."));
    w.read(t(550), Some("Je vais util"));
    assert_eq!(w.read(t(850), Some("")), Some(End::Emptied));
    assert_eq!(w.kept(End::Emptied, Some("")), (End::Emptied, None));
}

#[test]
fn text_typed_after_sending_is_never_kept() {
    let (mut w, t) = watch("Bonjour Paul.", "", "");
    w.read(t(250), Some("Bonjour Paul."));
    w.enter(t(400));
    // Sent, and the next message already typed when the field is read.
    assert_eq!(
        w.read(t(600), Some("Autre chose tapée ensuite")),
        Some(End::Sent)
    );
    assert_eq!(
        w.kept(End::Sent, Some("Autre chose tapée ensuite")),
        (End::Sent, Some("Bonjour Paul.".into()))
    );
}

#[test]
fn an_unknown_caret_needs_one_single_copy() {
    let t0 = Instant::now();
    let mut w = Watch::new("merci Jeff", true, "", "", t0);
    let two = "> merci Jeff\nok\n> merci Jeff";
    assert_eq!(w.read(t0 + Duration::from_millis(250), Some(two)), None);
    assert_eq!(
        w.read(t0 + Duration::from_millis(3_100), Some(two)),
        Some(End::Ambiguous)
    );
}

#[test]
fn an_empty_field_before_the_paste_lands_is_not_emptied() {
    let (mut w, t) = watch("Salut Jev !", "", "");
    assert_eq!(w.read(t(250), Some("")), None);
    assert_eq!(w.read(t(550), Some("Salut Jev !")), None);
    assert_eq!(w.read(t(850), Some("")), Some(End::Emptied));
    // Never there: the field was emptied before it was ever read.
    let (mut w, t) = watch("Salut Jev !", "", "");
    assert_eq!(w.read(t(250), Some("")), None);
    assert_eq!(w.read(t(3_100), Some("")), Some(End::Emptied));
    assert_eq!(w.kept(End::Emptied, Some("")), (End::Emptied, None));
}

#[test]
fn the_placeholder_reads_as_empty() {
    let (mut w, t) = watch("Et ensuite, commit et push.", "", "");
    w.read(t(250), Some("Et ensuite, commit et push."));
    w.enter(t(400));
    assert_eq!(
        w.read(t(600), Some("Ask Codex to do anything")),
        Some(End::Sent)
    );
    assert_eq!(
        w.kept(End::Sent, Some("Ask Codex to do anything")),
        (End::Sent, Some("Et ensuite, commit et push.".into()))
    );
    // Sent by a button, the placeholder back: emptied, the text kept.
    let (mut w, t) = watch("Suis le mode d'emploi.", "", "");
    w.read(t(250), Some("Suis le mode d'emploi."));
    assert_eq!(
        w.read(t(550), Some("Queue another message…")),
        Some(End::Emptied)
    );
    assert_eq!(
        w.kept(End::Emptied, Some("Queue another message…")),
        (End::Emptied, Some("Suis le mode d'emploi.".into()))
    );
}

#[test]
fn text_typed_after_the_dictation_is_not_in_it() {
    for (field, kept) in [
        (
            "Bonjour Paul. Je te rappelle demain sans faute",
            "Bonjour Paul.",
        ),
        ("Bonjour Paul.\nDeuxième ligne", "Bonjour Paul."),
        ("Bonjour Paul et Marie.", "Bonjour Paul et Marie."),
        ("Bonjour Pierre.", "Bonjour Pierre."),
    ] {
        let (mut w, t) = watch("Bonjour Paul.", "", "");
        assert_eq!(w.read(t(250), Some("Bonjour Paul.")), None);
        assert_eq!(w.read(t(550), Some(field)), None);
        assert_eq!(
            w.kept(End::Window, Some(field)),
            (End::Window, Some(kept.into())),
            "{field}"
        );
    }
}

#[test]
fn a_held_erase_keeps_the_last_stable_reading() {
    let full = "Je vais utiliser Langfuse pour ça.";
    let (mut w, t) = watch(full, "", "");
    w.read(t(250), Some(full));
    w.read(t(550), Some(full));
    w.read(t(850), Some("Je vais util"));
    w.read(t(1_150), Some("Je vais"));
    assert_eq!(
        w.kept(End::Window, Some("Je vais")),
        (End::Window, Some(full.into()))
    );
}

/// Willow's tracking cases: Handy follows T02, T03 and T07, where Willow gives up.
#[test]
fn willow_tracking_cases_t01_to_t07() {
    // T01: an empty field, the text pasted as is.
    let (mut w, t) = watch("merci Paul.", "", "");
    assert_eq!(w.read(t(250), Some("merci Paul.")), None);
    // T04: then corrected in place: followed, the fix kept.
    assert_eq!(w.read(t(550), Some("merci Paula.")), None);
    assert_eq!(
        w.kept(End::Window, Some("merci Paula.")).1,
        Some("merci Paula.".into())
    );
    // T02: text already in the field.
    let (mut w, t) = watch("merci Paul.", "Bonjour, ", "");
    assert_eq!(w.read(t(250), Some("Bonjour, merci Paul.")), None);
    assert_eq!(
        w.kept(End::Window, Some("Bonjour, merci Paul.")).1,
        Some("merci Paul.".into())
    );
    // T03: the editor drops the pasted final space.
    let (mut w, t) = watch("merci Paul. ", "", "");
    assert_eq!(w.read(t(250), Some("merci Paul.")), None);
    assert_eq!(
        w.kept(End::Window, Some("merci Paul.")).1,
        Some("merci Paul.".into())
    );
    // T07: the editor adds a new line.
    let (mut w, t) = watch("merci Paul.", "", "");
    assert_eq!(w.read(t(250), Some("merci Paul.\n")), None);
    assert_eq!(
        w.kept(End::Window, Some("merci Paul.\n")).1,
        Some("merci Paul.".into())
    );
    // T05: emptied: ends, learns from the last text known.
    let (mut w, t) = watch("merci Pol.", "", "");
    w.read(t(250), Some("merci Pol."));
    w.read(t(550), Some("merci Paul."));
    assert_eq!(w.read(t(850), Some("")), Some(End::Emptied));
    assert_eq!(w.kept(End::Emptied, Some("")).1, Some("merci Paul.".into()));
    // T06: another text in its place once followed: nothing learned,
    // only what was pasted is kept.
    let other = "Tout autre texte sans rapport avec la dictée";
    let (mut w, t) = watch("merci Paul.", "", "");
    assert_eq!(w.read(t(250), Some("merci Paul.")), None);
    assert_eq!(w.read(t(550), Some(other)), None);
    let (_, kept) = w.kept(End::Window, Some(other));
    assert_eq!(kept, Some("merci Paul.".into()));
    assert!(!worth_judging("merci Paul.", kept.as_deref().unwrap()));
    // Never found: ends without learning.
    let (mut w, t) = watch("merci Paul.", "", "");
    assert_eq!(w.read(t(250), Some(other)), None);
    assert_eq!(w.read(t(3_100), Some(other)), Some(End::NotFound));
    assert_eq!(w.kept(End::NotFound, None), (End::NotFound, None));
}

/// A mail typed after a short dictation never becomes what it kept.
#[test]
fn a_mail_typed_after_the_dictation_is_not_kept() {
    let (mut w, t) = watch("Je veux.", "", "");
    w.read(t(250), Some("Je veux."));
    // A mail typed after it: the dictation is still its start.
    let mail = format!("Je veux. {}", "Bonjour à tous, ".repeat(35));
    assert_eq!(w.read(t(550), Some(&mail)), None);
    assert_eq!(w.kept(End::Window, Some(&mail)).1, Some("Je veux.".into()));
    // The field now holds only another text: the last plausible reading.
    assert_eq!(
        w.kept(End::Window, Some("a")),
        (End::Window, Some("Je veux.".into()))
    );
}

/// N° 411: claude.ai drops the pasted new lines, with no space left.
#[test]
fn claude_ai_drops_the_newlines_and_the_text_is_found() {
    let pasted = "Bonjour Paul,\nMerci pour ton retour.";
    let field = "Bonjour Paul,Merci pour ton retour.";
    assert_eq!(
        locate(field, pasted, "", ""),
        Located::Found(String::new(), String::new())
    );
    let (mut w, t) = watch(pasted, "", "");
    assert_eq!(w.read(t(250), Some(field)), None);
    assert_eq!(w.kept(End::Window, Some(field)).1, Some(field.into()));
    // Blanks only: the texts read differently, but nothing was corrected.
    assert!(!worth_judging(
        pasted,
        "Bonjour Paul,\n\nMerci pour ton retour."
    ));
}

/// Codex review of task 2: between two intact anchors, the region is the
/// dictation's place; a long fix or a real rewrite is kept whole.
#[test]
fn bounded_regions_keep_real_rewrites() {
    let (mut w, t) = watch("Merci de contacter Jef.", "Bonjour,\n", "\nCordialement");
    w.read(
        t(250),
        Some("Bonjour,\nMerci de contacter Jef.\nCordialement"),
    );
    let fixed = "Bonjour,\nMerci de contacter Jeff de la Cruz Junior.\nCordialement";
    assert_eq!(
        w.kept(End::Window, Some(fixed)).1,
        Some("Merci de contacter Jeff de la Cruz Junior.".into())
    );
    let (mut w, t) = watch("Envoie ça à Jean.", "Note : ", " Fin.");
    w.read(t(250), Some("Note : Envoie ça à Jean. Fin."));
    let rewritten = "Note : Transmets ceci à Stéphane. Fin.";
    assert_eq!(
        w.kept(End::Window, Some(rewritten)).1,
        Some("Transmets ceci à Stéphane.".into())
    );
}

/// Codex review of task 2: an open region is bounded from the dictation's
/// start, not from a later copy of the same words.
#[test]
fn an_open_region_is_bounded_from_the_dictation_start() {
    let (mut w, t) = watch("Bonjour Paul.", "", "");
    w.read(t(250), Some("Bonjour Paul."));
    assert_eq!(
        w.kept(End::Window, Some("Bonjour Paul.\nBonjour Paul.")).1,
        Some("Bonjour Paul.".into())
    );
}

/// Codex review of task 2: bounding runs at every reading.
#[test]
fn bounding_a_huge_region_stays_cheap() {
    let (a, b) = ("mot ".repeat(500), "autre ".repeat(24_000));
    let started = Instant::now();
    assert_eq!(bound(&b, &a), b.as_str());
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "{:?}",
        started.elapsed()
    );
}

/// Codex review of task 2: rule 7 reads up to 50 000 chars.
#[test]
fn a_field_of_exactly_the_limit_is_read() {
    let (mut w, t) = watch("Salut", "", "");
    let full = format!("Salut{}", "x".repeat(crate::context::WATCH_CHARS - 5));
    assert_eq!(w.read(t(250), Some(&full)), None);
    assert_eq!(
        w.read(t(550), Some(&format!("{full}x"))),
        Some(End::TooLong)
    );
}

/// Plan 3, rule 9: each dictation says how its watch ended, without text.
#[test]
fn every_end_has_a_reason() {
    for (end, why) in [
        (End::NotFound, "not_found"),
        (End::Ambiguous, "ambiguous"),
        (End::TooLong, "too_long"),
        (End::OtherText, "other_text"),
        (End::AroundChanged, "other_text"),
        (End::Unreadable, "unreadable"),
        (End::Window, "unreadable"),
        (End::NextDictation, "unreadable"),
        (End::Sent, "nothing"),
        (End::Emptied, "nothing"),
        (End::NotWatched("focus"), "focus"),
        (End::NotWatched("field"), "unreadable"),
    ] {
        assert_eq!(motif(end, false, false), why, "{end:?}");
    }
    assert_eq!(motif(End::Sent, true, true), "pending");
    assert_eq!(motif(End::Window, true, false), "nothing");
}

/// Codex review of task 3: the lines a wrapped dictation took when found.
#[test]
fn a_wrapped_dictation_keeps_the_lines_it_took() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Merci beaucoup Paul", true, "", "", t0);
    assert_eq!(w.read(at(250), Some("out\n> Merci beaucoup\n  Paul")), None);
    assert_eq!(
        w.kept(End::Window, Some("out\n> Merci beaucoup\n  Paul")).1,
        Some("Merci beaucoup\n  Paul".into())
    );
    // A fix that shortens it: the output printed below stays out.
    let mut w = Watch::new("merci Paul pour cette longue réponse", true, "", "", t0);
    w.read(at(250), Some("> merci Paul pour cette longue réponse"));
    let fixed = "> merci Paul pour votre aide\nCompiling handy";
    assert_eq!(
        w.kept(End::Window, Some(fixed)).1,
        Some("merci Paul pour votre aide".into())
    );
}

/// Codex review of task 3: past the alignment cap, an unchanged dictation
/// is still bounded at its end.
#[test]
fn an_unchanged_long_dictation_is_bounded_past_the_cap() {
    let a = "un ".repeat(1_000);
    let region = format!("{}\nRésultats du nouveau test.", a.trim_end());
    assert_eq!(bound(&region, &a), a.trim_end());
}

/// Codex review of task 3: a failure end stays a failure end.
#[test]
fn other_text_never_hides_a_failure() {
    let t0 = Instant::now();
    let mut w = Watch::new("Alpha Beta Omega", true, "", "", t0);
    w.read(
        t0 + Duration::from_millis(250),
        Some("> Alpha Beta Omega Beta"),
    );
    assert_eq!(w.kept(End::Unreadable, None), (End::Unreadable, None));
}

/// Codex review of task 3: after Enter, the field is read at once.
#[test]
fn after_enter_the_field_is_read_at_once() {
    let (mut w, t) = watch("Grok", "", "");
    w.read(t(250), Some("Grok"));
    // Long after the paste, reading every 2 s: Enter brings it to 300 ms,
    // so the emptied field is seen before a new draft can be typed.
    w.read(t(60_000), Some("Grok"));
    w.enter(t(61_000));
    assert_eq!(w.wait(t(61_000)), Duration::from_millis(300));
    assert_eq!(w.read(t(61_300), Some("")), Some(End::Sent));
    assert_eq!(
        w.kept(End::Sent, Some("")),
        (End::Sent, Some("Grok".into()))
    );
}

/// Codex review of the fixes: a fix, then Enter for a new line in a
/// mail, is still the fix.
#[test]
fn a_fix_then_enter_in_a_mail_is_kept() {
    let (mut w, t) = watch("À bientôt, Jev.", "", "");
    w.read(t(250), Some("À bientôt, Jev."));
    w.enter(t(400));
    assert_eq!(w.read(t(600), Some("À bientôt, Jeff.\n")), None);
    assert_eq!(
        w.kept(End::Window, Some("À bientôt, Jeff.\n")).1,
        Some("À bientôt, Jeff.".into())
    );
}

/// Codex review of the fixes: a final reading cut at the limit is no text.
#[test]
fn a_final_reading_past_the_limit_keeps_nothing() {
    let (mut w, t) = watch("Merci Jev.", "", "");
    w.read(t(250), Some("Merci Jev."));
    let long = format!("Merci Jev. {}", "x".repeat(crate::context::WATCH_CHARS));
    assert_eq!(w.kept(End::Window, Some(&long)), (End::Window, None));
}

/// claude.ai, 29/11 at 14:46: Enter sends and the page replaces the input;
/// the watched field no longer reads. That is a send (plan 3, part E).
#[test]
fn enter_then_a_field_gone_is_sent() {
    let (mut w, t) = watch("Alors oui, bonjour à Paul.", "", "");
    w.read(t(250), Some("Alors oui, bonjour à Paul."));
    w.read(t(550), Some("Alors oui, bonjour à Paul Didi."));
    w.enter(t(700));
    assert_eq!(w.gone(t(720)), Some(End::Sent));
    assert_eq!(
        w.kept(End::Sent, None),
        (End::Sent, Some("Alors oui, bonjour à Paul Didi.".into()))
    );
    // Still there just after Enter, gone a moment later: still a send.
    let (mut w, t) = watch("Salut Paul.", "", "");
    w.read(t(250), Some("Salut Paul."));
    w.enter(t(400));
    w.read(t(410), Some("Salut Paul."));
    assert_eq!(w.gone(t(700)), Some(End::Sent));
    // Gone without Enter: a failed reading, not a send.
    let (mut w, t) = watch("Salut Paul.", "", "");
    w.read(t(250), Some("Salut Paul."));
    assert_eq!(w.gone(t(550)), None);
}

/// Codex review: readings that time out after Enter (a new line in a
/// mail) are no send; the field answers again and is followed.
#[test]
fn slow_readings_after_enter_are_no_send() {
    let (mut w, t) = watch("À bientôt, Jev.", "", "");
    w.read(t(250), Some("À bientôt, Jev."));
    w.enter(t(400));
    assert_eq!(w.read(t(420), None), None);
    assert_eq!(w.read(t(1_420), None), None);
    assert_eq!(w.read(t(1_500), Some("À bientôt, Jeff.\n")), None);
}

/// Codex review: a dictation pasted in the middle of a text, then erased:
/// the two halves of that text coming back are no emptying.
#[test]
fn an_erased_dictation_in_the_middle_of_a_text_is_not_emptied() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Merci Jev.", false, "Objet : ", "\nSignature", t0);
    assert_eq!(w.read(at(250), Some("Objet : Merci Jev.\nSignature")), None);
    assert_ne!(
        w.read(at(550), Some("Objet : \nSignature")),
        Some(End::Emptied)
    );
}

/// claude.ai, 29/11 at 14:43: sent with the mouse, the field shows again
/// what it showed before the paste (its prompt): emptied, the text kept.
#[test]
fn the_field_back_to_its_look_before_the_paste_is_emptied() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Salut Paul.", false, "", "Reply to Claude…", t0);
    assert_eq!(w.read(at(250), Some("Salut Paul.\n")), None);
    assert_eq!(
        w.read(at(550), Some("Reply to Claude…")),
        Some(End::Emptied)
    );
    assert_eq!(
        w.kept(End::Emptied, Some("Reply to Claude…")),
        (End::Emptied, Some("Salut Paul.".into()))
    );
}

/// Codex review of the claude.ai fix: one failed reading after Enter (a
/// new line in a mail) is no send; the next reading goes on.
#[test]
fn one_failed_reading_after_enter_is_no_send() {
    let (mut w, t) = watch("À bientôt, Jev.", "", "");
    w.read(t(250), Some("À bientôt, Jev."));
    w.enter(t(400));
    assert_eq!(w.read(t(420), None), None);
    assert_eq!(w.read(t(720), Some("À bientôt, Jeff.\n")), None);
    assert_eq!(
        w.kept(End::Window, Some("À bientôt, Jeff.\n")).1,
        Some("À bientôt, Jeff.".into())
    );
}

/// Codex review of the claude.ai fix: the text a field held before the
/// paste coming back is no emptying (the dictation erased by hand).
#[test]
fn a_prefilled_field_back_to_its_text_is_not_emptied() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Salut Paul.", false, "Texte existant ", "", t0);
    assert_eq!(w.read(at(250), Some("Texte existant Salut Paul.")), None);
    assert_ne!(w.read(at(550), Some("Texte existant ")), Some(End::Emptied));
}

/// Codex review of the claude.ai fix, rule R7: sent, then unreadable, the
/// last reading is kept for the history; it teaches only if it was stable.
#[test]
fn a_send_never_read_again_teaches_a_fix_read_twice() {
    // claude.ai: "Grok" fixed to "Groq", read again and again, then Enter
    // and the input replaced. The fix is certain: it teaches.
    let (mut w, t) = watch("Merci Grok.", "", "");
    w.read(t(250), Some("Merci Grok."));
    w.read(t(550), Some("Merci Groq."));
    w.read(t(850), Some("Merci Groq."));
    w.enter(t(10_000));
    assert_eq!(w.gone(t(10_020)), Some(End::Sent));
    assert_eq!(w.kept(End::Sent, None).1, Some("Merci Groq.".into()));
    assert!(w.may_learn(End::Sent, None), "read twice the same: certain");
    // Read once only before the send: kept, but not taught (R7).
    let (mut w, t) = watch("Merci Jev.", "", "");
    w.read(t(250), Some("Merci Jev."));
    w.read(t(550), Some("Merci Jeff."));
    w.enter(t(600));
    assert_eq!(w.gone(t(620)), Some(End::Sent));
    assert!(!w.may_learn(End::Sent, None), "R7: seen once, never again");
    // Emptied by a reading, the final one failed: the same rule.
    let (mut w, t) = watch("Salut Paul.", "", "");
    w.read(t(250), Some("Salut Paul."));
    w.read(t(550), Some("Salut Paule."));
    w.read(t(850), Some(""));
    assert!(!w.may_learn(End::Emptied, None));
    assert!(w.may_learn(End::Emptied, Some("")));
    let (mut w, t) = watch("Salut Paul.", "", "");
    w.read(t(250), Some("Salut Paul."));
    w.read(t(550), Some("Salut Paule."));
    w.read(t(850), Some("Salut Paule."));
    w.read(t(1_150), Some(""));
    assert!(w.may_learn(End::Emptied, None), "read twice: certain");
}

/// Codex review of the claude.ai fix: emptied by a successful reading, a
/// failed final reading loses nothing.
#[test]
fn emptied_then_a_failed_final_reading_keeps_the_text() {
    let (mut w, t) = watch("Salut Paul.", "", "");
    w.read(t(250), Some("Salut Paul."));
    assert_eq!(w.read(t(550), Some("")), Some(End::Emptied));
    assert_eq!(
        w.kept(End::Emptied, None),
        (End::Emptied, Some("Salut Paul.".into()))
    );
}

/// Third review: the dictation erased between two texts still there, then
/// the next dictation: nothing kept, not the fix read before.
#[test]
fn a_dictation_erased_between_its_anchors_keeps_nothing() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Merci Jev.", false, "Objet : ", "\nSignature", t0);
    w.read(at(250), Some("Objet : Merci Jev.\nSignature"));
    w.read(at(550), Some("Objet : Merci Jeff.\nSignature"));
    assert_eq!(
        w.kept(End::NextDictation, Some("Objet : \nSignature")),
        (End::NextDictation, None)
    );
}

/// Claude Code's input box: the prompt and the frame stay out of the region.
#[test]
fn the_agent_prompt_is_not_the_dictation() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let screen = "╭──────────────╮\n│ > merci Jev  │\n╰──────────────╯\n  ? for shortcuts";
    let fixed = "╭──────────────╮\n│ > merci Jeff │\n╰──────────────╯\n  ? for shortcuts";
    let mut w = Watch::new("merci Jev", true, "", "", t0);
    assert_eq!(w.read(at(250), Some(screen)), None);
    assert_eq!(w.read(at(550), Some(fixed)), None);
    assert_eq!(
        w.kept(End::Window, Some(fixed)).1,
        Some("merci Jeff".into())
    );
}

/// Codex review of task 2: a terminal region can miss the dictation.
#[test]
fn a_region_that_never_looked_like_the_dictation_is_other_text() {
    let t0 = Instant::now();
    let mut w = Watch::new("Alpha Beta Omega", true, "", "", t0);
    let screen = "> Alpha Beta Omega Beta";
    assert_eq!(w.read(t0 + Duration::from_millis(250), Some(screen)), None);
    assert_eq!(w.kept(End::Window, Some(screen)), (End::OtherText, None));
}

/// claude.ai, 29/11 at 17:38: the editor ends the paragraph with a new
/// line that goes when the text is edited. A blank anchor tells nothing:
/// the fix "Raycaster" → "Raycast" is still read.
#[test]
fn a_blank_anchor_that_goes_keeps_the_fix() {
    let pasted = "Je voulais parler d'un outil qui s'appelle Raycaster.";
    let (mut w, t) = watch(pasted, "", "");
    assert_eq!(w.read(t(250), Some(&format!("{pasted}\n"))), None);
    let fixed = "Je voulais parler d'un outil qui s'appelle Raycast.";
    assert_eq!(w.read(t(550), Some(fixed)), None);
    assert_eq!(
        w.kept(End::Window, Some(fixed)),
        (End::Window, Some(fixed.into()))
    );
}

/// Codex review of the blank anchors: a real new line already in the field
/// at release stays an anchor; text typed on the next line never joins.
#[test]
fn a_new_line_there_at_release_stays_an_anchor() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Merci Jev.", false, "", "\n", t0);
    w.read(at(250), Some("Merci Jev.\n"));
    w.read(at(550), Some("Merci Jeff.\n"));
    let next = "Merci Jeff.\nJev signe demain.";
    assert_eq!(
        w.kept(End::Window, Some(next)).1,
        Some("Merci Jeff.".into())
    );
    let mut w = Watch::new("Merci Jev.", false, "\n", "", t0);
    w.read(at(250), Some("\nMerci Jev."));
    let above = "Objet : test\nMerci Jev.";
    assert_eq!(
        w.kept(End::Window, Some(above)).1,
        Some("Merci Jev.".into())
    );
}

/// Codex review of the shortened word: a fragment of a held erase, read
/// once, is never kept over the whole sentence.
#[test]
fn a_fragment_of_a_held_erase_is_never_kept() {
    let full = "Je vais utiliser Langfuse pour ça.";
    let (mut w, t) = watch(full, "", "");
    w.read(t(250), Some(full));
    w.read(t(550), Some("Je vais utiliser Langfuse pour ç"));
    w.read(t(850), Some("Je vais utiliser"));
    assert_eq!(
        w.kept(End::Window, Some("Je vais utiliser")).1,
        Some(full.into())
    );
}

/// Codex review of b84372a6: a cut-short fragment read once, then the field
/// emptied without Enter: the fragment is not what was kept.
#[test]
fn a_fragment_read_once_then_emptied_is_not_kept() {
    let (mut w, t) = watch("Merci Raycaster", "", "");
    w.read(t(250), Some("Merci Raycaster"));
    w.read(t(550), Some("Merci Raycaste"));
    assert_eq!(w.read(t(850), Some("")), Some(End::Emptied));
    assert_ne!(
        w.kept(End::Emptied, Some("")).1,
        Some("Merci Raycaste".into())
    );
}

/// Codex review of b84372a6: a word shortened by a fix, then Enter for a
/// new line in a draft before it was read again: still followed.
#[test]
fn a_shortened_fix_then_enter_in_a_draft_is_followed() {
    let (mut w, t) = watch("Merci Raycaster", "", "");
    w.read(t(250), Some("Merci Raycaster"));
    w.enter(t(400));
    assert_eq!(w.read(t(450), Some("Merci Raycast\n")), None);
    assert_eq!(w.read(t(750), Some("Merci Raycast\n")), None);
    assert_eq!(
        w.kept(End::Window, Some("Merci Raycast\n")).1,
        Some("Merci Raycast".into())
    );
}

/// Codex review of b84372a6: a blank line already there at release stays
/// an anchor even when the paste adds a new line to it.
#[test]
fn a_blank_line_there_at_release_stays_an_anchor() {
    let t0 = Instant::now();
    let at = |ms| t0 + Duration::from_millis(ms);
    let mut w = Watch::new("Merci Jev.", false, "", "\n", t0);
    w.read(at(250), Some("Merci Jev.\n\n"));
    w.read(at(550), Some("Merci Jeff.\n\n"));
    assert_eq!(
        w.kept(End::Window, Some("Merci Jeff.\nJev.")).1,
        Some("Merci Jeff.".into())
    );
}
