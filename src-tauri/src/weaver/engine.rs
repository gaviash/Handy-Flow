//! Weaver's turns, pure: events in, effects out. Checked in every order of
//! events by the TLA+ model of plan 11 and by `every_order_of_events` below.

use super::reply::{parse, Reply};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NothingHeard,
    /// A password field, an excluded app or site.
    Private,
    /// No model answered.
    Provider,
    /// The text stopped before its end: shown, never pasted.
    Cut,
    /// The model answered with a remark and nothing to paste.
    NoText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Closed,
    Listening,
    Reading,
    Writing,
    Ready,
    Pasted,
    Failed(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Main,
    Spare,
}

/// One question to one model; answers to any other are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    pub turn: u32,
    pub model: Model,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The shortcut: a new request, or a change to the draft shown.
    Press,
    Released,
    /// The request of this turn is understood. A turn cancelled meanwhile
    /// speaks to nobody.
    Heard(u32),
    Refused(u32, Reason),
    Text(Call, String),
    /// The model ended its answer normally.
    End(Call),
    /// The answer stopped: an error, or the model's length limit.
    Broken(Call, Reason),
    Tick,
    Retry,
    /// More is known than when this turn was asked (the user has just allowed
    /// the conversation): the draft is written again.
    Again(u32),
    Escape,
    DictationStarted,
    /// Tab; `here`: the field the draft is for has the focus.
    Tab {
        here: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Ask(Call),
    /// Drop the calls still running.
    Stop,
    Paste(String),
}

/// Silence allowed once a text has started, and the whole answer's time.
const SILENCE: Duration = Duration::from_secs(8);
const TOTAL: Duration = Duration::from_secs(90);
/// A model may think, saying nothing, this long.
const THINKING: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Engine {
    pub phase: Phase,
    pub reply: Reply,
    /// How long a model may take before its first word.
    pub first: Duration,
    call: Call,
    stream: String,
    /// The last sign of life of the call, when it was made, and the turn.
    alive: Instant,
    asked: Instant,
    heard: Instant,
}

impl Engine {
    pub fn new(now: Instant) -> Self {
        Self {
            phase: Phase::Closed,
            reply: Reply::default(),
            first: SILENCE,
            call: Call {
                turn: 0,
                model: Model::Main,
            },
            stream: String::new(),
            alive: now,
            asked: now,
            heard: now,
        }
    }

    pub fn step(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        use Phase::*;
        // Past its time a turn is over, whatever comes next.
        let late = self.phase == Writing && now >= self.heard + TOTAL;
        if late
            && matches!(
                event,
                Event::Text(..) | Event::End(_) | Event::Broken(..) | Event::Tick
            )
        {
            self.phase = Failed(self.unfinished());
            return vec![Effect::Stop];
        }
        match (self.phase, event) {
            (Listening | Reading, Event::Press) | (Listening, Event::DictationStarted) => vec![],
            (_, Event::Press) => {
                let stop = self.stop();
                self.turn(Model::Main);
                self.reply = Reply::default();
                self.phase = Listening;
                stop
            }
            (Listening, Event::Released) => {
                self.phase = Reading;
                vec![]
            }
            (Reading, Event::Heard(turn)) if turn == self.call.turn => {
                self.heard = now;
                self.ask(now)
            }
            (Reading, Event::Refused(turn, why)) if turn == self.call.turn => {
                self.phase = Failed(why);
                vec![]
            }
            (Writing, Event::Text(call, text)) if call == self.call => {
                self.stream.push_str(&text);
                let reply = parse(&self.stream);
                // Thinking counts as life only before the first word.
                if !self.shown() || reply != self.reply {
                    self.alive = now;
                }
                self.reply = reply;
                vec![]
            }
            (Writing, Event::End(call)) if call == self.call => {
                if self.reply.complete {
                    self.phase = Ready;
                    return vec![];
                }
                self.fail(
                    match (&self.reply.text, self.shown()) {
                        (Some(_), _) => Reason::Cut,
                        (None, true) => Reason::NoText,
                        (None, false) => Reason::Provider,
                    },
                    now,
                )
            }
            (Writing, Event::Broken(call, why)) if call == self.call => self.fail(why, now),
            (Writing, Event::Tick) => {
                let quiet = if self.shown() { SILENCE } else { self.first };
                let thinking = !self.shown() && now < self.asked + THINKING;
                if now < self.alive + quiet && (self.shown() || thinking) {
                    return vec![];
                }
                self.fail(self.unfinished(), now)
            }
            (Failed(Reason::Provider | Reason::Cut | Reason::NoText), Event::Retry) => {
                self.turn(Model::Spare);
                self.heard = now;
                self.ask(now)
            }
            (
                Writing | Ready | Failed(Reason::Provider | Reason::Cut | Reason::NoText),
                Event::Again(turn),
            ) if turn == self.call.turn => {
                let mut effects = self.stop();
                self.turn(Model::Main);
                self.heard = now;
                effects.extend(self.ask(now));
                effects
            }
            (Ready, Event::Tab { here: true }) => {
                self.phase = Pasted;
                vec![Effect::Paste(self.reply.text.clone().unwrap_or_default())]
            }
            (_, Event::Escape | Event::DictationStarted) => {
                let stop = self.stop();
                self.phase = Closed;
                stop
            }
            _ => vec![],
        }
    }

