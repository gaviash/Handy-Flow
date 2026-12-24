//! Weaver at work: feeds the engine with what happens, does what it says, and
//! shows it. Everything decided without the app is in the pure modules beside.

use super::engine::{Call, Effect, Engine, Event, Model, Phase, Reason};
use super::journal::note;
use super::place::{
    can_paste, draft_settings, mark, needs_screen, not_yet_typed, previous_for, Draft, Place,
};
use super::prompt::{message, Ask, Target, PROMPT};
use crate::context::conversation::{Conversation, Limits, Origin};
use crate::context::{Capture, Content, Focused};
use crate::features::{at_quota, feature_target, Feature, Reasoning};
use crate::settings::{get_settings, AppSettings, ShortcutBinding};
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::json;
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const WINDOW: &str = "weaver";
const SIZE: (f64, f64) = (552.0, 452.0);
/// How long Tab and Escape belong to a draft nobody pastes.
const HELD: Duration = Duration::from_secs(120);
/// Characters read on each side of the cursor.
const FIELD_CHARS: i32 = 10_000;
/// More than a dictation gets: it is read while the user speaks.
const LIMITS: Limits = Limits {
    nodes: 5_000,
    chars: 24_000,
    time: Duration::from_secs(4),
};
/// How long a request already said waits for what is around it, at most.
const PATIENCE: Duration = Duration::from_millis(1_500);
const PASTE_KEY: &str = "weaver_paste";
const CLOSE_KEY: &str = "weaver_close";

/// The panel's state (`WeaverState` in WeaverPanel.tsx).
#[derive(Clone, Serialize)]
struct Shown {
    turn: u32,
    phase: &'static str,
    reason: Option<&'static str>,
    app: String,
    title: Option<String>,
    seen: Option<&'static str>,
    unread_reply: bool,
    request: String,
    text: Option<String>,
    remark: String,
    sent: Option<String>,
    tab: bool,
    no_field: bool,
    pasted_at: Option<String>,
    can_retry: bool,
    ask_consent: Option<String>,
}

struct State {
    engine: Engine,
    /// Where the request was made; the draft goes back there.
    capture: Capture,
    place: Place,
    /// The selected text the draft replaces.
    replaces: String,
    request: String,
    question: String,
    /// What the question is made from, made again for each call: the settings
    /// may have changed.
    conversation: Option<Conversation>,
    /// What the window shows, when the app itself tells too little.
    screen: Option<String>,
    /// What is read while the user speaks.
    look: Option<mpsc::Receiver<Look>>,
    previous: Option<String>,
    seen: Option<&'static str>,
    unread_reply: bool,
    ask_consent: Option<String>,
    mark: Option<u64>,
    draft: Option<Draft>,
    pasted_at: Option<String>,
    here: bool,
    since: Instant,
    emitted: Instant,
    call: Option<tauri::async_runtime::JoinHandle<()>>,
    watched: bool,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    let now = Instant::now();
    Mutex::new(State {
        engine: Engine::new(now),
        capture: Capture::default(),
        place: Place::default(),
        replaces: String::new(),
        request: String::new(),
        question: String::new(),
        conversation: None,
        screen: None,
        look: None,
        previous: None,
        seen: None,
        unread_reply: false,
        ask_consent: None,
        mark: None,
        draft: None,
        pasted_at: None,
        here: false,
        since: now,
        emitted: now,
        call: None,
        watched: false,
    })
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    /// Is this the draft's own field? Asked from the page itself, any field
    /// to write in that was clicked since.
    fn at(&self, f: &Focused) -> bool {
        f.window == self.place.window
            // While what is around is still read, the window is all that's known.
            && if self.engine.phase == Phase::Reading {
                true
            } else if self.capture.on_page {
                f.writable
            } else {
                f.element == self.place.element
            }
    }

    fn shown(&self) -> Option<Shown> {
        let (phase, reason) = match self.engine.phase {
            Phase::Closed => return None,
            Phase::Listening => ("listening", None),
            Phase::Reading => ("reading", None),
            Phase::Writing => ("writing", None),
            Phase::Ready => ("ready", None),
            Phase::Pasted => ("pasted", None),
            Phase::Failed(why) => (
                "failed",
                Some(match why {
                    Reason::NothingHeard => "nothing_heard",
                    Reason::Private => "private",
                    Reason::Provider => "provider",
                    Reason::Cut => "cut",
                    Reason::NoText => "no_text",
                }),
            ),
        };
        let c = &self.capture;
        let tab = self.engine.wants_tab(self.here);
        Some(Shown {
            turn: self.engine.turn_now(),
            phase,
            reason,
            app: c
                .host
                .clone()
                .unwrap_or_else(|| crate::context::icon::display_name(&c.process)),
            title: Some(self.place.title.clone()).filter(|t| !t.is_empty()),
            seen: self.seen,
            unread_reply: self.unread_reply,
            request: self.request.clone(),
            text: self.engine.reply.text.clone(),
            remark: self.engine.reply.remark.clone(),
            sent: Some(self.question.clone()).filter(|q| !q.is_empty()),
            tab,
            no_field: c.on_page && !tab,
            pasted_at: self.pasted_at.clone(),
            can_retry: matches!(reason, Some("provider" | "cut" | "no_text")),
            ask_consent: self.ask_consent.clone(),
        })
    }
}

