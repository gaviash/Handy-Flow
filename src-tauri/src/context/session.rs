//! Plan 2: the destination is read while the user speaks. A session starts at
//! key press; at release a quick check of the focus decides whether that
//! reading still holds (same window, same field) or the field is read again,
//! as before. Nothing read is sent anywhere before release; a cancelled
//! dictation drops the session and everything it read.

use super::Capture;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// The focused field at release, from the quick check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    pub window: isize,
    /// UIA runtime id; empty when unknown.
    pub element: Vec<i32>,
    /// `None`: the field didn't answer the password check.
    pub password: Option<bool>,
}

/// An unreadable field (Chrome waking its accessibility, C5) is read once
/// more after this, while the user is still speaking.
const RETRY_AFTER: Duration = Duration::from_millis(300);
/// The press reading's own deadline (700 ms) and some slack: a release that
/// comes before it ends waits for it, as the release reading did before.
const PRESS_WAIT: Duration = Duration::from_millis(800);

pub struct Session {
    readings: mpsc::Receiver<Capture>,
    released: Arc<AtomicBool>,
}

impl Session {
    pub fn start(read: impl Fn() -> Capture + Send + 'static) -> Self {
        let (tx, readings) = mpsc::channel();
        let released = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&released);
        std::thread::spawn(move || {
            let cap = read();
            let retry = cap.focus.is_some() && cap.field.is_none() && !cap.sensitive;
            let _ = tx.send(cap);
            if retry {
                std::thread::sleep(RETRY_AFTER);
                if !done.load(Ordering::SeqCst) {
                    let again = read();
                    if again.field.is_some() {
                        let _ = tx.send(again);
                    }
                }
            }
        });
        Self { readings, released }
    }

    /// The reading for this dictation: the one done while speaking when the
    /// focus is still on that field, otherwise `again()` (today's reading).
    pub fn finish(self, now: Option<Focus>, again: impl FnOnce() -> Capture) -> Capture {
        self.released.store(true, Ordering::SeqCst);
        let mut latest = self.readings.recv_timeout(PRESS_WAIT).ok();
        while let Ok(cap) = self.readings.try_recv() {
            latest = Some(cap);
        }
        let (Some(mut cap), Some(now)) = (latest, now) else {
            log::debug!("Context: no reading from key press or no focus; reading it now");
            return again();
        };
        let same = !now.element.is_empty()
            && cap
                .focus
                .as_ref()
                .is_some_and(|(w, e)| *w == now.window && *e == now.element);
        if !same {
            log::debug!("Context: the focus moved since key press; reading it again");
            return again();
        }
        log::debug!("Context: the reading from key press holds");
        if now.password == Some(true) {
            cap.sensitive = true;
            cap.password_checked = true;
            cap.field = None;
            cap.names.clear();
            cap.terms.clear();
        }
        cap
    }
}

static CURRENT: Mutex<Option<Session>> = Mutex::new(None);

/// Opens this dictation's session; a previous one is dropped.
pub fn begin(read: impl Fn() -> Capture + Send + 'static) {
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Session::start(read));
}

pub fn take() -> Option<Session> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Cancelled dictation: whatever was read is dropped.
pub fn discard() {
    drop(take());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Capture, Field};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn read_at(window: isize, element: &[i32]) -> Capture {
        Capture {
            focus: Some((window, element.to_vec())),
            password_checked: true,
            terms: vec!["Zorblax".into()],
            names: vec!["Kasimir Zbignowski".into()],
            field: Some(Field::default()),
            ..Default::default()
        }
    }

    fn focus(window: isize, element: &[i32], password: bool) -> Option<Focus> {
        Some(Focus {
            window,
            element: element.to_vec(),
            password: Some(password),
        })
    }

    fn never() -> Capture {
        panic!("the field was read again")
    }

    #[test]
    fn release_uses_the_reading_done_while_speaking() {
        let s = Session::start(|| read_at(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        let cap = s.finish(focus(1, &[4, 2], false), never);
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(cap.terms, vec!["Zorblax".to_string()]);
    }

    #[test]
    fn another_field_at_release_is_read_again() {
        let s = Session::start(|| read_at(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let cap = s.finish(focus(1, &[9], false), || read_at(1, &[9]));
        assert_eq!(cap.focus, Some((1, vec![9])));
        let s = Session::start(|| read_at(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let cap = s.finish(focus(2, &[4, 2], false), || read_at(2, &[4, 2]));
        assert_eq!(cap.focus, Some((2, vec![4, 2])));
    }

    #[test]
    fn an_unknown_focus_at_release_is_read_again() {
        let s = Session::start(|| read_at(1, &[4, 2]));
        let cap = s.finish(None, || Capture::default());
        assert!(cap.terms.is_empty());
        // A press reading without focus can't be matched either.
        let s = Session::start(Capture::default);
        let cap = s.finish(focus(1, &[4, 2], false), || read_at(1, &[4, 2]));
        assert_eq!(cap.terms, vec!["Zorblax".to_string()]);
    }

    #[test]
    fn a_slow_press_reading_is_awaited_not_repeated() {
        let s = Session::start(|| {
            std::thread::sleep(Duration::from_millis(300));
            read_at(1, &[4, 2])
        });
        let cap = s.finish(focus(1, &[4, 2], false), never);
        assert_eq!(cap.terms, vec!["Zorblax".to_string()]);
    }

    #[test]
    fn an_unreadable_field_is_read_again_after_300_ms() {
        let reads = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&reads);
        let s = Session::start(move || {
            let mut cap = read_at(1, &[4, 2]);
            if r.fetch_add(1, Ordering::SeqCst) == 0 {
                cap.field = None;
            }
            cap
        });
        std::thread::sleep(Duration::from_millis(600));
        let cap = s.finish(focus(1, &[4, 2], false), never);
        assert!(cap.field.is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_password_at_release_keeps_nothing() {
        let s = Session::start(|| read_at(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let cap = s.finish(focus(1, &[4, 2], true), never);
        assert!(cap.sensitive && cap.password_checked);
        assert!(cap.field.is_none() && cap.terms.is_empty() && cap.names.is_empty());
    }

    /// Plan 2 decision 4 (choice of 26/11): an unanswered password check
    /// keeps today's rules, no stricter.
    #[test]
    fn an_unchecked_password_keeps_todays_rules() {
        let s = Session::start(|| read_at(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let mut now = focus(1, &[4, 2], false);
        now.as_mut().unwrap().password = None;
        let cap = s.finish(now, never);
        assert!(!cap.sensitive && cap.password_checked);
        assert_eq!(cap.terms, vec!["Zorblax".to_string()]);
    }

    #[test]
    fn only_the_latest_session_is_kept_and_cancel_drops_it() {
        begin(|| read_at(1, &[1]));
        begin(|| read_at(2, &[2]));
        let s = take().expect("a session");
        let cap = s.finish(focus(2, &[2], false), never);
        assert_eq!(cap.focus, Some((2, vec![2])));
        assert!(take().is_none());
        begin(|| read_at(3, &[3]));
        discard();
        assert!(take().is_none());
    }
}