    pub fn turn_now(&self) -> u32 {
        self.call.turn
    }

    fn unfinished(&self) -> Reason {
        if self.shown() {
            Reason::Cut
        } else {
            Reason::Provider
        }
    }

    fn shown(&self) -> bool {
        self.reply.text.is_some() || !self.reply.remark.is_empty()
    }

    fn stop(&self) -> Vec<Effect> {
        if self.phase == Phase::Writing {
            vec![Effect::Stop]
        } else {
            vec![]
        }
    }

    /// A new turn: whatever was asked before speaks to nobody.
    fn turn(&mut self, model: Model) {
        self.call = Call {
            turn: self.call.turn + 1,
            model,
        };
    }

    fn ask(&mut self, now: Instant) -> Vec<Effect> {
        self.phase = Phase::Writing;
        self.asked = now;
        self.alive = now;
        self.stream.clear();
        self.reply = Reply::default();
        vec![Effect::Ask(self.call)]
    }

    /// Nothing shown yet: the spare may still answer, unseen. After a first
    /// text, never: it would change under the user's eyes.
    fn fail(&mut self, why: Reason, now: Instant) -> Vec<Effect> {
        let mut effects = vec![Effect::Stop];
        if self.call.model == Model::Main && !self.shown() {
            self.call.model = Model::Spare;
            effects.extend(self.ask(now));
        } else {
            self.phase = Phase::Failed(why);
        }
        effects
    }