/// One thing happened: the engine decides, this does it.
fn apply(app: &AppHandle, event: Event) {
    let streaming = matches!(event, Event::Text(..) | Event::Tick);
    let mut s = lock();
    let before = s.engine.phase;
    let what = match &event {
        Event::Text(..) | Event::Tick => String::new(),
        event => format!("{event:?}"),
    };
    let effects = s.engine.step(event, Instant::now());
    let mut paste = None;
    for effect in effects {
        match effect {
            Effect::Stop => {
                if let Some(call) = s.call.take() {
                    call.abort();
                }
            }
            Effect::Ask(call) => s.call = Some(ask(app, call)),
            Effect::Paste(text) => paste = Some(text),
        }
    }
    let phase = s.engine.phase;
    let mut kept = None;
    if phase != before {
        let (turn, reply) = (s.engine.turn_now(), s.engine.reply.clone());
        note(turn, "phase", || {
            let ended = !matches!(phase, Phase::Listening | Phase::Reading | Phase::Writing);
            json!({
                "from": format!("{before:?}"), "to": format!("{phase:?}"), "event": what,
                "text": reply.text.filter(|_| ended), "remark": reply.remark,
            })
        });
        s.since = Instant::now();
        if phase == Phase::Ready {
            kept = finish(&mut s);
        }
    } else if streaming && s.emitted.elapsed() < Duration::from_millis(33) {
        return;
    }
    s.emitted = Instant::now();
    let shown = s.shown();
    drop(s);
    show(app, shown);
    if phase != before {
        keys(app);
    }
    if let Some((request, text, label)) = kept {
        // On its own: the disk may be slow, and a dictation reads the state.
        let app = app.clone();
        std::thread::spawn(move || {
            let history = app.state::<std::sync::Arc<crate::managers::history::HistoryManager>>();
            if let Err(e) = history.save_weaver(request, text, label) {
                log::error!("Failed to save the draft to history: {e}");
            }
        });
    }
    if let Some(text) = paste {
        paste_draft(app, text);
    }
}

/// The text is whole: the last touches, and what is kept of it.
fn finish(s: &mut State) -> Option<(String, String, String)> {
    let text = s.engine.reply.text.clone()?;
    let text = crate::actions::strip_invisible_chars(&text);
    let code = s.capture.content == Some(Content::Code);
    let text = if code || !s.replaces.is_empty() {
        text
    } else {
        crate::adaptive::finish_rewrite(&text)
    };
    s.engine.reply.text = Some(text.clone());
    s.draft = Some(Draft {
        text: text.clone(),
        place: s.place.clone(),
        mark: s.mark,
        at: chrono::Utc::now().timestamp(),
    });
    let label = crate::context::app_label(&s.capture);
    Some((s.request.clone(), text, label))
}

fn target(settings: &AppSettings, model: Model) -> Option<crate::features::Target> {
    let usable = |f| {
        feature_target(settings, f)
            .filter(|(p, _, model, _)| p.id != "apple_intelligence" && !at_quota(&p.id, model))
    };
    match model {
        Model::Main => usable(Feature::Rewrite),
        // The same model once more beats nothing.
        Model::Spare => usable(Feature::RewriteFallback).or_else(|| usable(Feature::Rewrite)),
    }
}

