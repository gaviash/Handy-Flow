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
    /// A heading names the author and opens a message; the first one is the
    /// subject.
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
    /// heading. A container is read through its own texts: its name often
    /// repeats them.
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
        if !heading {
            let mut child = if backward {
                n.last_child()
            } else {
                n.first_child()
            };
            while let Some(c) = child {
                self.texts(&c, backward, depth - 1, out);
                child = if backward { c.prev() } else { c.next() };
            }
        }
        if heading
            || (out.len() == before && matches!(kind, Kind::Text | Kind::Link | Kind::ListItem))
        {
            let name = n.name();
            let name = name.trim();
            if name.is_empty() || (!self.draft.is_empty() && name.contains(self.draft)) {
                return;
            }
            self.chars = self.chars.saturating_sub(name.chars().count());
            out.push((name.to_string(), heading));
        }
    }

    /// Elements matching `sel`, in reading order, not looked into further.
    fn find(&mut self, n: &N, sel: &Selector, first: bool, depth: usize, out: &mut Vec<N>) {
        if depth == 0 || (first && !out.is_empty()) || !self.take() {
            return;
        }
        if self.skip.iter().any(|s| s.matches(n)) {
            return;
        }
        if sel.matches(n) {
            out.push(n.clone());
            return;
        }
        let mut child = n.first_child();
        while let Some(c) = child {
            self.find(&c, sel, first, depth - 1, out);
            child = c.next();
        }
    }

    fn first(&mut self, n: &N, sel: &Selector) -> Option<N> {
        let mut out = Vec::new();
        self.find(n, sel, true, DEPTH, &mut out);
        out.pop()
    }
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
    let title = me.title.to_lowercase();
    let own = mine.iter().any(|m| name == *m)
        || (!me.user_name.trim().is_empty() && name == me.user_name.trim().to_lowercase())
        || super::EMAIL
            .find_iter(&author)
            .any(|a| title.contains(a.as_str()));
    if own {
        Who::Me
    } else {
        Who::Other
    }
}

