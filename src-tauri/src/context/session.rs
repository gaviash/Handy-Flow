//! Plan 2: the page around the destination is read while the user speaks.
//! A session starts at key press and walks the page (the slow part of a
//! reading). At release everything else is read again as before — password,
//! site, exclusions, field, selection, caret — and the page walk is reused
//! only when the focus is still on the very same field. Nothing read is sent
//! anywhere before release; a cancelled dictation drops the session.

use std::sync::{mpsc, Mutex};

/// The page texts read at key press, and the field they were read around.
/// Memory only: never kept in a report or sent as is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageReading {
    pub window: isize,
    /// UIA runtime id of the focused field; never empty here.
    pub element: Vec<i32>,
    pub texts: Vec<String>,
}

impl PageReading {
    /// Usable at release only for the same window and the same field.
    pub fn holds_for(&self, window: isize, element: &[i32]) -> bool {
        !element.is_empty()
            && !self.texts.is_empty()
            && self.window == window
            && self.element == element
    }
}

pub struct Session {
    page: mpsc::Receiver<Option<PageReading>>,
}

impl Session {
    pub fn start(read: impl FnOnce() -> Option<PageReading> + Send + 'static) -> Self {
        let (tx, page) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read());
        });
        Self { page }
    }

    /// The release reading, given the page walk from key press when it is
    /// ready. Never waits for it: a late one is simply not used.
    pub fn finish<T>(self, read: impl FnOnce(Option<PageReading>) -> T) -> T {
        read(self.page.try_recv().ok().flatten())
    }
}

static CURRENT: Mutex<Option<Session>> = Mutex::new(None);

/// Opens this dictation's session; a previous one is dropped.
pub fn begin(read: impl FnOnce() -> Option<PageReading> + Send + 'static) {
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
    use std::time::{Duration, Instant};

    fn page(window: isize, element: &[i32]) -> Option<PageReading> {
        Some(PageReading {
            window,
            element: element.to_vec(),
            texts: vec!["On déploie Zorblax.".into()],
        })
    }

    #[test]
    fn release_gets_the_page_read_while_speaking() {
        let s = Session::start(|| page(1, &[4, 2]));
        std::thread::sleep(Duration::from_millis(50));
        let got = s.finish(|p| p);
        assert_eq!(got, page(1, &[4, 2]));
    }

    #[test]
    fn release_never_waits_for_the_press_reading() {
        let s = Session::start(|| {
            std::thread::sleep(Duration::from_millis(500));
            page(1, &[4, 2])
        });
        let started = Instant::now();
        let got = s.finish(|p| p);
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(got, None);
    }

    #[test]
    fn the_page_holds_only_for_the_same_window_and_field() {
        let p = page(1, &[4, 2]).unwrap();
        assert!(p.holds_for(1, &[4, 2]));
        assert!(!p.holds_for(1, &[4, 3]));
        assert!(!p.holds_for(2, &[4, 2]));
        assert!(!p.holds_for(1, &[]));
        // An empty walk (no Document yet at key press) is done again.
        let empty = PageReading {
            texts: Vec::new(),
            ..p
        };
        assert!(!empty.holds_for(1, &[4, 2]));
    }

    #[test]
    fn only_the_latest_session_is_kept_and_cancel_drops_it() {
        begin(|| page(1, &[1]));
        begin(|| page(2, &[2]));
        let s = take().expect("a session");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.finish(|p| p), page(2, &[2]));
        assert!(take().is_none());
        begin(|| page(3, &[3]));
        discard();
        assert!(take().is_none());
    }
}