fn ask(app: &AppHandle, call: Call) -> tauri::async_runtime::JoinHandle<()> {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let settings = get_settings(&app);
        let (capture, request, selection, conversation, screen, previous) = {
            let s = lock();
            (
                s.capture.clone(),
                s.request.clone(),
                s.replaces.clone(),
                s.conversation.clone(),
                s.screen.clone(),
                s.previous.clone(),
            )
        };
        if crate::context::is_excluded(
            &capture.process,
            capture.host.as_deref(),
            &settings.context_excluded_apps,
            &settings.context_excluded_domains,
        ) {
            return apply(&app, Event::Broken(call, Reason::Private));
        }
        // No longer allowed: neither the conversation, nor a draft made from it.
        let read = conversation.is_some() || screen.is_some();
        let revoked = read && refusal(&settings, &capture).is_some();
        let question = question(
            &app,
            &settings,
            &capture,
            &request,
            &selection,
            conversation.as_ref().filter(|_| !revoked),
            screen.as_deref().filter(|_| !revoked),
            previous.as_deref().filter(|_| !revoked),
        );
        {
            let mut s = lock();
            if s.engine.turn_now() != call.turn {
                return;
            }
            s.question = question.clone();
        }
        let Some((provider, key, model, _)) = target(&settings, call.model) else {
            return apply(&app, Event::Broken(call, Reason::Provider));
        };
        // Thinking made the first word wait 8 to 69 s for no better text
        // (lab of 24/12).
        note(call.turn, "asked", || {
            json!({
                "provider": provider.id, "model": model, "spare": call.model == Model::Spare,
                "revoked": revoked, "characters": question.chars().count(), "question": question,
            })
        });
        let asked = Instant::now();
        let mut first = None;
        let end = crate::llm_client::stream_chat(
            &provider,
            key,
            &model,
            question,
            PROMPT.to_string(),
            Some(Reasoning::Off),
            |text| {
                first.get_or_insert_with(|| asked.elapsed());
                apply(&app, Event::Text(call, text))
            },
        )
        .await;
        note(call.turn, "answered", || {
            json!({
                "first_word_ms": first.map(|d| d.as_millis() as u64),
                "all_ms": asked.elapsed().as_millis() as u64,
                "end": match &end {
                    Ok(crate::llm_client::StreamEnd::Done) => "done".to_string(),
                    Ok(crate::llm_client::StreamEnd::Cut) => "cut".to_string(),
                    Err(e) => e.to_string(),
                },
            })
        });
        apply(
            &app,
            match end {
                Ok(crate::llm_client::StreamEnd::Done) => Event::End(call),
                Ok(crate::llm_client::StreamEnd::Cut) => Event::Broken(call, Reason::Cut),
                Err(e) => {
                    log::warn!("Weaver: {e}");
                    Event::Broken(call, Reason::Provider)
                }
            },
        );
    })
}

/// The shortcut went down. The recorder is starting.
pub fn press(app: &AppHandle) {
    crate::learning::end_observation();
    // Before the lock: the title of our own window is asked of the main
    // thread, which may be waiting for this very lock (a paste's last check).
    let (window, process, title) = crate::context::foreground();
    {
        let mut s = lock();
        if matches!(s.engine.phase, Phase::Listening | Phase::Reading) {
            return;
        }

        s.capture = Capture {
            process,
            title,
            window,
            ..Default::default()
        };
        s.place = Place::of(&s.capture);
        (s.request, s.question, s.replaces) = Default::default();
        (s.seen, s.ask_consent, s.pasted_at) = Default::default();
        (s.conversation, s.previous) = Default::default();
        (s.screen, s.look) = Default::default();
        s.unread_reply = false;
        s.here = false;
    }
    apply(app, Event::Press);
    watch(app);
}

/// A dictation starts: Weaver leaves the floor.
pub fn dictation_started(app: &AppHandle) {
    if lock().engine.phase != Phase::Closed {
        apply(app, Event::DictationStarted);
    }
}

pub fn escape(app: &AppHandle) {
    apply(app, Event::Escape);
}

/// The recording or its transcription is cancelled.
pub fn cancelled(app: &AppHandle) {
    let phase = lock().engine.phase;
    if matches!(phase, Phase::Listening | Phase::Reading) {
        escape(app);
    }
}

/// One request being heard. Dropped on any way out without a text, it tells
/// the engine nothing was heard.
pub struct Hearing {
    app: AppHandle,
    turn: u32,
    done: bool,
}

pub fn released(app: &AppHandle) -> Hearing {
    apply(app, Event::Released);
    Hearing {
        app: app.clone(),
        turn: lock().engine.turn_now(),
        done: false,
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        if !self.done {
            apply(&self.app, Event::Refused(self.turn, Reason::NothingHeard));
        }
    }
}

/// Why Weaver may not read what is around this field; `None`: it may.
fn refusal(s: &AppSettings, c: &Capture) -> Option<&'static str> {
    crate::context::thread::refusal(s, c).or(match s.weave_conversation {
        Some(true) => None,
        Some(false) => Some("the user said no"),
        None => Some("the user was not asked yet"),
    })
}

/// Whether messages may be looked for here; a document and code have none.
fn talks(c: &Capture) -> bool {
    !matches!(c.content, None | Some(Content::Document | Content::Code))
}

/// What is around a field: read while the user speaks, sent only if the
/// request is still for that place.
#[derive(Default)]
struct Look {
    capture: Capture,
    refused: Option<&'static str>,
    conversation: Option<Conversation>,
    screen: Option<String>,
}

