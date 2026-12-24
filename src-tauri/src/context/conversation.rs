//! Plan 9: the conversation on screen. Known apps have a recipe (messages and
//! their authors); anywhere else, the text around the field. Pure: the tree is
//! a trait, `windows.rs` gives the real one. What is read here never goes to
//! the disk, the log or the speech model.

use super::Content;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Link,
    ListItem,
    /// A table's row, or a grid's.
    Row,
    /// A table's cell; a grid's is a `Group`.
    Cell,
    Group,
    Button,
    /// A field someone types in.
    Edit,
    Document,
    Dialog,
    /// Menus, toolbars, tabs, navigation: nothing inside is a message.
    Chrome,
    Other,
}

/// Left, top, right, bottom.
pub type Rect = (i32, i32, i32, i32);

/// One element of the page.
pub trait Node: Clone {
    fn kind(&self) -> Kind;
    fn name(&self) -> String;
    fn automation_id(&self) -> String;
    fn class(&self) -> String;
    /// ARIA role, never translated.
    fn role(&self) -> String;
    fn is_password(&self) -> bool;
    fn parent(&self) -> Option<Self>;
    fn first_child(&self) -> Option<Self>;
    fn last_child(&self) -> Option<Self>;
    fn next(&self) -> Option<Self>;
    fn prev(&self) -> Option<Self>;
    fn same(&self, other: &Self) -> bool;
    /// Where it is on the screen; `None` when it isn't shown.
    fn rect(&self) -> Option<Rect>;
}

/// Every given part must match. `automation_id` takes one `*`; `class` is
/// looked for inside the class list.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Selector {
    pub control: Option<Kind>,
    pub role: Option<String>,
    pub automation_id: Option<String>,
    pub class: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    /// One element per message.
    Item(Selector),
    /// A heading names the author and opens a message.
    Heading(Selector),
}

#[derive(Debug, Clone, Deserialize)]
pub struct Recipe {
    pub app: String,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub processes: Vec<String>,
    pub scope: Option<Selector>,
    /// The field must be in here, or the thread isn't what the user answers.
    pub field_in: Option<Selector>,
    pub message: Split,
    pub author: Option<Selector>,
    pub subject: Option<Selector>,
    #[serde(default)]
    pub skip: Vec<Selector>,
    #[serde(default)]
    pub newest_first: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Recipes {
    /// How apps name the user in their own messages.
    pub mine: Vec<String>,
    pub recipes: Vec<Recipe>,
}

pub static BUILT_IN: Lazy<Recipes> =
    Lazy::new(|| serde_json::from_str(include_str!("recipes.json")).expect("valid recipes"));

/// Who the user is, to tell their messages from the others'.
#[derive(Debug, Clone, Default)]
pub struct Me {
    pub user_name: String,
    /// The window title: Gmail shows the account's address there.
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Me,
    Other,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub author: Option<String>,
    pub who: Who,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Recipe,
    /// The text around the field. `above`: its end is what's nearest.
    Zone {
        above: bool,
    },
}

/// Messages from the oldest to the newest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub origin: Origin,
    pub subject: Option<String>,
    pub messages: Vec<Message>,
    /// `None`: no field has the focus.
    pub field_inside: Option<bool>,
    pub complete: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub nodes: usize,
    pub chars: usize,
    pub time: Duration,
}

pub const LIMITS: Limits = Limits {
    nodes: 1_500,
    chars: 12_000,
    time: Duration::from_secs(3),
};

/// The page and the field being typed in, with its text (the draft).
pub struct Page<'a, N> {
    pub doc: &'a N,
    pub field: Option<&'a N>,
    pub draft: &'a str,
}

/// A zone with less text than this is a label, not a conversation.
const ENOUGH: usize = 200;
/// Read when no field has the focus.
const NO_FIELD_CHARS: usize = 6_000;
/// Messages read at most, the newest.
const MESSAGES: usize = 30;
/// Deepest element read (web pages nest a lot).
const DEPTH: usize = 80;

impl Selector {
    fn matches<N: Node>(&self, n: &N) -> bool {
        self.control.is_none_or(|k| n.kind() == k)
            && self.role.as_ref().is_none_or(|r| n.role() == *r)
            && self.class.as_ref().is_none_or(|c| n.class().contains(c))
            && self.automation_id.as_ref().is_none_or(|want| {
                let id = n.automation_id();
                match want.split_once('*') {
                    Some((start, end)) => {
                        id.len() >= want.len() - 1 && id.starts_with(start) && id.ends_with(end)
                    }
                    None => id == *want,
                }
            })
    }
}

/// One bounded walk of the page: what it may still read, and what it leaves out.
struct Walk<'a, N> {
    nodes: usize,
    chars: usize,
    until: Instant,
    complete: bool,
    field: Option<&'a N>,
    draft: &'a str,
    skip: Vec<&'a Selector>,
    heading: Option<&'a Selector>,
    /// Only texts above or below this span. Browsers drop plain blocks from
    /// the tree: a list beside the thread is only told by where it is.
    column: Option<(i32, i32)>,
}

impl<'a, N: Node> Walk<'a, N> {
    fn new(p: &Page<'a, N>, l: &Limits) -> Self {
        Self {
            nodes: l.nodes,
            chars: l.chars,
            until: Instant::now() + l.time,
            complete: true,
            field: p.field,
            draft: p.draft.trim(),
            skip: Vec::new(),
            heading: None,
            column: None,
        }
    }

    fn take(&mut self) -> bool {
        if self.nodes == 0 || self.chars == 0 || Instant::now() >= self.until {
            self.complete = false;
            return false;
        }
        self.nodes -= 1;
        true
    }

    fn left_out(&self, n: &N, kind: Kind) -> bool {
        matches!(kind, Kind::Button | Kind::Edit | Kind::Chrome)
            || n.is_password()
            || self.field.is_some_and(|f| kind != Kind::Text && n.same(f))
            || self.skip.iter().any(|s| s.matches(n))
    }

    /// The texts under `n`, nearest first when `backward`; `true` marks a
    /// heading. A container is read through its own texts, never its name: it
    /// may repeat what was left out inside.
    fn texts(&mut self, n: &N, backward: bool, depth: usize, out: &mut Vec<(String, bool)>) {
        if depth == 0 || !self.take() {
            return;
        }
        let kind = n.kind();
        if self.left_out(n, kind) {
            return;
        }
        let heading = self.heading.is_some_and(|h| h.matches(n));
        let before = out.len();
        let mut leaf = true;
        // Where the texts of each cell of a row end.
        let mut cells = Vec::new();
        if !heading {
            let mut child = if backward {
                n.last_child()
            } else {
                n.first_child()
            };
            leaf = child.is_none();
            while let Some(c) = child {
                self.texts(&c, backward, depth - 1, out);
                if kind == Kind::Row && c.kind() == Kind::Cell {
                    cells.push(out.len());
                }
                if !self.complete {
                    break;
                }
                child = if backward { c.prev() } else { c.next() };
            }
        }
        // One cell alone is no table: messages are laid out so.
        if cells.len() > 1 {
            let mut from = before;
            let mut row = Vec::new();
            for to in cells {
                let mut cell: Vec<&str> = out[from..to].iter().map(|(t, _)| t.as_str()).collect();
                if backward {
                    cell.reverse();
                }
                row.push(cell.join(" "));
                from = to;
            }
            if backward {
                row.reverse();
            }
            let said = from > before;
            // What sits between the cells, if anything, stays after them.
            let rest = out.split_off(from);
            out.truncate(before);
            if said {
                out.push((row.join(" | "), false));
            }
            out.extend(rest);
            return;
        }
        let named = match kind {
            Kind::Text => out.len() == before,
            Kind::Link | Kind::ListItem | Kind::Cell => leaf,
            _ => false,
        };
        if heading || named {
            let name = n.name();
            let mut name = name.trim().to_string();
            // Once the field's place is known, a text shown nowhere is left out.
            let aside = self
                .column
                .is_some_and(|column| n.rect().is_none_or(|r| beside(column, r)));
            if name.is_empty() || matches!(name.as_str(), "•" | "◦" | "▪") || aside {
                return;
            }
            if !self.draft.is_empty() && name.contains(self.draft) {
                return;
            }
            let size = name.chars().count();
            if size > self.chars {
                self.complete = false;
                name = if backward {
                    super::tail(&name, self.chars)
                } else {
                    super::head(&name, self.chars)
                };
            }
            self.chars = self.chars.saturating_sub(size);
            out.push((name, heading));
        }
    }

