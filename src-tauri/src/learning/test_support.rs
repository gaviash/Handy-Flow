//! Helpers shared by the learning tests.

use super::store::{Learned, WordKind};

pub(super) fn word(
    term: &str,
    heard: &str,
    count: u32,
    last_seen: i64,
    kind: WordKind,
    active: bool,
) -> Learned {
    Learned {
        term: term.into(),
        heard: vec![heard.into()],
        count,
        last_seen,
        kind,
        active,
        used: 0,
        source: Default::default(),
        apps: Vec::new(),
        trial: false,
        kept_count: 0,
    }
}