/// Reads the place of `capture`, in `time` at most. Slow: never on a thread
/// something waits for.
fn look(settings: &AppSettings, capture: Capture, turn: u32, time: Duration) -> Look {
    let started = Instant::now();
    let left = || time.saturating_sub(started.elapsed());
    let refused = refusal(settings, &capture);
    note(turn, "place", || {
        // A password field or an excluded place leaves nothing here either.
        let private = capture.sensitive || capture.excluded;
        json!({
            "app": capture.process, "site": (!private).then_some(&capture.host), "content": capture.content,
            "title": (!private).then_some(&capture.title),
            "field": (!private).then_some(&capture.field_label),
            "on_page": capture.on_page, "window_known": capture.rooted,
            "password_checked": capture.password_checked, "password": capture.sensitive,
            "excluded": capture.excluded, "not_read_because": refused,
        })
    });
    if refused.is_some() {
        log::info!(
            "Weaver {turn}: nothing read: {}",
            refused.unwrap_or_default()
        );
        return Look {
            capture,
            refused,
            ..Default::default()
        };
    }
    // Another tab of this window may come up at any time, an excluded one.
    let still = || Place::of(&place_apart(settings)).same(&Place::of(&capture));
    if !still() {
        let refused = Some("the place changed before it was read");
        note(turn, "read", || json!({ "not_read_because": refused }));
        return Look {
            capture,
            refused,
            ..Default::default()
        };
    }
    let (_, area) = crate::context::read_around(&capture, 1);
    let (window, place) = (capture.window, Place::of(&capture));
    let (tx, shown) = mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        // Its title tells at once that another tab came up.
        let read = match place.titled(&crate::context::window_title(window)) {
            true => crate::context::read_window(window, area),
            false => Err("the place changed before it was read".into()),
        };
        let _ = tx.send((read, started.elapsed()));
    });
    let conversation = talks(&capture)
        .then(|| {
            let limits = Limits {
                time: left(),
                ..LIMITS
            };
            crate::context::read_thread(
                &capture,
                &settings.user_name,
                limits,
                crate::context::Lane::Weaver,
            )
        })
        .flatten();
    let conversation_ms = started.elapsed().as_millis() as u64;
    let (screen, screen_ms) = match shown.recv_timeout(left()) {
        Ok((read, took)) => (read, took.as_millis() as u64),
        Err(_) => (Err("too slow".to_string()), time.as_millis() as u64),
    };
    let screen = screen.and_then(|text| match still() {
        true => Ok(text),
        false => Err("the place changed while it was read".into()),
    });
    note(turn, "read", || {
        json!({
            "conversation": conversation.as_ref().map(|c| json!({
                "origin": format!("{:?}", c.origin), "subject": c.subject,
                "field_inside": c.field_inside, "complete": c.complete,
                "messages": c.messages.iter().map(|m| json!({
                    "author": m.author, "who": format!("{:?}", m.who), "text": m.text,
                })).collect::<Vec<_>>(),
            })),
            "conversation_looked_for": talks(&capture), "conversation_ms": conversation_ms,
            "screen": screen.as_ref().ok(), "screen_failed": screen.as_ref().err(),
            "screen_area": area, "screen_ms": screen_ms,
        })
    });
    log::info!(
        "Weaver {turn}: read in {:?}: {} messages, screen {}",
        started.elapsed(),
        conversation.as_ref().map_or(0, |c| c.messages.len()),
        match &screen {
            Ok(text) => format!("{} chars", text.chars().count()),
            Err(why) => why.clone(),
        }
    );
    Look {
        screen: screen.ok().filter(|s| !s.trim().is_empty()),
        capture,
        refused: None,
        conversation,
    }
}

/// The microphone is on: reads what is around while the user speaks.
pub fn look_now(app: &AppHandle) {
    let (tx, rx) = mpsc::channel();
    let turn = {
        let mut s = lock();
        if s.engine.phase != Phase::Listening {
            return;
        }
        s.look = Some(rx);
        s.engine.turn_now()
    };
    let settings = get_settings(app);
    std::thread::spawn(move || {
        let _ = tx.send(look(&settings, place_apart(&settings), turn, LIMITS.time));
    });
}

fn place_apart(settings: &AppSettings) -> Capture {
    // Which place it is, no more, until reading is allowed.
    let open = settings.context_enabled
        && settings.context_send_enabled
        && settings.weave_conversation == Some(true);
    crate::context::capture_apart(
        open,
        &settings.context_excluded_apps,
        &settings.context_excluded_domains,
    )
}

fn place_now(settings: &AppSettings) -> Capture {
    crate::context::capture(
        true,
        &settings.context_excluded_apps,
        &settings.context_excluded_domains,
    )
}