    /// Elements matching `sel`, up to `max`, nearest to the end first when
    /// `backward`; not looked into further. Never a field, nor in one.
    fn find(
        &mut self,
        n: &N,
        sel: &Selector,
        max: usize,
        backward: bool,
        depth: usize,
        out: &mut Vec<N>,
    ) {
        if depth == 0
            || !self.take()
            || n.kind() == Kind::Edit
            || self.skip.iter().any(|s| s.matches(n))
        {
            return;
        }
        if sel.matches(n) {
            if !n.is_password() {
                out.push(n.clone());
            }
            return;
        }
        let mut child = if backward {
            n.last_child()
        } else {
            n.first_child()
        };
        while let Some(c) = child {
            self.find(&c, sel, max, backward, depth - 1, out);
            if !self.complete || out.len() >= max {
                break;
            }
            child = if backward { c.prev() } else { c.next() };
        }
    }

    fn first(&mut self, n: &N, sel: &Selector) -> Option<N> {
        let mut out = Vec::new();
        self.find(n, sel, 1, false, DEPTH, &mut out);
        out.pop()
    }

    /// The messages just above the field, newest first: an app may show two
    /// threads, or one beside an empty one.
    fn above(&mut self, field: &N, sel: &Selector) -> Vec<N> {
        let mut out = Vec::new();
        let mut current = field.clone();
        for _ in 0..DEPTH {
            let mut sibling = current.prev();
            while let Some(s) = sibling {
                self.find(&s, sel, MESSAGES, true, DEPTH, &mut out);
                if !self.complete || out.len() >= MESSAGES {
                    break;
                }
                sibling = s.prev();
            }
            let Some(parent) = current.parent().filter(|_| out.is_empty() && self.complete) else {
                break;
            };
            if matches!(parent.kind(), Kind::Document | Kind::Dialog) {
                break;
            }
            current = parent;
        }
        if let Some((left, _, right, bottom)) = field.rect() {
            out.retain(|m| {
                m.rect()
                    .is_some_and(|r| !beside((left, right), r) && r.3 <= bottom)
            });
        }
        out
    }
}

/// Is it next to the column, rather than above or below? Blocks side by side
/// may share a pixel or two.
fn beside((left, right): (i32, i32), (l, _, r, _): Rect) -> bool {
    (r.min(right) - l.max(left)) * 4 < (r - l).min(right - left)
}

fn joined(texts: &[(String, bool)]) -> String {
    let lines: Vec<&str> = texts.iter().map(|(t, _)| t.as_str()).collect();
    lines.join("\n")
}

/// The author as shown, without the address next to it.
fn author_name(raw: &str) -> Option<String> {
    let name = raw.split('<').next().unwrap_or_default().trim();
    let name = if name.is_empty() { raw.trim() } else { name };
    (!name.is_empty()).then(|| name.to_string())
}

fn who(raw: &str, mine: &[String], me: &Me) -> Who {
    let author = raw.trim().to_lowercase();
    if author.is_empty() {
        return Who::Unknown;
    }
    let name = author_name(&author).unwrap_or_default();
    // Gmail: "subject - account - Gmail"; the subject may hold other addresses.
    let title = me.title.to_lowercase();
    let account = title.rsplit(" - ").nth(1).unwrap_or_default().trim();
    let own = mine.iter().any(|m| name == *m)
        || (!me.user_name.trim().is_empty() && name == me.user_name.trim().to_lowercase())
        || super::EMAIL
            .find_iter(&author)
            .any(|a| a.as_str() == account);
    if own {
        Who::Me
    } else {
        Who::Other
    }
}

/// The panel the field is in; `None` in a window opened over it.
fn panel<N: Node>(field: &N, zone: &Selector) -> Option<N> {
    let mut current = Some(field.clone());
    for _ in 0..DEPTH {
        let n = current?;
        if zone.matches(&n) {
            return Some(n);
        }
        if n.kind() == Kind::Dialog {
            return None;
        }
        current = n.parent();
    }
    None
}

/// The messages of a known app; `None` when the page shows no thread.
pub fn read_recipe<N: Node>(
    p: &Page<N>,
    r: &Recipe,
    mine: &[String],
    me: &Me,
    l: &Limits,
) -> Option<Conversation> {
    let mut walk = Walk::new(p, l);
    walk.skip = r.skip.iter().collect();
    let message = |raw: &str, text: String| Message {
        author: author_name(raw),
        who: who(raw, mine, me),
        text,
    };
    // Newest first, so that what doesn't fit is the oldest.
    let mut messages: Vec<Message> = Vec::new();
    let own = match (p.field, &r.field_in) {
        (Some(field), Some(zone)) => Some(panel(field, zone)),
        _ => None,
    };
    let scope = |walk: &mut Walk<N>| match (&own, &r.scope) {
        (Some(Some(panel)), _) => Some(panel.clone()),
        (_, Some(sel)) => walk.first(p.doc, sel),
        _ => Some(p.doc.clone()),
    };
    let mut subject = None;
    match &r.message {
        Split::Item(sel) => {
            let mut items = Vec::new();
            match (p.field, &r.field_in) {
                (Some(field), None) => items = walk.above(field, sel),
                _ => {
                    let zone = scope(&mut walk)?;
                    subject = r.subject.as_ref().and_then(|s| walk.first(&zone, s));
                    walk.find(&zone, sel, MESSAGES, !r.newest_first, DEPTH, &mut items);
                }
            }

            for item in &items {
                let author = r.author.as_ref().and_then(|sel| walk.first(item, sel));
                walk.skip.extend(&r.author);
                let mut out = Vec::new();
                walk.texts(item, false, DEPTH, &mut out);
                walk.skip.truncate(r.skip.len());
                messages.push(message(
                    &author.map(|n| n.name()).unwrap_or_default(),
                    joined(&out),
                ));
            }
        }
        Split::Heading(sel) => {
            let zone = scope(&mut walk)?;
            subject = r.subject.as_ref().and_then(|s| walk.first(&zone, s));
            walk.skip.extend(&r.subject);
            walk.heading = Some(sel);
            let mut out = Vec::new();
            walk.texts(&zone, true, DEPTH, &mut out);
            out.reverse();
            messages.extend(
                out.chunk_by(|_, next| !next.1)
                    .filter(|s| s[0].1)
                    .map(|s| message(&s[0].0, joined(&s[1..])))
                    .rev(),
            );
        }
    }
    messages.retain(|m| !m.text.is_empty());
    if messages.is_empty() {
        return None;
    }
    messages.reverse();
    Some(Conversation {
        origin: Origin::Recipe,
        subject: subject
            .map(|n| n.name().trim().to_string())
            .filter(|s| !s.is_empty()),
        messages,
        field_inside: p.field.map(|_| own.is_none_or(|panel| panel.is_some())),
        complete: walk.complete,
    })
}

