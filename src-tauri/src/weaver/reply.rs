//! The model's answer: `<texte titre="…">…</texte>`, then one remark at most.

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
    let s = stream_so_far.trim_start();
    if "<think>".starts_with(s) {
        return Reply::default();
    }
    let s = crate::actions::strip_think_block(s);
    let Some((before, rest)) = s.split_once(OPEN) else {
        return Reply {
            remark: without_partial(s, OPEN).trim().to_string(),
            ..Default::default()
        };
    };
    let Some((attributes, body)) = rest.split_once('>') else {
        return Reply::default();
    };
    let title = attributes
        .split_once("titre=\"")
        .and_then(|(_, t)| t.split('"').next())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let (text, after) = match body.split_once(CLOSE) {
        Some((text, after)) => (text, Some(after)),
        None => (without_partial(body, CLOSE), None),
    };
    let text = Some(text.trim().to_string()).filter(|t| !t.is_empty());
    let after = after.unwrap_or_default();
    let after = after.split(OPEN).next().unwrap_or_default();
    Reply {
        complete: text.is_some() && body.contains(CLOSE),
        title,
        text,
        remark: [before.trim(), without_partial(after, OPEN).trim()]
            .join(" ")
            .trim()
            .to_string(),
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
}