/// What was read while the user spoke, or now when that is of no use.
fn look_at(settings: &AppSettings, capture: &Capture, turn: u32) -> Look {
    let started = Instant::now();
    let early = lock().look.take();
    let early = early.map(|rx| rx.recv_timeout(PATIENCE));
    let why = match &early {
        None => "nothing was read before",
        Some(Err(_)) => "the first reading was too slow",
        Some(Ok(l)) if !Place::of(&l.capture).same(&Place::of(capture)) => "the place changed",
        Some(Ok(l)) if l.refused.is_some() => "the first reading was refused",
        Some(Ok(l)) if talks(capture) && l.conversation.is_none() => "no conversation at first",
        Some(Ok(l))
            if l.screen.is_none()
                && needs_screen(l.conversation.as_ref(), capture.field.as_ref()) =>
        {
            "no screen at first"
        }
        Some(Ok(_)) => "",
    };
    note(
        turn,
        "reading_used",
        || json!({ "while_speaking": why.is_empty(), "why_not": why }),
    );
    match early {
        Some(Ok(l)) if why.is_empty() => l,
        // Once more would be as slow: the request alone, then.
        Some(Err(_)) => Look::default(),
        _ => {
            let time = PATIENCE.saturating_sub(started.elapsed());
            look(settings, capture.clone(), turn, time)
        }
    }
}

static REPLY: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(
        r"(?i)\b(?:répon\w*|dis[- ](?:lui|leur|oui|non|ok)|reply|answer|tell (?:him|her|them))\b",
    )
    .expect("valid regex")
});