/// The text around the field, whoever wrote it: the nearest zone that says
/// something, so a list of other conversations beside it is left alone.
pub fn read_zone<N: Node>(p: &Page<N>, l: &Limits) -> Option<Conversation> {
    let mut walk = Walk::new(p, l);
    let size = |t: &[(String, bool)]| t.iter().map(|(t, _)| t.chars().count()).sum::<usize>();
    // Nearest first; put back in reading order below.
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let main = |n: &N| n.role() == "main";
    match p.field {
        Some(field) => {
            walk.column = field.rect().map(|(l, _, r, _)| (l, r));
            let mut current = field.clone();
            for _ in 0..DEPTH {
                let Some(parent) = current.parent() else {
                    break;
                };
                let edge = matches!(parent.kind(), Kind::Document | Kind::Dialog) || main(&parent);
                // Beside a short conversation, at the edge, sits the list of the others.
                if edge && !(before.is_empty() && after.is_empty()) {
                    break;
                }
                let mut sibling = current.prev();
                while let Some(s) = sibling.filter(|_| walk.complete) {
                    walk.texts(&s, true, DEPTH, &mut before);
                    sibling = s.prev();
                }
                let mut sibling = current.next();
                while let Some(s) = sibling.filter(|_| walk.complete) {
                    walk.texts(&s, false, DEPTH, &mut after);
                    sibling = s.next();
                }
                if edge || !walk.complete || size(&before).max(size(&after)) >= ENOUGH {
                    break;
                }
                current = parent;
            }
        }
        None => {
            let sel = Selector {
                role: Some("main".into()),
                ..Default::default()
            };
            let root = walk.first(p.doc, &sel).unwrap_or_else(|| p.doc.clone());
            walk.chars = walk.chars.min(NO_FIELD_CHARS);
            walk.texts(&root, true, DEPTH, &mut before);
        }
    }
    before.reverse();
    // A reply is mostly written under what it answers.
    let above = size(&before) >= ENOUGH || size(&before) >= size(&after);
    let text = joined(if above { &before } else { &after });
    (!text.is_empty()).then(|| Conversation {
        origin: Origin::Zone { above },
        subject: None,
        messages: vec![Message {
            author: None,
            who: Who::Unknown,
            text,
        }],
        field_inside: p.field.map(|_| true),
        complete: walk.complete,
    })
}

/// Repeated lines, quoted messages and phone signatures leave each message.
pub fn clean(mut c: Conversation) -> Conversation {
    for m in &mut c.messages {
        let kept = clean_text(&m.text);
        if !kept.is_empty() {
            m.text = kept;
        }
    }
    c
}

fn clean_text(text: &str) -> String {
    static QUOTE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"(?i)^(?:le (?:(?:lun|mar|mer|jeu|ven|sam|dim)(?:\.|di|credi|dredi|edi|anche)? )?\d.{3,200}\ba écrit\s*:|on (?:[a-z]{3,9}\.?,? ){0,2}\d.{3,200}\bwrote:|-{2,}\s*(?:original message|message d'origine|forwarded message)\s*-{2,}|envoyé (?:de|à partir de|depuis) .{2,40}|sent from .{2,40})$",
        )
        .expect("valid regex")
    });
    static FROM: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)^(?:de|from)\s*:").expect("valid regex"));
    static SENT: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)^(?:envoyé|sent|date)\s*:").expect("valid regex"));
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut out: Vec<&str> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // The page may cut "Le …, Ada <address> a écrit :" in several texts.
        let quoted = (1..=4)
            .filter_map(|n| lines.get(i..i + n))
            .any(|part| QUOTE.is_match(&part.join(" ")));
        let headers = FROM.is_match(line)
            && lines[i + 1..]
                .iter()
                .take(3)
                .any(|next| SENT.is_match(next));
        if quoted || headers {
            break;
        }
        if !line.starts_with('>') && out.last() != Some(line) {
            out.push(line);
        }
    }
    out.join("\n")
}

/// What a dictation gets of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub text: String,
    /// `None`: nobody knows who wrote it, maybe the user.
    pub author: Option<String>,
}

const RECEIVED_HEAD: usize = 1_000;
const RECEIVED_TAIL: usize = 500;

/// The last message received, for a mail or a chat only. `has_recipe`: the app
/// is a known one, so a mail read without its recipe is a list or a new mail.
pub fn received_for(c: &Conversation, content: Content, has_recipe: bool) -> Option<Received> {
    if !matches!(
        content,
        Content::Email | Content::WorkChat | Content::PersonalChat
    ) || c.field_inside != Some(true)
    {
        return None;
    }
    let max = RECEIVED_HEAD + RECEIVED_TAIL;
    let near = |text: &str, above: bool| {
        let text = redact_received(text);
        if above {
            super::tail(&text, max)
        } else {
            super::head(&text, max)
        }
    };
    let received = match c.origin {
        Origin::Zone { .. } if has_recipe && content == Content::Email => return None,
        Origin::Zone { above } => Received {
            text: near(&c.messages.first()?.text, above),
            author: None,
        },
        Origin::Recipe => {
            let last = c.messages.iter().rev().find(|m| m.who != Who::Me)?;
            Received {
                text: head_and_tail(&redact_received(&last.text), RECEIVED_HEAD, RECEIVED_TAIL),
                author: match last.who {
                    Who::Other => last.author.as_deref().map(redact_received),
                    _ => None,
                },
            }
        }
    };
    (!received.text.trim().is_empty()).then_some(received)
}

/// The start and the end of a text too long to go whole.
pub fn head_and_tail(text: &str, head: usize, tail: usize) -> String {
    if text.chars().count() <= head + tail {
        return text.to_string();
    }
    format!(
        "{} […] {}",
        super::head(text, head),
        super::tail(text, tail)
    )
}

/// A dictation has no use for a phone number.
fn redact_received(s: &str) -> String {
    static PHONE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?:\+\d{1,3}[ .-]?(?:\(0\)[ .-]?)?\d|\b0\d)(?:[ .-]?\d{2}){4}\b|(?:\+?\b1[ .-]?)?(?:\(\d{3}\) ?|\b\d{3}[ .-])\d{3}[ .-]\d{4}\b")
            .expect("valid regex")
    });
    PHONE.replace_all(&redact_thread(s), "[phone]").into_owned()
}

