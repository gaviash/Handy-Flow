//! Where a draft goes: what must still be true to paste it, and which draft
//! may be changed by a new request. Pure.

use crate::context::conversation::Conversation;
use crate::context::{Capture, Field};
use crate::settings::{AppSettings, ClipboardHandling, PasteMethod};
use once_cell::sync::Lazy;
use regex::Regex;

/// The field a request was made in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub window: isize,
    pub host: Option<String>,
    /// UIA id of the field; some apps give none.
    pub element: Vec<i32>,
    pub title: String,
    pub field: String,
}

impl Place {
    pub fn of(c: &Capture) -> Self {
        Self {
            window: c.window,
            host: c.host.clone(),
            element: c.element.clone(),
            title: plain_title(&c.title),
            field: c.field_label.clone(),
        }
    }

    /// Whether its window is still titled so.
    pub fn titled(&self, title: &str) -> bool {
        self.title == plain_title(title)
    }

    pub fn same(&self, other: &Self) -> bool {
        self.window != 0
            && self.window == other.window
            && self.host == other.host
            && self.title == other.title
            && self.element == other.element
            && (!self.element.is_empty() || self.field == other.field)
    }
}

/// Without the unread counts, which change by themselves.
fn plain_title(title: &str) -> String {
    static COUNT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s*\(\d+\+?\)").expect("valid regex"));
    COUNT.replace_all(title, "").trim().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Moved,
    Private,
    /// The text to replace is no longer the one selected.
    Selection,
}

/// Whether the draft may go in now. A field whose caret can't be read (Google
/// Docs) is no obstacle.
pub fn can_paste(
    place: &Place,
    replaces: &str,
    now: &Capture,
    selected: &str,
) -> Result<(), Refusal> {
    if now.sensitive || now.excluded {
        return Err(Refusal::Private);
    }
    if !place.same(&Place::of(now)) {
        return Err(Refusal::Moved);
    }
    if replaces.trim() != selected.trim() {
        return Err(Refusal::Selection);
    }
    Ok(())
}

/// The draft without what is already typed before the cursor.
pub fn not_yet_typed(draft: &str, before: &str) -> String {
    let typed: Vec<&str> = before.split_whitespace().collect();
    let words: Vec<&str> = draft.split_whitespace().collect();
    let known = (1..words.len())
        .rev()
        .find(|&n| typed.ends_with(&words[..n]))
        .unwrap_or(0);
    let mut rest = draft;
    for word in &words[..known] {
        rest = rest.trim_start().strip_prefix(word).unwrap_or(rest);
    }
    if known > 0 && before.ends_with(char::is_whitespace) {
        rest = rest.trim_start();
    }
    rest.to_string()
}

/// A paste that never submits, adds nothing and leaves nothing.
pub fn draft_settings(mut s: AppSettings, terminal: bool) -> AppSettings {
    s.auto_submit = false;
    s.append_trailing_space = false;
    s.clipboard_handling = ClipboardHandling::DontModify;
    s.paste_method = match s.paste_method {
        _ if terminal => PasteMethod::CtrlShiftV,
        method @ (PasteMethod::CtrlShiftV | PasteMethod::ShiftInsert) => method,
        // Typing would send at each line break, a script may press Enter, and
        // no paste would lose the draft.
        _ => PasteMethod::CtrlV,
    };
    s
}

/// A draft kept for the next request.
#[derive(Debug, Clone)]
pub struct Draft {
    pub text: String,
    pub place: Place,
    /// Which thread it was for; `None` when none was read.
    pub mark: Option<u64>,
    pub at: i64,
}

/// Tells a thread from another: its subject and its last message.
pub fn mark(c: Option<&Conversation>) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let c = c?;
    let mut h = std::hash::DefaultHasher::new();
    c.subject.hash(&mut h);
    c.messages.last().map(|m| &m.text).hash(&mut h);
    Some(h.finish())
}

/// Never from one conversation to another, nor after half an hour.
pub fn previous_for<'a>(
    draft: Option<&'a Draft>,
    here: &Place,
    mark: Option<u64>,
    now: i64,
) -> Option<&'a str> {
    draft
        .filter(|d| d.place.same(here) && d.mark == mark && (0..1_800).contains(&(now - d.at)))
        .map(|d| d.text.as_str())
}