impl Hearing {
    /// The request is transcribed: reads what is around, and asks.
    pub async fn heard(mut self, request: String, mut capture: Capture) {
        self.done = true;
        let (app, turn) = (self.app.clone(), self.turn);
        let refuse = |why| apply(&app, Event::Refused(turn, why));
        if request.trim().is_empty() {
            return refuse(Reason::NothingHeard);
        }
        if capture.sensitive || capture.excluded {
            return refuse(Reason::Private);
        }
        note(turn, "request", || json!(request));
        let settings = get_settings(&app);
        let (seen, around) = {
            let (settings, capture) = (settings.clone(), capture.clone());
            let reading = tauri::async_runtime::spawn_blocking(move || {
                let seen = look_at(&settings, &capture, turn);
                // Read last: the user may have typed while speaking.
                let open = crate::context::thread::open_place(&settings, &capture);
                let around = open.then(|| crate::context::read_around(&capture, FIELD_CHARS).0);
                (seen, around.flatten())
            });
            // Whatever hangs, the request is written with what there is.
            match tokio::time::timeout(PATIENCE, reading).await {
                Ok(read) => read.unwrap_or_default(),
                Err(_) => {
                    note(turn, "reading_used", || {
                        json!("too slow: the request alone")
                    });
                    log::warn!("Weaver {turn}: reading too slow, the request alone");
                    Default::default()
                }
            }
        };
        if around.is_some() {
            capture.field = around;
        }
        // The settings may have changed while it was read.
        let settings = get_settings(&app);
        let allowed = refusal(&settings, &capture).is_none();
        let conversation = seen.conversation.filter(|_| allowed);
        let little = needs_screen(conversation.as_ref(), capture.field.as_ref());
        let screen = seen.screen.filter(|_| allowed && little);
        let conversation = conversation.filter(|c| c.field_inside != Some(false));
        let selection = {
            let (app, capture) = (app.clone(), capture.clone());
            let here = Place::of(&capture);
            tauri::async_runtime::spawn_blocking(move || {
                crate::actions::transformable_selection(
                    &app,
                    &capture,
                    std::sync::Arc::new(move || focus_is(here.window, &here.element)),
                )
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
        };
        let provider = target(&settings, Model::Main).or_else(|| target(&settings, Model::Spare));
        {
            let mut s = lock();
            if s.engine.turn_now() != turn || s.engine.phase != Phase::Reading {
                return;
            }
            let place = Place::of(&capture);
            let known = mark(conversation.as_ref());
            let now = chrono::Utc::now().timestamp();
            let previous = previous_for(s.draft.as_ref(), &place, known, now).map(str::to_string);
            let field_read = settings.context_enabled
                && settings.context_send_enabled
                && capture
                    .field
                    .as_ref()
                    .is_some_and(|f| !f.before.is_empty() || !f.after.is_empty());
            s.seen = Some(match (&conversation, selection.is_empty()) {
                (Some(c), _) if c.origin == Origin::Recipe => "conversation",
                (Some(_), _) => "page",
                (None, false) => "selection",
                (None, true) if screen.is_some() => "screen",
                (None, true) if field_read => "field",
                _ => "none",
            });
            let size = |t: Option<&str>| t.map_or(0, |t| t.chars().count());
            let summary = json!({
                "seen": s.seen,
                "messages": conversation.as_ref().map_or(0, |c| c.messages.len()),
                "conversation": conversation.as_ref().map_or(0, |c| {
                    c.messages.iter().map(|m| size(Some(&m.text))).sum()
                }),
                "before_cursor": size(capture.field.as_ref().map(|f| f.before.as_str())),
                "after_cursor": size(capture.field.as_ref().map(|f| f.after.as_str())),
                "cursor_known": capture.field.as_ref().map(|f| f.caret_known),
                "selection": size(Some(&selection)),
                "screen": size(screen.as_deref()),
            });
            log::info!("Weaver {turn}: context, in characters: {summary}");
            note(turn, "context", || summary);
            let talk = matches!(
                capture.content,
                Some(Content::Email | Content::WorkChat | Content::PersonalChat)
            );
            s.unread_reply = conversation.is_none()
                && screen.is_none()
                && selection.is_empty()
                && talk
                && REPLY.is_match(&request);
            s.ask_consent = (settings.weave_conversation.is_none() && (talk || little))
                .then(|| provider.map(|(p, ..)| p.label.clone()))
                .flatten();
            s.request = request;
            s.replaces = selection;
            s.mark = known;
            s.place = place;
            s.capture = capture;
            s.conversation = conversation;
            s.screen = screen;
            s.previous = previous;
        }
        apply(&app, Event::Heard(turn));
    }
}

fn question(
    app: &AppHandle,
    settings: &AppSettings,
    c: &Capture,
    request: &str,
    selection: &str,
    conversation: Option<&Conversation>,
    shown: Option<&str>,
    previous: Option<&str>,
) -> String {
    let label = crate::context::app_label(c);
    // As for a dictation: a check that didn't answer keeps the screen here.
    let screen = settings.context_enabled && settings.context_send_enabled && !c.unchecked();
    let profile = crate::profile::load(app);
    let mut spellings = settings.custom_words.clone();
    spellings.extend(crate::learning::terms_for(app, request, &label));
    if screen {
        spellings.extend(c.names.iter().chain(&c.terms).cloned());
    }
    let preferences = crate::learning::rules_sent(
        app,
        &label,
        &settings.style_preferences,
        c.terminal,
        settings.learning_enabled,
    );
    let me = [settings.user_name.trim(), profile.about.trim()];
    let me: Vec<&str> = me.into_iter().filter(|s| !s.is_empty()).collect();
    message(&Ask {
        instruction: request,
        target: Target {
            app: if screen {
                c.process.clone()
            } else {
                String::new()
            },
            site: c.host.clone().filter(|_| screen),
            title: if screen {
                c.title.clone()
            } else {
                String::new()
            },
            content: c.content,
            now: chrono::Local::now()
                .format("%Y-%m-%d (%A), %H:%M")
                .to_string(),
        },
        conversation,
        field: c.field.as_ref().filter(|_| screen),
        screen: shown.unwrap_or_default(),
        selection,
        me: &me.join("\n"),
        signature: &profile.signature,
        preferences: &preferences,
        spellings: &spellings,
        previous,
    })
}

/// Follows the focus while the panel is open: Tab is Weaver's only at the
/// draft's own field. Ends with the panel.
fn watch(app: &AppHandle) {
    if std::mem::replace(&mut lock().watched, true) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(250));
        let phase = lock().engine.phase;
        match phase {
            Phase::Closed => {
                lock().watched = false;
                // A press may have come in between.
                if lock().engine.phase == Phase::Closed {
                    return;
                }
                lock().watched = true;
            }
            Phase::Pasted if lock().since.elapsed() > Duration::from_millis(2_500) => escape(&app),
            Phase::Reading | Phase::Writing | Phase::Ready | Phase::Failed(_) => {
                if phase == Phase::Writing {
                    apply(&app, Event::Tick);
                }
                let focused = crate::context::focused();
                let mut s = lock();
                let here = s.since.elapsed() < HELD && focused.is_some_and(|f| s.at(&f));
                let changed = here != s.here;
                s.here = here;
                let shown = changed.then(|| s.shown());
                drop(s);
                if let Some(shown) = shown {
                    show(&app, shown);
                }
                // Even unchanged: the recorder may have let Escape go since.
                keys(&app);
            }
            _ => {}
        }
    });
}