/// Secrets leave a conversation; numbers a reply may need (an order, a phone)
/// stay. Stricter than `redact` on nothing, softer on plain numbers.
pub fn redact_thread(s: &str) -> String {
    static CODE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"(?ix)
            (\b(?:code|otp|pin|mot\ de\ passe|password)\b(?:\ (?:de\ |d')\w+|\ à\ usage\ unique){0,2}\s*(?:est\ le|est|is)?\s*[:=]?\s*
            |\bv[ée]rification\s*[:=]\s*)
            \b(?:\d{4,8}|\d{3}\ \d{3})\b
            |\b\d{4,8}\b(\ (?:est|is)\ (?:votre|ton|le|your|the)\b.{0,20}?\b(?:code|password)\b)",
        )
        .expect("valid regex")
    });
    static ANY_IBAN: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,4})?\b")
            .expect("valid regex")
    });
    let s = super::EMAIL.replace_all(s, "[email]");
    // Any case, so ordinary words may match: an IBAN is mostly digits.
    let s = ANY_IBAN.replace_all(&s, |c: &regex::Captures| {
        if c[0].chars().filter(char::is_ascii_digit).count() >= 10 {
            "[iban]".to_string()
        } else {
            c[0].to_string()
        }
    });
    let s = super::CARD.replace_all(&s, |c: &regex::Captures| {
        if luhn(&c[0]) {
            "[number]".to_string()
        } else {
            c[0].to_string()
        }
    });
    let s = CODE.replace_all(&s, |c: &regex::Captures| {
        let get = |i: usize| c.get(i).map_or("", |m| m.as_str());
        format!("{}[code]{}", get(1), get(2))
    });
    super::mask_tokens(&s)
}