/// What the app tells by itself is enough from here on, in characters.
const ENOUGH: usize = 400;

/// Whether the text seen on the screen is worth sending: only when the app
/// itself tells little (Google Docs draws its text). Never beside messages
/// that were read, however short: the other conversations are listed there.
pub fn needs_screen(conversation: Option<&Conversation>, field: Option<&Field>) -> bool {
    let size = |s: &str| s.trim().chars().count();
    let typed = field.map_or(0, |f| size(&f.before) + size(&f.after));
    conversation.is_none() && typed < ENOUGH
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::conversation::{Message, Origin, Who};

    fn here() -> Capture {
        Capture {
            process: "chrome".into(),
            title: "Boîte (3) - Gmail".into(),
            host: Some("mail.google.com".into()),
            window: 7,
            element: vec![4, 2],
            field_label: "Corps du message".into(),
            password_checked: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_same_field_is_the_same_place_whatever_is_unread() {
        let place = Place::of(&here());
        let mut c = here();
        c.title = "Boîte (12) - Gmail".into();
        assert!(place.titled(&c.title) && !place.titled("Banque"));
        assert!(place.same(&Place::of(&c)));
        type Change = fn(&mut Capture);
        let changes: [Change; 4] = [
            |c| c.window = 8,
            |c| c.host = Some("evil.example".into()),
            |c| c.element = vec![4, 3],
            |c| c.title = "Autre fil - Gmail".into(),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut c = here();
            change(&mut c);
            assert!(!place.same(&Place::of(&c)), "{i}");
        }
    }

    #[test]
    fn a_field_without_an_id_is_told_by_its_label() {
        let mut a = here();
        a.element.clear();
        let mut b = a.clone();
        assert!(Place::of(&a).same(&Place::of(&b)));
        b.field_label = "Objet".into();
        assert!(!Place::of(&a).same(&Place::of(&b)));
    }

    #[test]
    fn a_canvas_editor_can_be_pasted_into() {
        let mut docs = here();
        docs.field = Some(Field {
            caret_known: false,
            ..Default::default()
        });
        assert_eq!(can_paste(&Place::of(&docs), "", &docs, ""), Ok(()));
        docs.field = None;
        assert_eq!(can_paste(&Place::of(&docs), "", &docs, ""), Ok(()));
    }

    #[test]
    fn a_draft_goes_nowhere_else_nor_in_a_private_field() {
        let place = Place::of(&here());
        let mut moved = here();
        moved.window = 9;
        assert_eq!(can_paste(&place, "", &moved, ""), Err(Refusal::Moved));
        for change in [(|c| c.sensitive = true) as fn(&mut Capture), |c| {
            c.excluded = true
        }] {
            let mut c = here();
            change(&mut c);
            assert_eq!(can_paste(&place, "", &c, ""), Err(Refusal::Private));
        }
        // No window at all is no place.
        assert_eq!(
            can_paste(&Place::default(), "", &Capture::default(), ""),
            Err(Refusal::Moved)
        );
    }

    #[test]
    fn a_changed_selection_is_not_replaced() {
        let place = Place::of(&here());
        assert_eq!(can_paste(&place, "à refaire", &here(), "à refaire"), Ok(()));
        assert_eq!(
            can_paste(&place, "à refaire", &here(), "autre"),
            Err(Refusal::Selection)
        );
        assert_eq!(
            can_paste(&place, "à refaire", &here(), ""),
            Err(Refusal::Selection)
        );
        // Writing a new text over a selection made since would delete it.
        assert_eq!(
            can_paste(&place, "", &here(), "autre"),
            Err(Refusal::Selection)
        );
    }

    #[test]
    fn what_is_already_typed_is_not_repeated() {
        assert_eq!(
            not_yet_typed("Bonjour Bérénice,\n\nJeudi me va.", "Bonjour Bérénice,\n"),
            "Jeudi me va."
        );
        assert_eq!(
            not_yet_typed("Bonjour Bérénice,\n\nJeudi.", "Objet\nBonjour Bérénice, "),
            "Jeudi."
        );
        // Nothing typed after the greeting: the draft's own break stays.
        assert_eq!(
            not_yet_typed("Bonjour Bérénice,\n\nJeudi.", "Bonjour Bérénice,"),
            "\n\nJeudi."
        );
        assert_eq!(not_yet_typed("Jeudi me va.", "Bonjour,"), "Jeudi me va.");
        assert_eq!(not_yet_typed("Oui, jeudi.", "Dit-il oui"), "Oui, jeudi.");
        assert_eq!(
            not_yet_typed("Même texte entier", "Même texte entier"),
            "Même texte entier"
        );
    }

    #[test]
    fn a_draft_paste_never_submits() {
        for method in [
            PasteMethod::Direct,
            PasteMethod::None,
            PasteMethod::ExternalScript,
            PasteMethod::CtrlV,
        ] {
            let mut s = crate::settings::get_default_settings();
            s.paste_method = method;
            s.auto_submit = true;
            s.append_trailing_space = true;
            s.reliable_paste = true;
            s.clipboard_handling = ClipboardHandling::CopyToClipboard;
            let d = draft_settings(s.clone(), false);
            assert!(!d.auto_submit && !d.append_trailing_space);
            // The user's way: it alone gives back a copied table or files.
            assert!(d.reliable_paste);
            assert_eq!(d.paste_method, PasteMethod::CtrlV);
            assert_eq!(d.clipboard_handling, ClipboardHandling::DontModify);
            assert_eq!(
                draft_settings(s, true).paste_method,
                PasteMethod::CtrlShiftV
            );
        }
        // A method the user chose for good reasons stays.
        let mut s = crate::settings::get_default_settings();
        s.paste_method = PasteMethod::ShiftInsert;
        assert_eq!(
            draft_settings(s, false).paste_method,
            PasteMethod::ShiftInsert
        );
    }

    fn thread(subject: &str, last: &str) -> Conversation {
        Conversation {
            origin: Origin::Recipe,
            subject: Some(subject.into()),
            messages: vec![Message {
                author: None,
                who: Who::Other,
                text: last.into(),
            }],
            field_inside: Some(true),
            complete: true,
        }
    }

    #[test]
    fn the_screen_helps_only_where_the_app_tells_little() {
        let field = |before: &str, caret_known| Field {
            before: before.into(),
            caret_known,
            ..Default::default()
        };
        // Google Docs: nothing, or an invisible helper field.
        assert!(needs_screen(None, None));
        assert!(needs_screen(None, Some(&field("", true))));
        assert!(needs_screen(None, Some(&field("Bonjour,", true))));
        // Word tells its text.
        assert!(!needs_screen(None, Some(&field(&"mot ".repeat(200), true))));
        assert!(!needs_screen(Some(&thread("A", "Jeudi ?")), None));
        // A new message in front of a thread: the page is about something else.
        let mut behind = thread("A", "Jeudi ?");
        behind.field_inside = Some(false);
        assert!(!needs_screen(Some(&behind), None));
    }

    #[test]
    fn a_draft_never_crosses_conversations() {
        let (a, b) = (
            mark(Some(&thread("A", "Jeudi ?"))),
            mark(Some(&thread("B", "Jeudi ?"))),
        );
        assert!(a.is_some() && a != b);
        assert_ne!(a, mark(Some(&thread("A", "Vendredi ?"))));
        assert_eq!(mark(None), None);
        let place = Place::of(&here());
        let draft = Draft {
            text: "brouillon".into(),
            place: place.clone(),
            mark: a,
            at: 1_000,
        };
        let get = |place: &Place, mark, now| previous_for(Some(&draft), place, mark, now);
        assert_eq!(get(&place, a, 1_000 + 1_799), Some("brouillon"));
        assert_eq!(get(&place, b, 1_001), None);
        assert_eq!(get(&place, None, 1_001), None);
        assert_eq!(get(&place, a, 1_000 + 1_800), None);
        let mut other = here();
        other.window = 9;
        assert_eq!(get(&Place::of(&other), a, 1_001), None);
        assert_eq!(previous_for(None, &place, a, 1_001), None);
    }
}