/// Tab and Escape, registered only while they are Weaver's.
fn keys(app: &AppHandle) {
    static HELD_KEYS: Mutex<[bool; 2]> = Mutex::new([false; 2]);
    let app = app.clone();
    // Never on the shortcut's own thread: registering waits for it.
    std::thread::spawn(move || {
        let mut held = HELD_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let want = {
            let s = lock();
            let close = match s.engine.phase {
                // The recorder has its own Escape until the speech is known.
                Phase::Closed | Phase::Listening | Phase::Pasted => false,
                Phase::Reading | Phase::Writing | Phase::Ready | Phase::Failed(_) => {
                    s.here && !crate::shortcut::is_cancel_requested()
                }
            };
            [s.engine.wants_tab(s.here), close]
        };
        for (i, (id, key)) in [(PASTE_KEY, "tab"), (CLOSE_KEY, "escape")]
            .iter()
            .enumerate()
        {
            if want[i] == held[i] {
                continue;
            }
            let binding = ShortcutBinding {
                id: id.to_string(),
                name: String::new(),
                description: String::new(),
                default_binding: key.to_string(),
                current_binding: key.to_string(),
            };
            let done = if want[i] {
                crate::shortcut::register_shortcut(&app, binding)
            } else {
                crate::shortcut::unregister_shortcut(&app, binding)
            };
            match done {
                Ok(()) => held[i] = want[i],
                Err(e) => log::warn!("Weaver: {key} not changed: {e}"),
            }
            if *id == CLOSE_KEY && !held[i] {
                // A dictation may have asked for Escape while it was ours.
                crate::shortcut::schedule_cancel_reconcile(&app);
            }
        }
    });
}

/// A key of Weaver's went down; `false`: not one of its keys.
pub fn key(app: &AppHandle, id: &str, pressed: bool) -> bool {
    if id != PASTE_KEY && id != CLOSE_KEY {
        return false;
    }
    if pressed {
        let (app, close) = (app.clone(), id == CLOSE_KEY);
        let meant_for = crate::context::foreground_window();
        std::thread::spawn(move || {
            // Pressed just as a dictation took the floor: it is for it.
            if close && crate::shortcut::is_cancel_requested() {
                return crate::utils::cancel_current_operation(&app);
            }
            let here = crate::context::focused().is_some_and(|f| lock().at(&f));
            match (here, close) {
                (true, true) => escape(&app),
                (true, false) => apply(&app, Event::Tab { here }),
                (false, _) => {
                    // Caught between two looks at the focus: it was the app's.
                    lock().here = false;
                    keys(&app);
                    std::thread::sleep(Duration::from_millis(80));
                    if meant_for.is_some() && crate::context::foreground_window() == meant_for {
                        crate::clipboard::give_back(&app, close);
                    }
                }
            }
        });
    }
    true
}

fn focus_is(window: isize, element: &[i32]) -> bool {
    crate::context::focused().is_some_and(|f| f.window == window && f.element == element)
        // Reading the field took a moment: still the same window?
        && crate::context::foreground_window() == Some(window)
}

fn paste_draft(app: &AppHandle, text: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        let (turn, mut place, on_page, replaces, terminal, before) = {
            let s = lock();
            (
                s.engine.turn_now(),
                s.place.clone(),
                s.capture.on_page,
                s.replaces.clone(),
                s.capture.terminal,
                s.capture.clone(),
            )
        };
        let settings = get_settings(&app);
        let now = place_now(&settings);
        if on_page {
            // Nothing was clicked at first: the field clicked since is the one.
            place.element = now.element.clone();
            place.field = now.field_label.clone();
        }
        let seen = now.field.as_ref().map(|f| f.selection.clone());
        let selected = match seen {
            Some(s) if !s.is_empty() || replaces.is_empty() => s,
            _ if replaces.is_empty() => String::new(),
            _ => {
                let (window, element) = (now.window, now.element.clone());
                let still = std::sync::Arc::new(move || focus_is(window, &element));
                crate::actions::transformable_selection(&app, &now, still).unwrap_or_default()
            }
        };
        let allowed = can_paste(&place, &replaces, &now, &selected);
        let typed = now.field.as_ref().filter(|f| f.caret_known);
        let text = match typed {
            Some(f) if replaces.is_empty() => not_yet_typed(&text, &f.before),
            _ => text,
        };
        let pasted = allowed.map_err(|why| format!("{why:?}")).and_then(|()| {
            let (window, element) = (now.window, now.element.clone());
            // Asked again at the very moment the keys go: this draft, not
            // closed since, in this field.
            let still: crate::clipboard::Check = std::sync::Arc::new(move || {
                // The field takes a moment to read: the draft is asked after.
                focus_is(window, &element) && {
                    let s = lock();
                    s.engine.turn_now() == turn && s.engine.phase == Phase::Pasted
                }
            });
            crate::clipboard::paste_draft(
                text.clone(),
                app.clone(),
                draft_settings(settings.clone(), terminal),
                still,
            )
        });
        let ok = matches!(pasted, Ok(crate::utils::PasteOutcome::Pasted));
        note(
            turn,
            "pasted",
            || json!({ "ok": ok, "why_not": pasted.as_ref().err(), "text": text }),
        );
        if ok {
            lock().pasted_at = Some(chrono::Local::now().format("%H:%M").to_string());
            // Corrections teach words, never a style.
            if let Some(field) = &now.field {
                crate::learning::observe(
                    &app,
                    field,
                    &text,
                    None,
                    crate::context::app_label(&before),
                    terminal,
                    now.window,
                    "",
                    &[],
                    true,
                );
            }
        } else {
            log::warn!("Weaver: draft not pasted: {:?}", pasted.err());
            crate::clipboard::copy_private(&app, &text);
        }
        let shown = lock().shown();
        show(&app, shown);
    });
}