/// Is the field in the thread, and not in a window opened over it?
fn inside<N: Node>(field: &N, r: &Recipe) -> bool {
    let Some(zone) = &r.field_in else {
        return true;
    };
    let mut current = Some(field.clone());
    while let Some(n) = current {
        if zone.matches(&n) {
            return true;
        }
        if n.kind() == Kind::Dialog {
            return false;
        }
        current = n.parent();
    }
    false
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
    let scope = match &r.scope {
        Some(sel) => walk.first(p.doc, sel)?,
        None => p.doc.clone(),
    };
    let mut subject = r
        .subject
        .as_ref()
        .and_then(|sel| walk.first(&scope, sel))
        .map(|n| n.name().trim().to_string());
    walk.skip = r.skip.iter().collect();
    let mut messages: Vec<Message> = Vec::new();
    let message = |raw: &str, text: String| Message {
        author: author_name(raw),
        who: who(raw, mine, me),
        text,
    };
    match &r.message {
        Split::Item(sel) => {
            let mut items = Vec::new();
            walk.find(&scope, sel, false, DEPTH, &mut items);
            for item in &items {
                let raw = r
                    .author
                    .as_ref()
                    .and_then(|sel| walk.first(item, sel))
                    .map(|n| n.name())
                    .unwrap_or_default();
                walk.skip = r.skip.iter().chain(&r.author).collect();
                let mut out = Vec::new();
                walk.texts(item, false, DEPTH, &mut out);
                walk.skip = r.skip.iter().collect();
                messages.push(message(&raw, joined(&out)));
            }
        }
        Split::Heading(sel) => {
            walk.heading = Some(sel);
            let mut out = Vec::new();
            walk.texts(&scope, false, DEPTH, &mut out);
            let mut sections = out.chunk_by(|_, next| !next.1).filter(|s| s[0].1);
            // The first heading is the subject.
            subject = sections.next().map(|s| s[0].0.clone());
            messages.extend(sections.map(|s| message(&s[0].0, joined(&s[1..]))));
        }
    }
    messages.retain(|m| !m.text.is_empty());
    if messages.is_empty() {
        return None;
    }
    if r.newest_first {
        messages.reverse();
    }
    Some(Conversation {
        origin: Origin::Recipe,
        subject: subject.filter(|s| !s.is_empty()),
        messages,
        field_inside: p.field.map(|f| inside(f, r)),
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
            let mut current = field.clone();
            while let Some(parent) = current.parent() {
                let mut sibling = current.prev();
                while let Some(s) = sibling {
                    walk.texts(&s, true, DEPTH, &mut before);
                    sibling = s.prev();
                }
                let mut sibling = current.next();
                while let Some(s) = sibling {
                    walk.texts(&s, false, DEPTH, &mut after);
                    sibling = s.next();
                }
                let edge = matches!(parent.kind(), Kind::Document | Kind::Dialog) || main(&parent);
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
            r"(?i)^(?:le\b.{5,200}\ba écrit\s*:|on\b.{5,200}\bwrote:|-{2,}\s*(?:original message|message d'origine|forwarded message)\s*-{2,}|envoyé (?:de|à partir de|depuis) .{2,40}|sent from .{2,40})$",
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
        Origin::Recipe => match c.messages.iter().rev().find(|m| m.who == Who::Other) {
            Some(m) => Received {
                text: head_and_tail(&redact_received(&m.text)),
                author: m.author.as_deref().map(redact_received),
            },
            None if c.messages.iter().any(|m| m.who == Who::Unknown) => {
                let all: Vec<&str> = c.messages.iter().map(|m| m.text.as_str()).collect();
                Received {
                    text: near(&all.join("\n"), true),
                    author: None,
                }
            }
            None => return None,
        },
    };
    (!received.text.trim().is_empty()).then_some(received)
}

fn head_and_tail(text: &str) -> String {
    if text.chars().count() <= RECEIVED_HEAD + RECEIVED_TAIL {
        return text.to_string();
    }
    format!(
        "{} […] {}",
        super::head(text, RECEIVED_HEAD),
        super::tail(text, RECEIVED_TAIL)
    )
}

/// A dictation has no use for a phone number.
fn redact_received(s: &str) -> String {
    static PHONE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?:\+\d{1,3}[ .-]?(?:\(0\)[ .-]?)?\d|\b0\d)(?:[ .-]?\d{2}){4}\b")
            .expect("valid regex")
    });
    PHONE.replace_all(&redact_thread(s), "[phone]").into_owned()
}

/// Secrets leave a conversation; numbers a reply may need (an order, a phone)
/// stay. Stricter than `redact` on nothing, softer on plain numbers.
pub fn redact_thread(s: &str) -> String {
    static CODE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)(\b(?:code|otp|pin|mot de passe|password|vérification|verification)\b\D{0,20})\b(\d{4,8})\b|\b(\d{4,8})\b(\D{0,20}\b(?:code|otp|pin|mot de passe|password|vérification|verification)\b)")
            .expect("valid regex")
    });
    let s = super::EMAIL.replace_all(s, "[email]");
    let s = super::IBAN.replace_all(&s, "[iban]");
    let s = super::CARD.replace_all(&s, |c: &regex::Captures| {
        if luhn(&c[0]) {
            "[number]".to_string()
        } else {
            c[0].to_string()
        }
    });
    let s = CODE.replace_all(&s, |c: &regex::Captures| {
        let get = |i: usize| c.get(i).map_or("", |m| m.as_str());
        format!("{}[code]{}", get(1), get(4))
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

    // Recipes.

    fn heading(s: &str) -> Spec {
        text(s).role("heading")
    }
    fn gmail(reply: Vec<Spec>, outside: Vec<Spec>) -> Fake {
        let mut main = vec![
            heading("Livraison Zorblax"),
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
                heading("Sujet"),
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
                text: "Jeudi ?\nSinon vendredi.".into(),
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
            (concat!("clé sk_live_", "abcdefghijklmnop1234567890"), "clé [token]"),
            ("écris à a@b.fr", "écris à [email]"),
            ("rappelle le 06 12 34 56 78", "rappelle le 06 12 34 56 78"),
        ] {
            assert_eq!(redact_thread(said), sent);
        }
    }
}
