//! Text matching for correction tracking: word alignment, finding the pasted
//! text in a field, and telling a correction from other text. Pure functions.

/// Per-word alignment tag (PAR §8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Same,
    Case,
    Sub,
    Ins,
    Del,
}

/// Comparison key: letters and digits, lowercased.
pub(crate) fn key(w: &str) -> String {
    let k: String = w
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if k.is_empty() {
        w.to_string()
    } else {
        k
    }
}

pub(super) fn letters(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Character edit distance divided by the longer length (0..=1).
pub fn distance(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (prev + usize::from(a[i - 1] != b[j - 1]))
                .min(row[j] + 1)
                .min(row[j - 1] + 1);
            prev = cur;
        }
    }
    row[b.len()] as f64 / a.len().max(b.len()) as f64
}

/// Word-level alignment of `inserted` → `final`: Levenshtein where a
/// substitution costs the normalized character distance, so "Jon" aligns
/// with "John" instead of a deletion plus an insertion.
pub fn align(inserted: &[&str], fin: &[&str]) -> Vec<(Tag, Option<usize>, Option<usize>)> {
    // shortcut: past 250 000 cells (a long mail), identical words at both
    // ends align as themselves, which may break a tie between repeated words
    // differently; the full table took seconds there. Upgrade: a linear-space
    // alignment if long texts ever need the exact choice.
    if inserted.len() * fin.len() <= 250_000 {
        return align_middle(inserted, fin);
    }
    let pre = inserted.iter().zip(fin).take_while(|(a, b)| a == b).count();
    let suf = inserted[pre..]
        .iter()
        .rev()
        .zip(fin[pre..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (n, m) = (inserted.len(), fin.len());
    let mut out: Vec<_> = (0..pre).map(|i| (Tag::Same, Some(i), Some(i))).collect();
    out.extend(
        align_middle(&inserted[pre..n - suf], &fin[pre..m - suf])
            .into_iter()
            .map(|(t, i, j)| (t, i.map(|i| i + pre), j.map(|j| j + pre))),
    );
    out.extend((0..suf).map(|k| (Tag::Same, Some(n - suf + k), Some(m - suf + k))));
    out
}

fn align_middle(inserted: &[&str], fin: &[&str]) -> Vec<(Tag, Option<usize>, Option<usize>)> {
    let (n, m) = (inserted.len(), fin.len());
    let ki: Vec<String> = inserted.iter().map(|w| key(w)).collect();
    let kf: Vec<String> = fin.iter().map(|w| key(w)).collect();
    let sub = |i: usize, j: usize| {
        if ki[i] == kf[j] {
            0.0
        } else {
            distance(&ki[i], &kf[j])
        }
    };
    let mut d = vec![vec![0.0f64; m + 1]; n + 1];
    for i in 0..=n {
        d[i][0] = i as f64;
    }
    for j in 0..=m {
        d[0][j] = j as f64;
    }
    for i in 1..=n {
        for j in 1..=m {
            d[i][j] = (d[i - 1][j - 1] + sub(i - 1, j - 1))
                .min(d[i - 1][j] + 1.0)
                .min(d[i][j - 1] + 1.0);
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && (d[i][j] - (d[i - 1][j - 1] + sub(i - 1, j - 1))).abs() < 1e-9 {
            let tag = if inserted[i - 1] == fin[j - 1]
                || ki[i - 1] == kf[j - 1] && letters(inserted[i - 1]) == letters(fin[j - 1])
            {
                Tag::Same
            } else if ki[i - 1] == kf[j - 1] {
                Tag::Case
            } else {
                Tag::Sub
            };
            out.push((tag, Some(i - 1), Some(j - 1)));
            i -= 1;
            j -= 1;
        } else if i > 0 && (j == 0 || (d[i][j] - (d[i - 1][j] + 1.0)).abs() < 1e-9) {
            out.push((Tag::Del, Some(i - 1), None));
            i -= 1;
        } else {
            out.push((Tag::Ins, None, Some(j - 1)));
            j -= 1;
        }
    }
    out.reverse();
    out
}

/// The dictated region: what lies between the whole text before it and the
/// whole text after it, as Wispr's anchors (E71, E72). `None` once the field
/// no longer starts and ends with them.
pub fn region<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    (text.len() >= before.len() + after.len() && text.starts_with(before) && text.ends_with(after))
        .then(|| &text[before.len()..text.len() - after.len()])
}

/// Spaces and apostrophes as fields give them back: the rewrite's French
/// narrow no-break space before "?" reads as a plain space in VS Code and
/// Notepad, so the pasted text was never found.
pub fn unify(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{a0}' | '\u{202f}' | '\u{2009}' | '\u{2007}' => ' ',
            '\u{2019}' => '\'',
            _ => c,
        })
        .collect()
}