/// Creates the window once, then shows or hides it. It never takes the focus.
fn show(app: &AppHandle, shown: Option<Shown>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(shown) = shown else {
            if let Some(w) = handle.get_webview_window(WINDOW) {
                let _ = w.emit("weaver-state", Option::<Shown>::None);
                let _ = w.hide();
            }
            return;
        };
        let window = match handle.get_webview_window(WINDOW) {
            Some(w) => w,
            None => match create(&handle) {
                Ok(w) => w,
                Err(e) => return log::error!("Weaver's window failed: {e}"),
            },
        };
        if !window.is_visible().unwrap_or(false) {
            if let Some((x, y)) = crate::overlay::calculate_overlay_position(
                &handle,
                SIZE.0,
                SIZE.1 + crate::overlay::PILL_ROOM,
            ) {
                let _ = window.set_position(tauri::LogicalPosition { x, y });
            }
            let _ = window.show();
        }
        let _ = window.emit("weaver-state", Some(shown));
    });
}

fn create(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        WINDOW,
        tauri::WebviewUrl::App("src/weaver/index.html".into()),
    )
    .title("Weaver")
    .inner_size(SIZE.0, SIZE.1)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .decorations(false)
    .shadow(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .accept_first_mouse(true)
    .focusable(false)
    .focused(false)
    .visible(false);
    if let Some(data_dir) = crate::portable::data_dir() {
        builder = builder.data_directory(data_dir.join("webview"));
    }
    builder.build()
}

#[tauri::command]
#[specta::specta]
pub fn weaver_ready(app: AppHandle) {
    // The window has just loaded: it missed what was said before.
    let shown = lock().shown();
    let _ = app.emit_to(WINDOW, "weaver-state", shown);
}

#[tauri::command]
#[specta::specta]
pub async fn weaver_copy(app: AppHandle) {
    let text = lock().engine.reply.text.clone();
    if let Some(text) = text {
        let copy = move || crate::clipboard::copy_private(&app, &text);
        let _ = tauri::async_runtime::spawn_blocking(copy).await;
    }
}

#[tauri::command]
#[specta::specta]
pub fn weaver_retry(app: AppHandle) {
    apply(&app, Event::Retry);
}

#[tauri::command]
#[specta::specta]
pub fn weaver_close(app: AppHandle) {
    escape(&app);
}

/// Asked in the panel, changed on Weaver's page. The draft shown was written
/// without what is now allowed: it is written again with it.
#[tauri::command]
#[specta::specta]
pub fn weaver_consent(app: AppHandle, allowed: bool) {
    let mut settings = get_settings(&app);
    settings.weave_conversation = Some(allowed);
    crate::settings::write_settings(&app, settings);
    let (shown, turn, place) = {
        let mut s = lock();
        s.ask_consent = None;
        (s.shown(), s.engine.turn_now(), s.place.clone())
    };
    note(turn, "consent", || json!(allowed));
    show(&app, shown);
    if !allowed {
        return;
    }
    std::thread::spawn(move || {
        let settings = get_settings(&app);
        let capture = place_apart(&settings);
        // The user has gone elsewhere: nothing there is about this draft.
        if !Place::of(&capture).same(&place) {
            return note(turn, "consent", || json!("no longer at the draft's place"));
        }
        let seen = look(&settings, capture, turn, LIMITS.time);
        let little = needs_screen(seen.conversation.as_ref(), seen.capture.field.as_ref());
        let screen = seen.screen.filter(|_| little);
        let conversation = seen.conversation.filter(|c| c.field_inside != Some(false));
        {
            let mut s = lock();
            if s.engine.turn_now() != turn || (conversation.is_none() && screen.is_none()) {
                return;
            }
            s.seen = Some(match &conversation {
                Some(c) if c.origin == Origin::Recipe => "conversation",
                Some(_) => "page",
                None => "screen",
            });
            s.unread_reply = false;
            s.mark = mark(conversation.as_ref());
            (s.conversation, s.screen) = (conversation, screen);
        }
        apply(&app, Event::Again(turn));
    });
}