fn luhn(number: &str) -> bool {
    let sum: u32 = number
        .chars()
        .rev()
        .filter_map(|c| c.to_digit(10))
        .enumerate()
        .map(|(i, d)| match (i % 2, d * 2) {
            (0, _) => d,
            (_, double) if double > 9 => double - 9,
            (_, double) => double,
        })
        .sum();
    sum % 10 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[derive(Default)]
    struct Spec {
        kind: Option<Kind>,
        name: String,
        id: String,
        class: String,
        role: String,
        password: bool,
        rect: Option<(i32, i32, i32, i32)>,
        children: Vec<Spec>,
    }

    fn el(kind: Kind, name: &str) -> Spec {
        Spec {
            kind: Some(kind),
            name: name.into(),
            ..Default::default()
        }
    }
    fn text(s: &str) -> Spec {
        el(Kind::Text, s)
    }
    fn group(children: Vec<Spec>) -> Spec {
        Spec {
            children,
            ..el(Kind::Group, "")
        }
    }
    fn field() -> Spec {
        el(Kind::Edit, "the field").id("field")
    }
    impl Spec {
        fn id(mut self, v: &str) -> Self {
            self.id = v.into();
            self
        }
        fn class(mut self, v: &str) -> Self {
            self.class = v.into();
            self
        }
        fn role(mut self, v: &str) -> Self {
            self.role = v.into();
            self
        }
        fn with(mut self, children: Vec<Spec>) -> Self {
            self.children = children;
            self
        }
    }

    thread_local! {
        static SIBLINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    struct Flat {
        spec: Spec,
        parent: Option<usize>,
        children: Vec<usize>,
    }
    #[derive(Clone)]
    struct Fake(Rc<Vec<Flat>>, usize);

    fn tree(root: Spec) -> Fake {
        fn add(all: &mut Vec<Flat>, mut spec: Spec, parent: Option<usize>) -> usize {
            let children = std::mem::take(&mut spec.children);
            let me = all.len();
            all.push(Flat {
                spec,
                parent,
                children: Vec::new(),
            });
            for c in children {
                let id = add(all, c, Some(me));
                all[me].children.push(id);
            }
            me
        }
        let mut all = Vec::new();
        add(&mut all, root, None);
        Fake(Rc::new(all), 0)
    }

    impl Fake {
        fn at(&self, i: usize) -> Self {
            Fake(self.0.clone(), i)
        }
        fn find(&self, id: &str) -> Self {
            self.at(self.0.iter().position(|n| n.spec.id == id).expect(id))
        }
        fn beside(&self, step: isize) -> Option<Self> {
            SIBLINGS.with(|n| n.set(n.get() + 1));
            let siblings = &self.0[self.0[self.1].parent?].children;
            let here = siblings.iter().position(|&c| c == self.1)? as isize;
            siblings
                .get(usize::try_from(here + step).ok()?)
                .map(|&i| self.at(i))
        }
    }

    impl Node for Fake {
        fn kind(&self) -> Kind {
            self.0[self.1].spec.kind.unwrap()
        }
        fn name(&self) -> String {
            self.0[self.1].spec.name.clone()
        }
        fn automation_id(&self) -> String {
            self.0[self.1].spec.id.clone()
        }
        fn class(&self) -> String {
            self.0[self.1].spec.class.clone()
        }
        fn role(&self) -> String {
            self.0[self.1].spec.role.clone()
        }
        fn is_password(&self) -> bool {
            self.0[self.1].spec.password
        }
        fn parent(&self) -> Option<Self> {
            self.0[self.1].parent.map(|i| self.at(i))
        }
        fn first_child(&self) -> Option<Self> {
            self.0[self.1].children.first().map(|&i| self.at(i))
        }
        fn last_child(&self) -> Option<Self> {
            self.0[self.1].children.last().map(|&i| self.at(i))
        }
        fn next(&self) -> Option<Self> {
            self.beside(1)
        }
        fn prev(&self) -> Option<Self> {
            self.beside(-1)
        }
        fn rect(&self) -> Option<Rect> {
            self.0[self.1].spec.rect
        }
        fn same(&self, other: &Self) -> bool {
            self.1 == other.1
        }
    }

    const LONG: &str = "Bonjour, je reviens vers toi au sujet du projet Zorblax. Est-ce que la livraison de jeudi te convient toujours, ou faut-il la décaler à la semaine prochaine ? Dis-moi ce qui t'arrange le mieux, je m'adapte sans problème de mon côté.";

    fn doc(children: Vec<Spec>) -> Fake {
        tree(el(Kind::Document, "page").with(children))
    }
    fn zone(d: &Fake, draft: &str) -> Option<Conversation> {
        let f = d.find("field");
        read_zone(
            &Page {
                doc: d,
                field: Some(&f),
                draft,
            },
            &LIMITS,
        )
    }
    fn recipe(app: &str) -> &'static Recipe {
        BUILT_IN.recipes.iter().find(|r| r.app == app).unwrap()
    }
    fn read(app: &str, d: &Fake, field: bool, user: &str) -> Option<Conversation> {
        let f = field.then(|| d.find("field"));
        let me = Me {
            user_name: user.into(),
            title: "Zorblax - ada@example.com - Gmail".into(),
        };
        read_recipe(
            &Page {
                doc: d,
                field: f.as_ref(),
                draft: "",
            },
            recipe(app),
            &BUILT_IN.mine,
            &me,
            &LIMITS,
        )
    }
    fn said(c: &Conversation) -> Vec<(Option<&str>, Who, &str)> {
        c.messages
            .iter()
            .map(|m| (m.author.as_deref(), m.who, m.text.as_str()))
            .collect()
    }

    // The zone around the field.

    #[test]
    fn nearest_text_first_then_reading_order() {
        let d = doc(vec![group(vec![
            group(vec![text("Ancien message"), text(LONG)]),
            group(vec![text("Dernier message")]),
            group(vec![field()]),
        ])]);
        let c = zone(&d, "").unwrap();
        assert_eq!(c.origin, Origin::Zone { above: true });
        assert_eq!(c.field_inside, Some(true));
        assert_eq!(
            said(&c),
            vec![(
                None,
                Who::Unknown,
                format!("Ancien message\n{LONG}\nDernier message").as_str()
            )]
        );
    }

    #[test]
    fn the_side_list_is_not_read() {
        let d = doc(vec![
            group(vec![text("Autre discussion privée")]),
            group(vec![text(LONG), field()]),
        ]);
        assert!(!zone(&d, "").unwrap().messages[0].text.contains("privée"));
    }

    #[test]
    fn a_dialog_and_the_main_area_are_never_left() {
        for edge in [el(Kind::Dialog, ""), group(vec![]).role("main")] {
            let d = doc(vec![text(LONG), edge.with(vec![text("Court"), field()])]);
            assert_eq!(zone(&d, "").unwrap().messages[0].text, "Court");
        }
    }

    #[test]
    fn a_reply_above_the_thread_reads_below() {
        let d = doc(vec![group(vec![text("À : Ada"), field(), text(LONG)])]);
        let c = zone(&d, "").unwrap();
        assert_eq!(c.origin, Origin::Zone { above: false });
        assert_eq!(c.messages[0].text, LONG);
    }

    #[test]
    fn passwords_buttons_menus_and_other_fields_are_left_out() {
        let mut secret = text("hunter2");
        secret.password = true;
        let d = doc(vec![group(vec![
            text(LONG),
            secret,
            el(Kind::Button, "Envoyer"),
            el(Kind::Chrome, "").with(vec![text("Accueil")]),
            el(Kind::Edit, "Recherche"),
            field(),
        ])]);
        assert_eq!(zone(&d, "").unwrap().messages[0].text, LONG);
    }

    #[test]
    fn a_container_is_read_through_its_own_texts() {
        let d = doc(vec![group(vec![
            el(Kind::ListItem, "Ada, Salut, 10:00").with(vec![text("Salut")]),
            el(Kind::ListItem, LONG),
            field(),
        ])]);
        assert_eq!(
            zone(&d, "").unwrap().messages[0].text,
            format!("Salut\n{LONG}")
        );
    }

    #[test]
    fn a_container_repeating_the_draft_is_dropped() {
        let d = doc(vec![group(vec![
            text(LONG),
            el(Kind::ListItem, "Brouillon : je suis d'accord, envoyer"),
            field(),
        ])]);
        assert_eq!(zone(&d, "je suis d'accord").unwrap().messages[0].text, LONG);
    }

    #[test]
    fn limits_cut_the_farthest_text() {
        let d = doc(vec![group(vec![
            text("loin"),
            text(LONG),
            text("proche"),
            field(),
        ])]);
        let f = d.find("field");
        let l = Limits { nodes: 2, ..LIMITS };
        let c = read_zone(
            &Page {
                doc: &d,
                field: Some(&f),
                draft: "",
            },
            &l,
        )
        .unwrap();
        assert_eq!(c.messages[0].text, format!("{LONG}\nproche"));
        assert!(!c.complete);
    }

    #[test]
    fn without_a_field_the_main_area_is_read() {
        let d = doc(vec![
            text("liste à côté"),
            group(vec![text(LONG)]).role("main"),
        ]);
        let c = read_zone(
            &Page {
                doc: &d,
                field: None,
                draft: "",
            },
            &LIMITS,
        )
        .unwrap();
        assert_eq!(c.field_inside, None);
        assert_eq!(c.messages[0].text, LONG);
    }

    #[test]
    fn an_empty_page_gives_nothing() {
        assert_eq!(zone(&doc(vec![group(vec![field()])]), ""), None);
    }

    #[test]
    fn the_other_column_is_not_read() {
        // As Chrome gives a page made of plain blocks: everything side by side.
        let at = |mut s: Spec, left, right| {
            s.rect = Some((left, 0, right, 20));
            s
        };
        let d = doc(vec![
            at(text("Paul : salaire confidentiel"), 66, 221), // one pixel over, as in Chrome
            at(text("•"), 210, 215),
            at(text(LONG), 210, 700),
            at(text("Hors écran").with(vec![]), 230, 400),
            at(field(), 220, 800),
        ]);
        assert_eq!(
            zone(&d, "").unwrap().messages[0].text,
            format!("{LONG}\nHors écran")
        );
    }

    // Recipes.

    fn heading(s: &str) -> Spec {
        text(s).role("heading").class("iw")
    }
    fn title(s: &str) -> Spec {
        text(s).role("heading").class("hP")
    }
    fn gmail(reply: Vec<Spec>, outside: Vec<Spec>) -> Fake {
        let mut main = vec![
            title("Livraison Zorblax"),
            heading("Bérénice Kowalczyk <berenice@example.com>"),
            text("Jeudi te va ?"),
            heading("moi"),
            text("Oui, parfait."),
            heading("Bérénice Kowalczyk"),
            text("Super, à jeudi."),
        ];
        main.extend(reply);
        let mut all = vec![
            text("Boîte de réception"),
            group(vec![]).role("main").with(main),
        ];
        all.extend(outside);
        doc(all)
    }

    #[test]
    fn a_gmail_thread_gives_its_messages_in_order() {
        let c = read(
            "gmail",
            &gmail(vec![group(vec![field()])], vec![]),
            true,
            "Ada",
        )
        .unwrap();
        assert_eq!(c.subject.as_deref(), Some("Livraison Zorblax"));
        assert_eq!(c.field_inside, Some(true));
        let b = Some("Bérénice Kowalczyk");
        assert_eq!(
            said(&c),
            vec![
                (b, Who::Other, "Jeudi te va ?"),
                (Some("moi"), Who::Me, "Oui, parfait."),
                (b, Who::Other, "Super, à jeudi.")
            ]
        );
    }

    #[test]
    fn the_draft_is_never_a_message() {
        let compose = group(vec![text("À : Bérénice"), field()]).class("aoI");
        let c = read("gmail", &gmail(vec![compose], vec![]), true, "Ada").unwrap();
        assert_eq!(c.messages.last().unwrap().text, "Super, à jeudi.");
    }

    #[test]
    fn a_new_message_over_a_thread_is_outside() {
        let compose = el(Kind::Dialog, "Nouveau message").with(vec![field()]);
        let c = read("gmail", &gmail(vec![], vec![compose]), true, "Ada").unwrap();
        assert_eq!(c.field_inside, Some(false));
        let inside = el(Kind::Dialog, "Nouveau message").with(vec![field()]);
        let c = read("gmail", &gmail(vec![inside], vec![]), true, "Ada").unwrap();
        assert_eq!(c.field_inside, Some(false));
    }

    #[test]
    fn a_message_list_gives_nothing() {
        let list = doc(vec![group(vec![]).role("main").with(vec![
            el(Kind::ListItem, "Bérénice, Livraison, Jeudi te va ?"),
            field(),
        ])]);
        assert_eq!(read("gmail", &list, true, "Ada"), None);
        assert_eq!(read("outlook", &list, true, "Ada"), None);
    }

    #[test]
    fn outlook_reads_its_reading_pane() {
        let d = doc(vec![
            el(Kind::ListItem, "Autre mail"),
            group(vec![
                text("Livraison").id("CONV_12_SUBJECT"),
                group(vec![text("Jeudi te va ?")]).class("x BS0OK y"),
                group(vec![text("Sinon vendredi.")]).class("BS0OK"),
                field(),
            ])
            .id("ReadingPaneContainerId"),
        ]);
        let c = read("outlook", &d, true, "Ada").unwrap();
        assert_eq!(c.subject.as_deref(), Some("Livraison"));
        assert_eq!(
            said(&c),
            vec![
                (None, Who::Unknown, "Jeudi te va ?"),
                (None, Who::Unknown, "Sinon vendredi.")
            ]
        );
    }

    #[test]
    fn slack_names_who_speaks() {
        let msg = |id: &str, who: &str, what: &str| {
            el(Kind::ListItem, "tout").id(id).with(vec![
                el(Kind::Button, who).class("c-message__sender_button"),
                el(Kind::Link, "10:02").class("c-timestamp"),
                text(what),
            ])
        };
        let d = doc(vec![
            group(vec![
                msg("message-list_1", "Bérénice K.", "On livre ?"),
                el(Kind::ListItem, "Aujourd'hui").id("message-list_divider"),
                msg("message-list_2", "Ada L.", "Oui."),
            ]),
            field(),
        ]);
        let c = read("slack", &d, true, "Ada L.").unwrap();
        assert_eq!(
            said(&c),
            vec![
                (Some("Bérénice K."), Who::Other, "On livre ?"),
                (Some("Ada L."), Who::Me, "Oui.")
            ]
        );
    }

    #[test]
    fn newest_first_is_put_back_in_order() {
        let mut r = recipe("outlook").clone();
        r.newest_first = true;
        let d = doc(vec![group(vec![
            group(vec![text("récent")]).class("BS0OK"),
            group(vec![text("ancien")]).class("BS0OK"),
        ])
        .id("ReadingPaneContainerId")]);
        let c = read_recipe(
            &Page {
                doc: &d,
                field: None,
                draft: "",
            },
            &r,
            &[],
            &Me::default(),
            &LIMITS,
        )
        .unwrap();
        assert_eq!(c.messages[1].text, "récent");
        assert_eq!(c.field_inside, None);
    }

    #[test]
    fn a_shared_first_name_is_not_me() {
        let who = |author: &str| {
            let d = doc(vec![group(vec![]).role("main").with(vec![
                title("Sujet"),
                heading(author),
                text("Salut"),
            ])]);
            read("gmail", &d, false, "Ada Lovelace").unwrap().messages[0].who
        };
        assert_eq!(who("Ada Martin"), Who::Other);
        assert_eq!(who("Ada"), Who::Other);
        assert_eq!(who("ada lovelace"), Who::Me);
        assert_eq!(who("A. L. <ada@example.com>"), Who::Me);
        assert_eq!(who("Vous"), Who::Me);
    }

    // Cleaning.

    fn one(text: &str) -> Conversation {
        Conversation {
            origin: Origin::Recipe,
            subject: None,
            messages: vec![Message {
                author: Some("Bérénice".into()),
                who: Who::Other,
                text: text.into(),
            }],
            field_inside: Some(true),
            complete: true,
        }
    }

    #[test]
    fn quotes_and_phone_signatures_are_removed() {
        for tail in [
            "Le lun. 3 nov. 2026 à 10:00, Ada <ada@example.com> a écrit :\nvieux texte",
            "Le lun. 3 nov. 2026 à 10:00, Ada <\nada@example.com\n> a écrit :\nvieux texte",
            "On Mon, Nov 3, 2026 at 10:00 AM Ada wrote:\nold text",
            "-----Original Message-----\nold text",
            "De : Ada\nEnvoyé : lundi\nvieux texte",
            "From: Ada\nSent: Monday\nold text",
            "> vieux texte",
            "Envoyé de mon iPhone",
            "Sent from my iPhone",
        ] {
            assert_eq!(
                clean(one(&format!("Jeudi te va ?\n{tail}"))).messages[0].text,
                "Jeudi te va ?",
                "{tail}"
            );
        }
    }

    #[test]
    fn repeated_lines_are_said_once_and_ordinary_text_stays() {
        assert_eq!(
            clean(one("Salut\nSalut\nLe rapport qu'il a écrit\nDe : rien")).messages[0].text,
            "Salut\nLe rapport qu'il a écrit\nDe : rien"
        );
        // Nothing but a quote: better kept than empty.
        assert_eq!(
            clean(one("> tout est cité")).messages[0].text,
            "> tout est cité"
        );
    }

    // What a dictation gets.

    fn msg(author: Option<&str>, who: Who, text: &str) -> Message {
        Message {
            author: author.map(Into::into),
            who,
            text: text.into(),
        }
    }
    fn thread(messages: Vec<Message>) -> Conversation {
        Conversation {
            messages,
            ..one("")
        }
    }

    #[test]
    fn my_own_last_message_is_skipped() {
        let c = thread(vec![
            msg(Some("Bérénice"), Who::Other, "Jeudi ?"),
            msg(Some("moi"), Who::Me, "Oui"),
        ]);
        let r = received_for(&c, Content::Email, true).unwrap();
        assert_eq!(
            (r.author.as_deref(), r.text.as_str()),
            (Some("Bérénice"), "Jeudi ?")
        );
        assert_eq!(
            received_for(
                &thread(vec![msg(Some("moi"), Who::Me, "Oui")]),
                Content::Email,
                true
            ),
            None
        );
    }

    #[test]
    fn unknown_authors_are_not_named() {
        let c = thread(vec![
            msg(None, Who::Unknown, "Jeudi ?"),
            msg(None, Who::Unknown, "Sinon vendredi."),
        ]);
        assert_eq!(
            received_for(&c, Content::Email, true),
            Some(Received {
                text: "Sinon vendredi.".into(),
                author: None
            })
        );
    }

    #[test]
    fn only_mails_and_chats_get_it() {
        let c = one("Jeudi ?");
        for content in [Content::Email, Content::WorkChat, Content::PersonalChat] {
            assert!(received_for(&c, content, true).is_some());
        }
        for content in [
            Content::Ai,
            Content::Code,
            Content::Document,
            Content::Other,
        ] {
            assert_eq!(received_for(&c, content, true), None);
        }
    }

    #[test]
    fn a_field_outside_the_thread_gets_nothing() {
        for inside in [Some(false), None] {
            assert_eq!(
                received_for(
                    &Conversation {
                        field_inside: inside,
                        ..one("Jeudi ?")
                    },
                    Content::Email,
                    true
                ),
                None
            );
        }
    }

    #[test]
    fn an_empty_mail_recipe_sends_nothing_but_a_chat_does() {
        let c = Conversation {
            origin: Origin::Zone { above: true },
            messages: vec![msg(None, Who::Unknown, "Jeudi ?")],
            ..one("")
        };
        assert_eq!(received_for(&c, Content::Email, true), None);
        assert!(received_for(&c, Content::Email, false).is_some());
        assert!(received_for(&c, Content::WorkChat, true).is_some());
    }

    #[test]
    fn a_long_message_keeps_its_head_and_tail() {
        let long = format!("début {} fin", "mot ".repeat(2_000));
        let r = received_for(&one(&long), Content::Email, true).unwrap();
        assert!(r.text.starts_with("début") && r.text.ends_with("fin") && r.text.contains(" […] "));
        assert!(r.text.chars().count() <= 1_510);
        let zone = |above| Conversation {
            origin: Origin::Zone { above },
            messages: vec![msg(None, Who::Unknown, &long)],
            ..one("")
        };
        let near = |above| {
            received_for(&zone(above), Content::WorkChat, false)
                .unwrap()
                .text
        };
        assert!(near(true).ends_with("fin") && !near(true).contains("début"));
        assert!(near(false).starts_with("début") && !near(false).contains("fin"));
        assert!(near(true).chars().count() <= 1_500);
    }

    #[test]
    fn a_dictation_never_gets_a_phone_number_or_an_address() {
        let r = received_for(
            &one("Appelle le 06 12 34 56 78 ou +33 6 12 34 56 78, a@b.fr"),
            Content::Email,
            true,
        )
        .unwrap();
        assert_eq!(r.text, "Appelle le [phone] ou [phone], [email]");
    }

    #[test]
    fn secrets_are_masked_and_useful_numbers_stay() {
        for (said, sent) in [
            ("carte 4111 1111 1111 1111", "carte [number]"),
            (
                "commande 4111 1111 1111 1112",
                "commande 4111 1111 1111 1112",
            ),
            ("Votre code : 482913", "Votre code : [code]"),
            (
                "482913 est votre code de vérification",
                "[code] est votre code de vérification",
            ),
            ("Commande 4821937 prête", "Commande 4821937 prête"),
            ("FR76 3000 6000 0112 3456 7890 189", "[iban]"),
            (
                concat!("clé sk_live_", "abcdefghijklmnop1234567890"),
                "clé [token]",
            ),
            ("écris à a@b.fr", "écris à [email]"),
            ("rappelle le 06 12 34 56 78", "rappelle le 06 12 34 56 78"),
        ] {
            assert_eq!(redact_thread(said), sent);
        }
    }

    /// Gavri, 24/12: the table of a mail was not in what Weaver read. Chrome
    /// keeps a cell's text in its name, with nothing inside.
    #[test]
    fn a_table_is_read_row_by_row() {
        let cell = |s: &str| el(Kind::Cell, s);
        let row = |cells| el(Kind::Row, "never the row's own name").with(cells);
        let page = |around: fn(Spec) -> Vec<Spec>| {
            let table = group(vec![
                row(vec![cell("Étape"), cell("Qui"), cell("Notes")]),
                row(vec![
                    cell("").with(vec![text("Devis"), el(Kind::Link, "traiteur")]),
                    cell(""),
                    cell("Fini"),
                ]),
                row(vec![cell(""), cell("")]),
            ]);
            doc(vec![group(around(table))])
        };
        let expected = "Suite\nÉtape | Qui | Notes\nDevis traiteur |  | Fini\nVoilà";
        // Above the field, read upwards, and below it.
        for (above, d) in [
            (
                true,
                page(|t| vec![text("Suite"), t, text("Voilà"), field()]),
            ),
            (
                false,
                page(|t| vec![field(), text("Suite"), t, text("Voilà")]),
            ),
        ] {
            let c = zone(&d, "").expect("a zone");
            assert_eq!(c.origin, Origin::Zone { above });
            assert_eq!(c.messages[0].text, expected);
        }
    }

    /// Codex: Gmail's inbox is a grid, its rows are other conversations.
    #[test]
    fn a_grid_of_other_messages_is_not_read_as_a_table() {
        let row = |who: &str, what: &str| {
            el(Kind::Row, "tout").with(vec![el(Kind::Group, who), el(Kind::Group, what)])
        };
        let d = doc(vec![group(vec![
            group(vec![row("Paul", "Salaire"), row("Ada", "Devis")]),
            el(Kind::Row, "une ligne sans case"),
            field(),
        ])]);
        assert_eq!(zone(&d, ""), None);
    }

    /// WhatsApp lays its messages out as rows of one cell each.
    #[test]
    fn a_message_laid_out_as_a_cell_keeps_its_lines() {
        let bubble =
            |lines: Vec<Spec>| el(Kind::Row, "tout").with(vec![el(Kind::Cell, "tout").with(lines)]);
        let d = doc(vec![group(vec![
            bubble(vec![text("Paul"), text("On se voit jeudi ?")]),
            bubble(vec![text("Ada"), text("Oui.")]),
            field(),
        ])]);
        let c = zone(&d, "").expect("a zone");
        assert_eq!(c.messages[0].text, "Paul\nOn se voit jeudi ?\nAda\nOui.");
    }

    // Codex, lot 1.

    fn slack_msg(id: &str, what: &str) -> Spec {
        el(Kind::ListItem, "tout").id(id).with(vec![
            el(Kind::Button, "Bérénice K.").class("c-message__sender_button"),
            text(what),
        ])
    }

    #[test]
    fn the_thread_next_to_the_field_is_the_one_read() {
        let d = doc(vec![
            group(vec![
                slack_msg("message-list_1", "Salaire de Paul"),
                el(Kind::Edit, "Message #rh"),
            ]),
            group(vec![
                slack_msg("message-list_2", "On livre jeudi ?"),
                field(),
            ]),
        ]);
        let c = read("slack", &d, true, "Ada").unwrap();
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.messages[0].text, "On livre jeudi ?");
    }

    #[test]
    fn a_short_conversation_never_brings_the_list_beside_it() {
        for root in [el(Kind::Document, "page"), el(Kind::Group, "").role("main")] {
            let d = doc(vec![root.with(vec![
                group(vec![text("Budget RH confidentiel")]),
                group(vec![text("Salut"), field()]),
            ])]);
            assert_eq!(zone(&d, "").unwrap().messages[0].text, "Salut");
        }
    }

    #[test]
    fn the_name_of_a_container_never_brings_back_what_is_left_out() {
        let d = doc(vec![group(vec![
            text(LONG),
            el(Kind::ListItem, "Budget confidentiel 78 000 €").with(vec![el(Kind::Edit, "")]),
            field(),
        ])]);
        assert_eq!(
            zone(&d, "Budget confidentiel\n78 000 €").unwrap().messages[0].text,
            LONG
        );
    }

    #[test]
    fn a_password_is_never_an_author() {
        let mut secret = el(Kind::Edit, "Azur!2026").class("c-message__sender_button");
        secret.password = true;
        let d = doc(vec![
            el(Kind::ListItem, "")
                .id("message-list_1")
                .with(vec![secret, text("Salut")]),
            field(),
        ]);
        assert_eq!(
            read("slack", &d, true, "Ada").unwrap().messages[0].author,
            None
        );
    }

    #[test]
    fn a_huge_page_stops_at_its_limits() {
        let mut all: Vec<Spec> = (0..3_000).map(|_| text("x")).collect();
        all.push(field());
        let d = doc(all);
        let f = d.find("field");
        SIBLINGS.with(|n| n.set(0));
        let l = Limits {
            nodes: 100,
            ..LIMITS
        };
        read_zone(
            &Page {
                doc: &d,
                field: Some(&f),
                draft: "",
            },
            &l,
        )
        .unwrap();
        assert!(SIBLINGS.with(|n| n.get()) < 110);
    }

    #[test]
    fn the_newest_messages_are_kept_when_there_is_too_much() {
        let l = Limits {
            chars: 100,
            ..LIMITS
        };
        let old = "vieux ".repeat(100);
        let d = doc(vec![group(vec![
            slack_msg("message-list_1", &old),
            slack_msg("message-list_2", "récent"),
            field(),
        ])]);
        let f = d.find("field");
        let c = read_recipe(
            &Page {
                doc: &d,
                field: Some(&f),
                draft: "",
            },
            recipe("slack"),
            &[],
            &Me::default(),
            &l,
        )
        .unwrap();
        assert_eq!(c.messages.last().unwrap().text, "récent");
        assert!(
            c.messages
                .iter()
                .map(|m| m.text.chars().count())
                .sum::<usize>()
                <= 100
        );
        assert!(!c.complete);
    }

    #[test]
    fn a_title_inside_a_mail_is_not_an_author() {
        let d = gmail(vec![text("Tarifs").role("heading"), text("200 €")], vec![]);
        let last = read("gmail", &d, false, "Ada")
            .unwrap()
            .messages
            .pop()
            .unwrap();
        assert_eq!(last.author.as_deref(), Some("Bérénice Kowalczyk"));
        assert_eq!(last.text, "Super, à jeudi.\nTarifs\n200 €");
    }

    #[test]
    fn an_address_inside_mine_is_not_me() {
        let me = Me {
            user_name: String::new(),
            title: "Lire a@b.fr - ada@example.com - Gmail".into(),
        };
        assert_eq!(who("Alice <da@example.com>", &[], &me), Who::Other);
        assert_eq!(who("Bob <a@b.fr>", &[], &me), Who::Other);
        assert_eq!(who("Ada <ada@example.com>", &[], &me), Who::Me);
    }

    #[test]
    fn a_newer_unsigned_message_wins_over_an_older_signed_one() {
        let c = thread(vec![
            msg(Some("Bérénice"), Who::Other, "Jeudi ?"),
            msg(None, Who::Unknown, "Finalement vendredi."),
        ]);
        assert_eq!(
            received_for(&c, Content::Email, true),
            Some(Received {
                text: "Finalement vendredi.".into(),
                author: None
            })
        );
    }

    #[test]
    fn a_sentence_before_a_quote_stays() {
        let c = clean(one(
            "Bonjour\nLe devis est prêt.\nLe lundi 7 décembre, Ada a écrit :\nAncien prix : 200 €",
        ));
        assert_eq!(c.messages[0].text, "Bonjour\nLe devis est prêt.");
    }

    #[test]
    fn the_code_is_masked_not_the_number_beside_it() {
        for (said, sent) in [
            (
                "Commande 4821937, code : 123456",
                "Commande 4821937, code : [code]",
            ),
            (
                "Votre code de vérification est 123456.",
                "Votre code de vérification est [code].",
            ),
            (
                "Your verification code is 123456",
                "Your verification code is [code]",
            ),
            ("Vérification : 654321", "Vérification : [code]"),
            (
                "Votre code de connexion à usage unique est 654321",
                "Votre code de connexion à usage unique est [code]",
            ),
            ("Verification: 654321", "Verification: [code]"),
            (
                "Votre code de vérification est le 654321.",
                "Votre code de vérification est le [code].",
            ),
            (
                "Votre code de vérification : 654 321",
                "Votre code de vérification : [code]",
            ),
            (
                "Le code est prêt pour 12 000 lignes",
                "Le code est prêt pour 12 000 lignes",
            ),
            ("code postal 75011", "code postal 75011"),
            ("fr76 3000 6000 0112 3456 7890 189", "[iban]"),
            (
                "on se voit le12 mars avec Paul",
                "on se voit le12 mars avec Paul",
            ),
        ] {
            assert_eq!(redact_thread(said), sent);
        }
        assert_eq!(
            redact_received("Appelle le +1 (415) 555-2671"),
            "Appelle le [phone]"
        );
    }

    // Codex, lot 3.

    #[test]
    fn an_empty_side_thread_never_takes_the_messages_beside_it() {
        let place = |mut s: Spec, rect| {
            s.rect = Some(rect);
            s
        };
        let d = doc(vec![
            place(
                slack_msg("message-list_1", "Salaire de Paul"),
                (300, 100, 800, 140),
            ),
            place(field(), (820, 700, 1_200, 740)),
        ]);
        assert_eq!(read("slack", &d, true, "Ada"), None);
        // A search box sits above the messages, not below.
        let d = doc(vec![
            place(field(), (300, 10, 800, 40)),
            place(
                slack_msg("message-list_1", "Salaire de Paul"),
                (300, 100, 800, 140),
            ),
        ]);
        assert_eq!(read("slack", &d, true, "Ada"), None);
    }

    #[test]
    fn the_panel_of_the_field_is_the_one_read() {
        let main = |what: &str, more: Vec<Spec>| {
            let mut all = vec![title(what), heading("Bérénice"), text(what)];
            all.extend(more);
            group(all).role("main")
        };
        let d = doc(vec![
            main("autre mail", vec![]),
            main("ce mail", vec![field()]),
        ]);
        let c = read("gmail", &d, true, "Ada").unwrap();
        assert_eq!(
            (c.subject.as_deref(), c.messages[0].text.as_str()),
            (Some("ce mail"), "ce mail")
        );
    }

    #[test]
    fn a_text_shown_nowhere_is_not_read_beside_a_field_that_is() {
        let mut f = field();
        f.rect = Some((220, 700, 800, 740));
        let mut near = text(LONG);
        near.rect = Some((220, 100, 800, 140));
        let d = doc(vec![text("Paul : salaire confidentiel"), near, f]);
        assert_eq!(zone(&d, "").unwrap().messages[0].text, LONG);
    }

    #[test]
    fn a_field_is_never_an_author() {
        let draft = el(Kind::Edit, "mon brouillon").class("c-message__sender_button");
        let d = doc(vec![
            el(Kind::ListItem, "")
                .id("message-list_1")
                .with(vec![draft, text("Salut")]),
            field(),
        ]);
        assert_eq!(
            read("slack", &d, true, "Ada").unwrap().messages[0].author,
            None
        );
    }

    #[test]
    fn a_long_history_never_hides_the_last_message() {
        let mut all: Vec<Spec> = (0..200)
            .map(|i| slack_msg(&format!("message-list_{i}"), "vieux"))
            .collect();
        all.push(slack_msg("message-list_last", "récent"));
        all.push(field());
        let d = doc(all);
        let f = d.find("field");
        let l = Limits {
            nodes: 100,
            ..LIMITS
        };
        let c = read_recipe(
            &Page {
                doc: &d,
                field: Some(&f),
                draft: "",
            },
            recipe("slack"),
            &[],
            &Me::default(),
            &l,
        )
        .unwrap();
        assert_eq!(c.messages.last().unwrap().text, "récent");
    }

    #[test]
    fn an_address_in_the_subject_is_not_my_account() {
        let me = Me {
            user_name: String::new(),
            title: "Contact alice@example.com - Gmail".into(),
        };
        assert_eq!(who("Alice <alice@example.com>", &[], &me), Who::Other);
    }

    #[test]
    fn an_ordinary_sentence_is_not_the_start_of_a_quote() {
        let c = clean(one(
            "Bonjour\nLe marché est signé.\nLe lundi 7 décembre, Ada a écrit :\nvieux",
        ));
        assert_eq!(c.messages[0].text, "Bonjour\nLe marché est signé.");
        let c = clean(one(
            "Hi\nOn monitoring, done.\nOn Mon, Nov 3, 2026 Ada wrote:\nold",
        ));
        assert_eq!(c.messages[0].text, "Hi\nOn monitoring, done.");
    }
}