/// The kind of a char, never the char: the log holds no text.
fn char_kind(c: Option<char>) -> &'static str {
    match c {
        None => "end",
        Some('\n') => "newline",
        Some(c) if c.is_whitespace() => "space",
        Some(c) if c.is_alphabetic() => "letter",
        Some(c) if c.is_numeric() => "digit",
        Some(_) => "symbol",
    }
}

/// Why `inserted` isn't in `text`, without either text: lengths, the longest
/// pasted prefix found, and the two characters that differ after it.
pub fn mismatch(text: &str, inserted: &str) -> String {
    let chars: Vec<char> = inserted.chars().collect();
    let found = |n: usize| text.contains(&chars[..n].iter().collect::<String>());
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if found(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix: String = chars[..lo].iter().collect();
    let field_next = text
        .find(&prefix)
        .and_then(|i| text[i + prefix.len()..].chars().next());
    format!(
        "pasted text not found: field {} chars, pasted {} chars, same for {} chars, \
         then pasted {} vs field {}, case-insensitive match: {}",
        text.chars().count(),
        chars.len(),
        lo,
        char_kind(chars.get(lo).copied()),
        char_kind(field_next),
        text.to_lowercase().contains(&inserted.to_lowercase())
    )
}

/// Plan 3's words: split on blanks, apostrophes and hyphens, lowercased,
/// letters and digits only.
fn plain_words(s: &str) -> Vec<String> {
    s.split(|c: char| {
        c.is_whitespace() || matches!(c, '\'' | '\u{2019}' | '-' | '\u{2010}' | '\u{2011}')
    })
    .map(|w| {
        w.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    })
    .filter(|w| !w.is_empty())
    .collect()
}

/// Plan 3, rule 4 (W5): whether `kept` can be what the user kept of the
/// pasted `inserted`, not another text (a placeholder, a whole mail, an
/// erase in progress). Its length is 0.25 to 4 times the pasted one, it is
/// not just its start, and it holds 35 % of its words; a dictation of 3
/// words or fewer may instead be close in characters ("Grok" → "Groq").
///
/// `bounded`: the text before and after the dictation are both still there,
/// so its place is certain and a real rewrite sharing few words is kept
/// (only the length and the erase checks apply).
pub fn plausible(inserted: &str, kept: &str, bounded: bool) -> bool {
    let (inserted, kept) = (inserted.trim(), kept.trim());
    let (n, k) = (inserted.chars().count() as f64, kept.chars().count() as f64);
    if kept.is_empty() || k < n * 0.25 || k > n * 4.0 {
        return false;
    }
    if inserted == kept {
        return true; // "👍" has no word to compare
    }
    let (a, b) = (plain_words(inserted), plain_words(kept));
    // Words lost at the end, the last one maybe cut short ("Hello, wor"); a
    // dropped final dot is no erase.
    // A last word shortened by a fix ("Raycaster" → "Raycast") keeps over
    // half its letters; an erase in progress loses words or most of one.
    let erasing = a != b
        && b.split_last().is_some_and(|(cut, whole)| {
            a.len() >= b.len()
                && a.starts_with(whole)
                && a.get(whole.len()).is_some_and(|word| {
                    word.starts_with(cut.as_str())
                        && (a.len() > b.len() || cut.chars().count() * 2 < word.chars().count())
                })
        });
    if erasing || a.is_empty() {
        return false;
    }
    if bounded {
        return true;
    }
    // Each kept word counts once: "Yes yes" → "Yes please" keeps one.
    let mut left = b.clone();
    let shared = a
        .iter()
        .filter(|w| {
            left.iter()
                .position(|x| x == *w)
                .map(|i| left.swap_remove(i))
                .is_some()
        })
        .count() as f64;
    shared >= a.len() as f64 * 0.35
        || (a.len() <= 3 && distance(&a.join(" "), &b.join(" ")) <= 0.6)
        // A short technical fix ("point oeuvre" → ".env"): the validator decides.
        || (a.len() <= 3 && b.len() <= 3 && no_real_word(kept))
}

/// The same words as `inserted` but the last one cut short ("Raycast").
pub fn cut_short(inserted: &str, kept: &str) -> bool {
    let (a, b) = (plain_words(inserted), plain_words(kept));
    match (a.split_last(), b.split_last()) {
        (Some((x, a)), Some((y, b))) => a == b && x != y && x.starts_with(y.as_str()),
        _ => false,
    }
}

/// Longest text sent to the judge and the validator (Willow's filter).
pub(super) const JUDGED_CHARS: usize = 4_000;

/// Plan 3, rule 16: a kept text worth a judge's or validator's call. Blanks
/// alone are no correction (Gmail merging blank lines), and a text longer
/// than [`JUDGED_CHARS`] is not sent.
pub fn worth_judging(inserted: &str, kept: &str) -> bool {
    let solid = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    solid(inserted) != solid(kept)
        && inserted.chars().count() <= JUDGED_CHARS
        && kept.chars().count() <= JUDGED_CHARS
}

/// Plan 3, rule 5: every copy of `wanted` in `text` with blanks ignored on
/// both sides (claude.ai drops pasted new lines, a terminal wraps a line, a
/// TUI pads its frame), as ranges of `text`, whose blanks stay as they are.
pub fn find_ignoring_blanks(text: &str, wanted: &str) -> Vec<std::ops::Range<usize>> {
    let wanted: String = wanted.chars().filter(|c| !c.is_whitespace()).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    // `text` without blanks, and where each of its bytes starts and ends in `text`.
    let mut solid = String::new();
    let mut at: Vec<(usize, usize)> = Vec::new();
    for (i, c) in text.char_indices().filter(|(_, c)| !c.is_whitespace()) {
        solid.push(c);
        at.extend(std::iter::repeat_n((i, i + c.len_utf8()), c.len_utf8()));
    }
    // Overlapping copies count too: "go go" is twice in "go go go". Past 50
    // the text is too repetitive to tell them apart: stop there.
    let mut found = Vec::new();
    let mut from = 0;
    while found.len() < 50 {
        let Some(i) = solid[from..].find(&wanted) else {
            break;
        };
        let s = from + i;
        found.push(at[s].0..at[s + wanted.len() - 1].1);
        from = s + solid[s..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// Where the pasted text sits in a reading of the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Located {
    /// Wispr's anchors: the whole text before and after it.
    Found(String, String),
    Missing,
    /// Several copies, none told apart by the text around it.
    Ambiguous,
}

fn last_chars(s: &str, n: usize) -> &str {
    let skip = s.chars().count().saturating_sub(n);
    &s[s.char_indices().nth(skip).map_or(s.len(), |(i, _)| i)..]
}

fn first_chars(s: &str, n: usize) -> &str {
    &s[..s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)]
}

/// Wispr's anchors for the pasted text once it shows up in the field: its
/// only copy, or the one between the text read around the caret at release
/// (plan 3, rule 6: `before`, `after`; blanks at the joins don't count).
/// Every copy of `wanted` as is, or else with blanks ignored: an exact copy
/// is never hidden by a rebuilt one ("Open AI" scrolled above "OpenAI").
pub(super) fn copies(text: &str, wanted: &str) -> Vec<std::ops::Range<usize>> {
    let exact: Vec<_> = text
        .match_indices(wanted)
        .filter(|_| !wanted.is_empty())
        .map(|(i, m)| i..i + m.len())
        .collect();
    if exact.is_empty() {
        find_ignoring_blanks(text, wanted)
    } else {
        exact
    }
}

pub fn locate(text: &str, inserted: &str, before: &str, after: &str) -> Located {
    let at = copies(text, inserted);
    let (b, a) = (before.trim_end(), after.trim_start());
    let before_fits = |r: &std::ops::Range<usize>| text[..r.start].trim_end().ends_with(b);
    let after_fits = |r: &std::ops::Range<usize>| text[r.end..].trim_start().starts_with(a);
    let fits = |r: &&std::ops::Range<usize>| before_fits(r) && after_fits(r);
    // One side still there, not empty: enough for a single copy.
    let one_side = |r: &std::ops::Range<usize>| {
        (!b.is_empty() && before_fits(r)) || (!a.is_empty() && after_fits(r))
    };
    let r = match at.as_slice() {
        [] => return Located::Missing,
        // One copy as pasted: taken, as before plan 3. Found only with blanks
        // ignored, text around it must still be there ("therapist").
        [r] if &text[r.clone()] == inserted || fits(&r) || one_side(r) => r,
        [_] => return Located::Missing,
        _ => match at.iter().filter(fits).collect::<Vec<_>>().as_slice() {
            [r] => *r,
            _ => return Located::Ambiguous,
        },
    };
    Located::Found(text[..r.start].to_string(), text[r.end..].to_string())
}

/// A heard form that can't be an ordinary word: a capital after its first
/// char, a digit or `_` ("RandyFlow", "jf2"), or a word missing from the
/// lexicon ("corvanti"; never "cloud", EX-4).
pub(super) fn no_real_word(form: &str) -> bool {
    form.chars().skip(1).any(char::is_uppercase)
        || form.chars().any(|c| c.is_ascii_digit() || c == '_')
        || form.split(' ').any(|w| !crate::lexicon::is_common(w))
}

/// Chars kept on each side of a terminal dictation as its anchors.
const TERMINAL_ANCHOR: usize = 200;

/// The anchors of a terminal dictation in the tail of its buffer: up to 200
/// chars each side of its only occurrence. Twice or more (scrollback, output
/// printed since): ambiguous (spec R6, anchor_ambiguous).
pub fn locate_tail(text: &str, inserted: &str) -> Located {
    match copies(text, inserted).as_slice() {
        [] => Located::Missing,
        [r] => Located::Found(
            last_chars(&text[..r.start], TERMINAL_ANCHOR).to_string(),
            first_chars(&text[r.end..], TERMINAL_ANCHOR).to_string(),
        ),
        _ => Located::Ambiguous,
    }
}

/// A terminal dictation's region in a tail read: after the only occurrence of
/// `before`, up to `after`, or the `lines` the dictation took when it was
/// found if nothing followed it, so output printed below never joins it.
pub fn region_near<'a>(text: &'a str, before: &str, after: &str, lines: usize) -> Option<&'a str> {
    // Without a before-anchor, output scrolled into place could pass for the
    // dictation (spec R6): the region can't be trusted.
    // Blanks don't count: a TUI pads its frame to the text's new length.
    let start = match text.match_indices(before).count() {
        1 => text.find(before)? + before.len(),
        0 => match find_ignoring_blanks(text, before).as_slice() {
            [r] => r.end,
            _ => return None,
        },
        _ => return None,
    };
    let rest = &text[start..];
    let end = if after.trim().is_empty() {
        rest.match_indices('\n')
            .nth(lines.max(1) - 1)
            .map_or(rest.len(), |(i, _)| i)
    } else {
        // As is first: a word of the dictation never passes for the text after it.
        match rest.find(after) {
            Some(i) => i,
            None => find_ignoring_blanks(rest, after).first()?.start,
        }
    };
    Some(rest[..end].trim()).filter(|r| !r.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_copy_between_its_anchors_is_chosen() {
        let text = "Merci.\nBlabla.\nMerci.\nFin.";
        assert_eq!(
            locate(text, "Merci.", "Merci.\nBlabla.\n", "\nFin."),
            Located::Found("Merci.\nBlabla.\n".into(), "\nFin.".into())
        );
        // Neither copy sits between the anchors read at release.
        assert_eq!(locate(text, "Merci.", "Autre.", ""), Located::Ambiguous);
        assert_eq!(locate(text, "Absent.", "", ""), Located::Missing);
        // One copy: taken, as before plan 3.
        assert_eq!(
            locate("Salut Quinn.", "Salut Quinn.", "x", "y"),
            Located::Found(String::new(), String::new())
        );
    }

    #[test]
    fn finds_the_pasted_text_despite_a_narrow_no_break_space() {
        let pasted = unify("est-il meilleur entre Gemma et Quen\u{202f}?");
        let field = unify("Concernant le benchmark, est-il meilleur entre Gemma et Quen ?");
        assert!(matches!(
            locate(&field, &pasted, "", ""),
            Located::Found(..)
        ));
        assert_eq!(unify("l\u{2019}apprentissage"), "l'apprentissage");
    }

    #[test]
    fn explains_a_mismatch_without_the_text() {
        let m = mismatch("Bonjour Adrien, ça va", "Bonjour Adryen, ça va");
        assert!(m.contains("same for 11 chars"), "{m}");
        // The kinds of the two chars, never the chars (Codex review of task 4).
        assert!(m.contains("pasted letter vs field letter"), "{m}");
        assert!(!m.contains("U+"), "{m}");
        assert!(!m.contains("Bonjour"));
    }

    #[test]
    fn a_terminal_region_is_found_near_its_anchors_while_output_scrolls() {
        let before = "PS C:\\> claude\n> ";
        let after = "\n  ? for shortcuts";
        let field = format!("old output\nmore output\n{before}merci Jev{after}");
        assert_eq!(region_near(&field, before, after, 1), Some("merci Jev"));
    }

    #[test]
    fn an_ambiguous_terminal_anchor_ends_the_observation() {
        assert_eq!(region_near("> a\n> merci Jev\n?", "> ", "\n?", 1), None);
    }

    #[test]
    fn an_empty_after_anchor_takes_as_many_lines_as_were_pasted() {
        assert_eq!(
            region_near("out\n> merci Jev", "out\n> ", "", 1),
            Some("merci Jev")
        );
        // Output printed after the dictation is never part of the region.
        assert_eq!(
            region_near("out\n> merci Jev\nCompiling handy", "out\n> ", "", 1),
            Some("merci Jev")
        );
    }

    #[test]
    fn an_empty_before_anchor_never_makes_a_terminal_region() {
        // Pasted at the very start of the read: scrolled output could take its
        // place under the same after-anchor, so the region can't be trusted.
        assert_eq!(
            region_near(
                "merci Jev
footer",
                "",
                "
footer",
                1
            ),
            None
        );
    }

    #[test]
    fn two_empty_anchors_never_make_a_region() {
        assert_eq!(region_near("anything printed", "", "", 1), None);
    }

    #[test]
    fn the_terminal_dictation_must_appear_once_in_the_tail() {
        assert_eq!(
            locate_tail("out\n> merci Jeff", "merci Jeff"),
            Located::Found("out\n> ".into(), String::new())
        );
        // Twice (scrollback, or output printed after the paste): abandon, spec R6.
        assert_eq!(
            locate_tail("> merci Jeff\nok\n> merci Jeff", "merci Jeff"),
            Located::Ambiguous
        );
        // Anchors keep at most 200 chars on each side.
        let long = format!("{}> merci Jeff", "x".repeat(500));
        let Located::Found(b, _) = locate_tail(&long, "merci Jeff") else {
            panic!("not found")
        };
        assert_eq!(b.chars().count(), 200);
    }

    /// Plan 3, task 3: the terminal wraps a long line on screen.
    #[test]
    fn a_wrapped_terminal_line_is_found() {
        let pasted = "je veux que tu fasses le plan correctement";
        let tail = "PS> claude\n> je veux que tu fasses le plan\n  correctement\n? for shortcuts";
        assert_eq!(
            locate_tail(tail, pasted),
            Located::Found("PS> claude\n> ".into(), "\n? for shortcuts".into())
        );
    }

    #[test]
    fn a_wrapped_terminal_line_is_kept_whole() {
        let tail = "out\n> je veux le plan\n  correctement\nCompiling handy";
        assert_eq!(
            region_near(tail, "out\n> ", "", 2),
            Some("je veux le plan\n  correctement")
        );
        // A fix that shortens it never pulls the output below into it.
        assert_eq!(
            region_near("out\n> merci Jef\nCompiling handy", "out\n> ", "", 1),
            Some("merci Jef")
        );
    }

    #[test]
    fn blanks_are_ignored_to_find_a_text_but_kept_in_it() {
        let text = "a\n  b c";
        assert_eq!(find_ignoring_blanks(text, "a b c"), vec![0..text.len()]);
        assert_eq!(find_ignoring_blanks("x ab y ab", "a b"), vec![2..4, 7..9]);
        assert_eq!(find_ignoring_blanks("é è", "éè"), vec![0.."é è".len()]);
        assert!(find_ignoring_blanks("abc", "  ").is_empty());
    }

    /// Codex review of task 3: a copy found only with blanks ignored must sit
    /// between the anchors read at release ("therapist" is no "the rapist").
    #[test]
    fn a_copy_found_without_blanks_needs_its_anchors() {
        let (before, after) = ("Note: therapist / ", " fin.");
        assert_eq!(
            locate("Note: therapist /  fin.", "the rapist", before, after),
            Located::Missing
        );
        assert!(matches!(
            locate(
                "Note: therapist / the rapist fin.",
                "the rapist",
                before,
                after
            ),
            Located::Found(..)
        ));
    }

    /// Codex review of task 3: every copy counts, as is or wrapped, overlapping.
    #[test]
    fn every_copy_counts_in_a_terminal() {
        // A copy as pasted comes first, as before plan 3 (final review).
        assert_eq!(
            locate_tail("Open AI\n> OpenAI", "OpenAI"),
            Located::Found("Open AI\n> ".into(), String::new())
        );
        assert_eq!(
            locate_tail("> merci\n  Paul\nok\n> merci\n  Paul", "merci Paul"),
            Located::Ambiguous
        );
        assert_eq!(
            find_ignoring_blanks("go\ngo\ngo", "go go"),
            vec![0..5, 3..8]
        );
    }

    /// Codex review of task 3: the text after the dictation is matched as is
    /// first; a word of the dictation never passes for it.
    #[test]
    fn the_after_anchor_never_cuts_the_dictation() {
        assert_eq!(
            region_near("> Alpha Beta Omega\nBeta", "> ", "\nBeta", 1),
            Some("Alpha Beta Omega")
        );
    }

    /// Codex review of task 3: claude.ai's dropped new line is no correction.
    #[test]
    fn a_dropped_new_line_is_no_correction() {
        assert!(!worth_judging(
            "Bonjour Paul,\nMerci pour ton retour.",
            "Bonjour Paul,Merci pour ton retour."
        ));
    }

    /// Codex review of the fixes: one anchor changed during the rewrite, the
    /// other still there, and claude.ai dropped the new line.
    #[test]
    fn one_anchor_still_there_finds_a_copy_without_blanks() {
        let field = "Note finale. Bonjour Paul,Merci pour ton retour. Fin du brouillon.";
        assert!(matches!(
            locate(
                field,
                "Bonjour Paul,\nMerci pour ton retour.",
                "Note initiale. ",
                " Fin du brouillon."
            ),
            Located::Found(..)
        ));
    }

    /// Codex review of the fixes: a before-anchor ending on a new line.
    #[test]
    fn a_terminal_anchor_ending_on_a_new_line_keeps_the_dictation() {
        assert_eq!(
            region_near("out\n>\nmerci Jev", "out\n>\n", "", 1),
            Some("merci Jev")
        );
    }

    /// Codex review of the fixes: a field of one repeated char stays cheap.
    #[test]
    fn a_repetitive_field_is_searched_fast() {
        let (field, pasted) = ("a".repeat(50_000), "a".repeat(25_000));
        let started = Instant::now();
        assert!(find_ignoring_blanks(&field, &pasted).len() > 1);
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "{:?}",
            started.elapsed()
        );
    }

    /// Plan 3, rule 4: the 17 wrong kept texts of 24/11 are refused, real
    /// corrections and a largely rewritten mail are kept.
    #[test]
    fn plausible_keeps_corrections_and_refuses_other_texts() {
        let mail = "Bonjour à tous, ".repeat(35);
        for (inserted, kept, expected) in [
            ("Je veux.", mail.as_str(), false),
            (
                "Et pourquoi as-tu besoin d'un workflow ?",
                "Ask Codex to do anything",
                false,
            ),
            ("Alors je vais utiliser Kubernetes.", "a", false),
            (
                "Je vais utiliser Langfuse pour ça.",
                "Je vais utiliser",
                false,
            ),
            ("Comment va Yonathan ?", "", false),
            ("Cloud code", "Claude code", true),
            ("Grok", "Groq", true),
            (
                "dis-moi quels modes existent",
                "dis-moi quels mods existent",
                true,
            ),
            (
                "Bonjour Stéphane, je parle des clients et du prix.",
                "Bonjour Stefan, je parle des clients et des tarifs élevés.",
                true,
            ),
            ("Bonjour,  je viens.", "Bonjour, je viens.", true),
            // Real kept texts (n° 316, 398): only the final dot went.
            ("Codex.", "Codex", true),
            (
                "de comprendre ce qui se passe.",
                "de comprendre ce qui se passe",
                true,
            ),
            ("Je vais utiliser Langfuse pour ça.", "Je vais util", false),
            // Final review: a short technical fix the validator knows.
            ("point oeuvre", ".env", true),
            ("Oui.", "Message", false),
            // Codex review of task 1.
            ("Hello world again", "Hello, wor", false),
            // 29/11, claude.ai: a word shortened by a fix is no erase.
            (
                "un outil qui s'appelle Raycaster.",
                "un outil qui s'appelle Raycast.",
                true,
            ),
            (
                "Je vais utiliser Langfuse pour ça.",
                "Je vais utiliser Langfuse pour ç",
                true,
            ),
            ("Je vais utiliser Langfuse.", "Je vais utiliser La", false),
            ("👍", "ok", false),
            ("Yes yes send this", "Yes please close it", false),
            ("👍", "👍", true),
            ("!", "!", true),
            (
                "well\u{2011}known facts matter here",
                "well-known evidence helps us",
                true,
            ),
        ] {
            assert_eq!(
                plausible(inserted, kept, false),
                expected,
                "{inserted:?} → {kept:?}"
            );
        }
    }

    /// Plan 3, rule 16: Gmail or Slack merging blank lines is no correction.
    #[test]
    fn whitespace_only_is_not_a_correction() {
        assert!(!worth_judging(
            "Bonjour,  je viens.\n\nMerci.",
            "Bonjour, je viens.\nMerci. "
        ));
        assert!(worth_judging("Bonjour Stéphane.", "Bonjour Stefan."));
        // Too long to send to the judge or the validator.
        let long = "mot ".repeat(1_100);
        assert!(!worth_judging(&long, &format!("{long} fin")));
    }
}
