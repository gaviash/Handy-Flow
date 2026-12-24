//! The model's answer: `<texte titre="…">…</texte>`, then one remark at most.

use once_cell::sync::Lazy;
use regex::Regex;

/// What can be shown of an answer, finished or not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub title: Option<String>,
    pub text: Option<String>,
    pub remark: String,
    /// The text's closing tag came: it may be pasted.
    pub complete: bool,
}

const OPEN: &str = "<texte";
const CLOSE: &str = "</texte>";

pub fn parse(stream_so_far: &str) -> Reply {
    static TAG: Lazy<Regex> =
        Lazy::new(|| Regex::new(r#"<texte(?:\s+titre="([^"]*)")?\s*>"#).expect("valid regex"));
    // The start of a tag still coming, its title maybe open.
    static COMING: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r#"<texte(?:\s+(?:t[a-z]*(?:=(?:"[^"]*"?)?)?)?)?\s*$"#).expect("valid regex")
    });
    let s = stream_so_far.trim_start();
    let s = match s {
        _ if s.starts_with("<think>") => crate::actions::strip_think_block(s),
        _ => s,
    };
    if "<think>".starts_with(s) {
        return Reply::default();
    }
    let hidden = |s: &str| {
        let s = COMING.find(s).map_or(s, |m| &s[..m.start()]);
        without_partial(s, OPEN).trim().to_string()
    };
    let Some(tag) = TAG.captures(s) else {
        return Reply {
            remark: hidden(s),
            ..Default::default()
        };
    };
    let whole = tag.get(0).expect("the match itself").range();
    let body = &s[whole.end..];
    let (text, after) = match body.split_once(CLOSE) {
        Some((text, after)) => (text, Some(after)),
        None => (without_partial(body, CLOSE), None),
    };
    // The first line keeps its indent: it may be code.
    let text = text.trim_start_matches(['\r', '\n']).trim_end();
    let text = (!text.trim().is_empty()).then(|| text.to_string());
    let complete = text.is_some() && after.is_some();
    let after = after.unwrap_or_default();
    let after = TAG.find(after).map_or(after, |m| &after[..m.start()]);
    Reply {
        title: tag
            .get(1)
            .map(|t| t.as_str().trim().to_string())
            .filter(|t| !t.is_empty()),
        text,
        remark: format!("{} {}", s[..whole.start].trim(), hidden(after))
            .trim()
            .to_string(),
        complete,
    }
}

/// `s` without the start of `tag` it may end with.
fn without_partial<'a>(s: &'a str, tag: &str) -> &'a str {
    (1..tag.len())
        .rev()
        .find_map(|n| s.strip_suffix(&tag[..n]))
        .unwrap_or(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_answer_gives_its_text_title_and_remark() {
        let r = parse("<texte titre=\"Réponse à Bérénice\">\nBonjour,\n\nJeudi me va.\n</texte>\nJ'ai supposé que c'était le matin.");
        assert_eq!(r.title.as_deref(), Some("Réponse à Bérénice"));
        assert_eq!(r.text.as_deref(), Some("Bonjour,\n\nJeudi me va."));
        assert_eq!(r.remark, "J'ai supposé que c'était le matin.");
        assert!(r.complete);
    }

    #[test]
    fn no_closing_tag_is_not_complete() {
        let r = parse("<texte titre=\"x\">Bonjour,\nJeudi");
        assert_eq!(r.text.as_deref(), Some("Bonjour,\nJeudi"));
        assert!(!r.complete);
    }

    #[test]
    fn a_partial_tag_is_hidden() {
        for (stream, shown) in [
            ("<tex", None),
            ("<texte titre=\"Rép", None),
            ("<texte>Jeudi me va.</tex", Some("Jeudi me va.")),
            ("<texte>Jeudi me va.<", Some("Jeudi me va.")),
            ("<texte>si a < b alors", Some("si a < b alors")),
        ] {
            let r = parse(stream);
            assert_eq!(r.text.as_deref(), shown, "{stream}");
            assert_eq!(r.remark, "", "{stream}");
            assert!(!r.complete);
        }
    }

    #[test]
    fn two_texts_keep_the_first() {
        let r = parse("<texte>un</texte>\n<texte>deux</texte>");
        assert_eq!(r.text.as_deref(), Some("un"));
        assert!(r.complete);
        assert_eq!(r.remark, "");
    }

    #[test]
    fn no_tag_gives_only_a_remark() {
        let r = parse("Je ne peux pas faire ça.");
        assert_eq!(
            r,
            Reply {
                remark: "Je ne peux pas faire ça.".into(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn an_empty_text_is_never_complete() {
        assert!(!parse("<texte> \n</texte>").complete);
    }

    #[test]
    fn an_open_think_block_is_never_shown() {
        assert_eq!(
            parse("<think>il veut <texte>rien</texte>"),
            Reply::default()
        );
        let r = parse("<think>hmm</think><texte>Oui.</texte>");
        assert_eq!(r.text.as_deref(), Some("Oui."));
        assert_eq!(parse("<thi"), Reply::default());
    }

    // Codex, lot 1.

    #[test]
    fn only_our_tag_opens_a_text() {
        assert!(!parse("<texte-exemple>Brouillon</texte>").complete);
        let r = parse("<texte titre=\"A > B\">Bonjour</texte>");
        assert_eq!(
            (r.title.as_deref(), r.text.as_deref()),
            (Some("A > B"), Some("Bonjour"))
        );
        assert_eq!(parse("<texte titre=\"A > B"), Reply::default());
    }

    #[test]
    fn code_keeps_its_first_indent() {
        assert_eq!(
            parse("<texte>\n    if x:\n        y\n</texte>")
                .text
                .as_deref(),
            Some("    if x:\n        y")
        );
    }

    #[test]
    fn a_second_thought_is_hidden_from_its_first_letter() {
        assert_eq!(parse("<think>ok</think><thi"), Reply::default());
    }
}