    /// Tab and Escape belong to Weaver only for a draft, at its field.
    pub fn wants_tab(&self, here: bool) -> bool {
        here && self.phase == Phase::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    const DRAFT: &str = "<texte>Jeudi me va.</texte>";

    struct Run {
        e: Engine,
        now: Instant,
    }
    impl Run {
        fn new() -> Self {
            let now = Instant::now();
            Self {
                e: Engine::new(now),
                now,
            }
        }
        fn go(&mut self, event: Event) -> Vec<Effect> {
            self.e.step(event, self.now)
        }
        fn wait(&mut self, seconds: u64) -> Vec<Effect> {
            self.now += Duration::from_secs(seconds);
            self.go(Event::Tick)
        }
        fn writing() -> (Self, Call) {
            let mut r = Self::new();
            assert_eq!(r.go(Event::Press), vec![]);
            assert_eq!(r.e.phase, Phase::Listening);
            r.go(Event::Released);
            assert_eq!(r.e.phase, Phase::Reading);
            let main = Call {
                turn: 1,
                model: Model::Main,
            };
            assert_eq!(r.go(Event::Heard(1)), vec![Effect::Ask(main)]);
            assert_eq!(r.e.phase, Phase::Writing);
            (r, main)
        }
        fn ready() -> (Self, Call) {
            let (mut r, call) = Self::writing();
            r.go(Event::Text(call, DRAFT.into()));
            r.go(Event::End(call));
            assert_eq!(r.e.phase, Phase::Ready);
            (r, call)
        }
    }
    const SPARE: Call = Call {
        turn: 1,
        model: Model::Spare,
    };

    #[test]
    fn a_request_becomes_a_draft_pasted_once() {
        let (mut r, _) = Run::ready();
        assert!(r.e.wants_tab(true) && !r.e.wants_tab(false));
        assert_eq!(r.go(Event::Tab { here: false }), vec![]);
        assert_eq!(r.e.phase, Phase::Ready);
        assert_eq!(
            r.go(Event::Tab { here: true }),
            vec![Effect::Paste("Jeudi me va.".into())]
        );
        assert_eq!(r.e.phase, Phase::Pasted);
        assert_eq!(r.go(Event::Tab { here: true }), vec![]);
    }

    #[test]
    fn a_draft_is_written_again_once_the_conversation_is_allowed() {
        let again = Call {
            turn: 2,
            model: Model::Main,
        };
        let (mut r, old) = Run::ready();
        assert_eq!(r.go(Event::Again(1)), vec![Effect::Ask(again)]);
        assert_eq!(r.e.phase, Phase::Writing);
        // The first answer no longer speaks to anybody.
        r.go(Event::Text(old, DRAFT.into()));
        assert_eq!(r.e.reply.text, None);
        // Still being written: that answer stops first.
        let (mut r, _) = Run::writing();
        assert_eq!(
            r.go(Event::Again(1)),
            vec![Effect::Stop, Effect::Ask(again)]
        );
        // Too late for a draft pasted, closed, or of another turn.
        let (mut r, _) = Run::ready();
        assert_eq!(r.go(Event::Again(7)), vec![]);
        r.go(Event::Tab { here: true });
        assert_eq!(r.go(Event::Again(1)), vec![]);
        assert_eq!(r.e.phase, Phase::Pasted);
    }

    #[test]
    fn the_text_shows_while_it_comes() {
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, "<texte>Jeu".into()));
        assert_eq!(r.e.reply.text.as_deref(), Some("Jeu"));
        r.go(Event::Text(call, "di".into()));
        assert_eq!(r.e.reply.text.as_deref(), Some("Jeudi"));
        assert!(!r.e.wants_tab(true));
    }

    #[test]
    fn a_silent_model_leaves_its_place_to_the_spare() {
        let (mut r, main) = Run::writing();
        assert_eq!(r.wait(7), vec![]);
        assert_eq!(r.wait(1), vec![Effect::Stop, Effect::Ask(SPARE)]);
        // The first one wakes up: nobody listens.
        r.go(Event::Text(main, DRAFT.into()));
        r.go(Event::End(main));
        assert_eq!(r.e.phase, Phase::Writing);
        assert_eq!(r.e.reply, Reply::default());
        assert_eq!(r.wait(8), vec![Effect::Stop]);
        assert_eq!(r.e.phase, Phase::Failed(Reason::Provider));
    }

    #[test]
    fn a_broken_or_empty_answer_asks_the_spare_once() {
        for event in [
            Event::Broken(Run::writing().1, Reason::Provider),
            Event::End(Run::writing().1),
        ] {
            let (mut r, _) = Run::writing();
            assert_eq!(r.go(event), vec![Effect::Stop, Effect::Ask(SPARE)]);
            assert_eq!(
                r.go(Event::Broken(SPARE, Reason::Provider)),
                vec![Effect::Stop]
            );
            assert_eq!(r.e.phase, Phase::Failed(Reason::Provider));
        }
    }

    #[test]
    fn no_switch_after_the_first_text() {
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, "<texte>Jeudi".into()));
        assert_eq!(
            r.go(Event::Broken(call, Reason::Provider)),
            vec![Effect::Stop]
        );
        assert_eq!(r.e.phase, Phase::Failed(Reason::Provider));
        assert_eq!(r.e.reply.text.as_deref(), Some("Jeudi"));
        // Trying again asks the spare, from nothing.
        assert_eq!(
            r.go(Event::Retry),
            vec![Effect::Ask(Call {
                turn: 2,
                model: Model::Spare
            })]
        );
        assert_eq!(r.e.reply, Reply::default());
    }

    #[test]
    fn a_cut_reply_is_never_ready() {
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, DRAFT.into()));
        r.go(Event::Broken(call, Reason::Cut));
        assert_eq!(r.e.phase, Phase::Failed(Reason::Cut));
        assert_eq!(r.go(Event::Tab { here: true }), vec![]);
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, "<texte>sans fin".into()));
        r.go(Event::End(call));
        assert_eq!(r.e.phase, Phase::Failed(Reason::Cut));
    }

    #[test]
    fn a_text_that_goes_on_is_not_silent_but_ends_some_day() {
        let (mut r, call) = Run::writing();
        for _ in 0..12 {
            r.go(Event::Text(call, "mot ".into()));
            assert_eq!(r.wait(7), vec![]);
        }
        r.go(Event::Text(call, "mot ".into()));
        assert_eq!(r.wait(7), vec![Effect::Stop]);
        assert_eq!(r.e.phase, Phase::Failed(Reason::Cut));
    }

    #[test]
    fn a_refusal_sends_nothing() {
        for (event, from) in [
            (Event::Refused(1, Reason::Private), Reason::Private),
            (
                Event::Refused(1, Reason::NothingHeard),
                Reason::NothingHeard,
            ),
        ] {
            let mut r = Run::new();
            r.go(Event::Press);
            r.go(Event::Released);
            assert_eq!(r.go(event), vec![]);
            assert_eq!(r.e.phase, Phase::Failed(from));
            // Nothing was asked: nothing to try again.
            assert_eq!(r.go(Event::Retry), vec![]);
        }
    }

    #[test]
    fn a_new_press_replaces_what_is_being_written() {
        let (mut r, old) = Run::writing();
        assert_eq!(r.go(Event::Press), vec![Effect::Stop]);
        r.go(Event::Text(old, DRAFT.into()));
        assert_eq!(
            (r.e.phase, r.e.reply.clone()),
            (Phase::Listening, Reply::default())
        );
    }

    #[test]
    fn a_cancelled_turn_never_speaks_for_the_next() {
        let mut r = Run::new();
        r.go(Event::Press);
        r.go(Event::Released);
        r.go(Event::Escape);
        r.go(Event::Press);
        r.go(Event::Released);
        assert_eq!(r.go(Event::Heard(1)), vec![]);
        assert_eq!(r.go(Event::Refused(1, Reason::Private)), vec![]);
        assert_eq!(r.e.phase, Phase::Reading);
        assert_eq!(r.go(Event::Heard(2)).len(), 1);
    }

    #[test]
    fn a_dictation_started_while_reading_closes_weaver() {
        let mut r = Run::new();
        r.go(Event::Press);
        r.go(Event::Released);
        r.go(Event::DictationStarted);
        assert_eq!(r.go(Event::Heard(1)), vec![]);
        assert_eq!(r.e.phase, Phase::Closed);
    }

    #[test]
    fn a_model_may_think_a_while_not_forever() {
        let (mut r, call) = Run::writing();
        for _ in 0..4 {
            assert_eq!(r.wait(7), vec![]);
            r.go(Event::Text(call, String::new()));
        }
        assert_eq!(r.wait(2), vec![Effect::Stop, Effect::Ask(SPARE)]);
    }

    #[test]
    fn empty_pieces_after_the_text_are_silence() {
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, "<texte>Jeudi".into()));
        r.wait(7);
        r.go(Event::Text(call, String::new()));
        assert_eq!(r.wait(1), vec![Effect::Stop]);
        assert_eq!(r.e.phase, Phase::Failed(Reason::Cut));
    }

    #[test]
    fn no_spare_once_the_time_is_over() {
        let (mut r, call) = Run::writing();
        r.now += Duration::from_secs(90);
        assert_eq!(
            r.go(Event::Broken(call, Reason::Provider)),
            vec![Effect::Stop]
        );
        assert_eq!(r.e.phase, Phase::Failed(Reason::Provider));
    }

    #[test]
    fn a_draft_too_late_is_not_ready() {
        let (mut r, call) = Run::writing();
        r.go(Event::Text(call, DRAFT.into()));
        r.now += Duration::from_secs(90);
        assert_eq!(r.go(Event::End(call)), vec![Effect::Stop]);
        assert_eq!(r.e.phase, Phase::Failed(Reason::Cut));
    }

    /// The rules of the TLA+ model, on the engine itself, over every order.
    #[test]
    fn every_order_of_events() {
        let start = Instant::now();
        let mut seen = HashSet::new();
        let mut todo = VecDeque::from([(Engine::new(start), start, 0u32)]);
        let mut states = 0;
        while let Some((engine, now, pastes)) = todo.pop_front() {
            // Time only counts while writing.
            let clock =
                (engine.phase == Phase::Writing).then(|| (now - engine.alive, now - engine.heard));
            let key = format!(
                "{:?}|{:?}|{:?}|{pastes}|{clock:?}",
                engine.phase, engine.reply, engine.call
            );
            if !seen.insert(key) || engine.call.turn > 2 || engine.stream.len() > 40 {
                continue;
            }
            states += 1;
            let calls = (0..=2)
                .flat_map(|turn| [Model::Main, Model::Spare].map(|model| Call { turn, model }));
            let mut events = vec![
                (Event::Press, 0),
                (Event::Released, 0),
                (Event::Heard(1), 0),
                (Event::Heard(2), 0),
                (Event::Refused(1, Reason::NothingHeard), 0),
                (Event::Tick, 0),
                (Event::Tick, 9),
                (Event::Retry, 0),
                (Event::Again(1), 0),
                (Event::Again(2), 0),
                (Event::Escape, 0),
                (Event::DictationStarted, 0),
                (Event::Tab { here: true }, 0),
                (Event::Tab { here: false }, 0),
            ];
            for c in calls {
                events.extend([
                    (
                        Event::Text(c, format!("<texte>{}-{:?}", c.turn, c.model)),
                        0,
                    ),
                    (Event::Text(c, "</texte>".into()), 0),
                    (Event::End(c), 0),
                    (Event::Broken(c, Reason::Provider), 0),
                ]);
            }
            for (event, wait) in events {
                let (mut e, now) = (engine.clone(), now + Duration::from_secs(wait));
                let shown = e.reply.text.is_some();
                let effects = e.step(event.clone(), now);
                let trace = format!("{:?} --{event:?}--> {:?}", engine.phase, e.phase);
                if let Some(text) = &e.reply.text {
                    assert!(
                        text.starts_with(&format!("{}-{:?}", e.call.turn, e.call.model)),
                        "someone else's text: {trace} {text}"
                    );
                }
                if matches!(e.phase, Phase::Ready | Phase::Pasted) {
                    assert!(e.reply.complete, "{trace}");
                }
                if event == Event::DictationStarted && engine.phase != Phase::Listening {
                    assert_eq!(e.phase, Phase::Closed, "{trace}");
                }
                if event == Event::Escape {
                    assert_eq!(e.phase, Phase::Closed, "{trace}");
                }
                let mut pastes = if e.call.turn == engine.call.turn {
                    pastes
                } else {
                    0
                };
                for effect in effects {
                    match effect {
                        Effect::Paste(_) => {
                            assert_eq!(
                                (event.clone(), engine.phase),
                                (Event::Tab { here: true }, Phase::Ready),
                                "{trace}"
                            );
                            pastes += 1;
                        }
                        Effect::Ask(c) => {
                            assert_eq!((c, e.phase), (e.call, Phase::Writing), "{trace}");
                            assert!(
                                !shown || c.turn != engine.call.turn,
                                "switched after a text: {trace}"
                            );
                        }
                        Effect::Stop => {}
                    }
                }
                assert!(pastes <= 1, "{trace}");
                todo.push_back((e, now, pastes));
            }
        }
        assert!(states > 40, "{states}");
    }
}
