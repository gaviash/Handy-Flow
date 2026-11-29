//! Correction tracking state machine (plan 3): reads the pasted field until
//! the user is done, then says what was kept and why the watch ended. No I/O:
//! readings and time come from the caller.

use std::time::{Duration, Instant};

use super::text::{
    align, copies, cut_short, locate, locate_tail, mismatch, plausible, region, region_near, unify,
    Located,
};

/// Plan 3 (W4): a fix made up to 5 min after the paste is still read.
const WINDOW: Duration = Duration::from_secs(300);

/// Why an observation ended (Wispr's end reasons, EX-3; plan 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Window,
    NextDictation,
    /// Enter, then the field emptied or replaced within 2 s.
    Sent,
    Emptied,
    AroundChanged,
    /// Read, but never like the dictation (rule 15).
    OtherText,
    NotFound,
    /// Several copies of the pasted text, none told apart.
    Ambiguous,
    TooLong,
    Unreadable,
    /// Not watched at all, and why ("focus": another window).
    NotWatched(&'static str),
}

impl End {
    /// The history's reason when nothing was kept (plan 3, H7); never text.
    pub fn reason(self) -> &'static str {
        match self {
            End::NotFound => "not_found",
            End::Ambiguous => "ambiguous",
            End::TooLong => "too_long",
            End::OtherText | End::AroundChanged => "other_text",
            End::Sent | End::Emptied => "nothing",
            End::NotWatched("field") => "unreadable",
            End::NotWatched(why) => why,
            End::Window | End::NextDictation | End::Unreadable => "unreadable",
        }
    }
}

/// What the history says of an observation (plan 3, rule 9): its correction
/// went to the learning models, nothing to learn, or why nothing was read.
pub(super) fn motif(end: End, kept: bool, sent_to_learn: bool) -> &'static str {
    match (kept, sent_to_learn) {
        (true, true) => "pending",
        (true, false) => "nothing",
        _ => end.reason(),
    }
}

/// Plan 3, rule 2: first reading once the paste had time to land, every
/// 300 ms for 10 s and for 10 s after each change, then every 2 s.
const FIRST_READ: Duration = Duration::from_millis(250);
const FAST: Duration = Duration::from_millis(300);
const SLOW: Duration = Duration::from_secs(2);
const BUSY: Duration = Duration::from_secs(10);
/// Every 300 ms for the first minute, as before plan 3: a fix made just before
/// sending is read (final review).
const FIRST_MINUTE: Duration = Duration::from_secs(60);
/// Rule 3: no successful reading for this long ends the observation.
const BLIND: Duration = Duration::from_secs(8);
/// The paste can take this long to show up.
const LAND: Duration = Duration::from_secs(3);
/// Enter, then the field emptied or replaced within this: sent.
const SENT: Duration = Duration::from_secs(2);
pub fn interval(since_start: Duration, since_change: Duration) -> Duration {
    if since_start < FIRST_MINUTE || since_change < BUSY {
        FAST
    } else {
        SLOW
    }
}

/// Placeholders read back as the field's text after a send (plan 3, rule 12;
/// the history's wrong kept texts).
const PLACEHOLDERS: [&str; 3] = [
    "Ask Codex to do anything",
    "Queue another message…",
    "ctrl esc to focus or unfocus Claude",
];

fn shown_empty(text: &str) -> bool {
    let text = text.trim();
    text.is_empty() || PLACEHOLDERS.contains(&text)
}

/// Plan 3, rule 14: the dictation ends at its last word still there; a new
/// line after it, or 4 words or more, were typed after it.
fn bound<'a>(region: &'a str, inserted: &str) -> &'a str {
    let spans: Vec<(usize, &str)> = region
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - region.as_ptr() as usize, w))
        .collect();
    let a: Vec<&str> = inserted.split_whitespace().collect();
    let last = if spans.len() >= a.len() && spans.iter().zip(&a).all(|(s, w)| s.1 == *w) {
        // The dictation unchanged at the start: no alignment needed.
        a.len().checked_sub(1)
    } else {
        // shortcut: past 1 000 000 cells (it runs at every reading) the region
        // is left whole, then too long to be plausible. Upgrade: a cheaper
        // alignment if a long fixed dictation followed by a long text must be bounded.
        if a.len() * spans.len() > 1_000_000 {
            return region;
        }
        // Reversed, ties go to the earliest words: the dictation starts the region.
        let a: Vec<&str> = a.into_iter().rev().collect();
        let b: Vec<&str> = spans.iter().rev().map(|s| s.1).collect();
        align(&a, &b)
            .iter()
            .filter(|t| t.1.is_some())
            .filter_map(|t| t.2)
            .min()
            .map(|first| spans.len() - 1 - first)
    };
    let Some(last) = last else {
        return region;
    };
    let end = spans[last].0 + spans[last].1.len();
    let rest = &region[end..];
    let line = rest.find('\n').map_or(rest, |i| &rest[..i]);
    if line.split_whitespace().count() >= 4 {
        &region[..end]
    } else {
        &region[..end + line.len()]
    }
}

/// Plan 3: one observation of a pasted text, reading by reading, with no
/// clock or field of its own, so tests drive it.
#[derive(Debug, Clone)]
pub struct Watch {
    inserted: String,
    terminal: bool,
    /// The field around the caret at release.
    before: String,
    after: String,
    started: Instant,
    /// Last successful reading.
    ok: Instant,
    changed: Instant,
    enter: Option<Instant>,
    reads: u32,
    anchors: Option<(String, String)>,
    /// Terminal: the lines the dictation took when found (wrapped or not).
    lines: usize,
    /// Last region read, and last one that was plausible (rule 15).
    prev: Option<String>,
    plausible: Option<String>,
    /// What the field showed before the paste and lost when the paste
    /// landed: its prompt (claude.ai), which coming back means emptied.
    ghost: Option<String>,
    /// Sent, then never read again: kept, taught only if stable (R7).
    sent_unread: bool,
    /// The last region read was the same as the one before it.
    stable: bool,
    /// Chars of the last reading, for the log.
    last_len: Option<usize>,
}

impl Watch {
    pub fn new(inserted: &str, terminal: bool, before: &str, after: &str, now: Instant) -> Self {
        Self {
            inserted: unify(inserted.trim()),
            terminal,
            before: unify(before),
            after: unify(after),
            started: now,
            ok: now,
            changed: now,
            enter: None,
            reads: 0,
            anchors: None,
            lines: 1,
            prev: None,
            plausible: None,
            ghost: None,
            sent_unread: false,
            stable: false,
            last_len: None,
        }
    }

    /// How long until the next reading.
    pub fn wait(&self, now: Instant) -> Duration {
        if self.reads == 0 {
            FIRST_READ
        } else {
            interval(now - self.started, now - self.changed)
        }
    }

    /// The field no longer exists. After Enter, claude.ai replaced its input
    /// on sending (plan 3, part E); otherwise, one more failed reading.
    pub fn gone(&mut self, now: Instant) -> Option<End> {
        let sent = self
            .enter
            .is_some_and(|e| now.saturating_duration_since(e) <= SENT);
        if self.anchors.is_some() && sent {
            self.reads += 1;
            self.last_len = None;
            self.sent_unread = true;
            return Some(End::Sent);
        }
        self.read(now, None)
    }

    /// Enter went down within the send delay: only then is it worth asking
    /// whether the field left its page.
    pub fn just_entered(&self, now: Instant) -> bool {
        self.enter
            .is_some_and(|e| now.saturating_duration_since(e) <= SENT)
    }

    /// Enter went down.
    pub fn enter(&mut self, now: Instant) {
        self.enter = Some(now);
        // Read soon: a send shows within a moment.
        self.changed = now;
    }

    /// The dictation's region in a reading, once its anchors are known.
    fn cut(&self, text: &str) -> Option<String> {
        let (b, a) = self.anchors.as_ref()?;
        if self.terminal {
            region_near(text, b, a, self.lines)
        } else if a.trim().is_empty() {
            region(text, b, a).map(|r| bound(r, &self.inserted))
        } else {
            // Between the dictation and the text after it: still its place.
            region(text, b, a)
        }
        .map(|r| r.trim().to_string())
    }

    /// Rule 4, relaxed between two anchors still there. A last word cut
    /// short ("Raycaster" → "Raycast") counts only once read twice the same:
    /// a held erase passes through such fragments once each.
    fn fits(&self, region: &str) -> bool {
        plausible(&self.inserted, region, self.bounded())
            && (!cut_short(&self.inserted, region) || self.prev.as_deref() == Some(region))
    }

    /// Empty, a known placeholder, or the prompt the field showed before the
    /// paste back again (claude.ai, sent with the mouse). Text the field held
    /// before the paste stays text: erasing the dictation is no send.
    fn looks_empty(&self, text: &str) -> bool {
        shown_empty(text) || self.ghost.as_deref() == Some(text.trim())
    }

    /// Whether what was kept may teach (R7). When the field was never read
    /// again after a send, or the final reading after an emptying failed,
    /// only a last reading seen twice the same is certain enough: a fix
    /// read again and again before Enter in claude.ai still teaches.
    pub fn may_learn(&self, end: End, final_read: Option<&str>) -> bool {
        let unconfirmed = self.sent_unread || (end == End::Emptied && final_read.is_none());
        !unconfirmed || self.stable
    }

    /// For the log, never the text: how the field looked at the end.
    pub fn diagnosis(&self, final_read: Option<&str>) -> String {
        let fin = final_read.map(unify);
        format!(
            "field at the end: {}, looks empty: {}, Enter seen: {}, gone: {}, anchors {}/{} chars",
            fin.as_ref()
                .map(|t| t.chars().count())
                .or(self.last_len)
                .map_or("unread".to_string(), |n| format!("{n} chars")),
            fin.as_ref().is_some_and(|t| self.looks_empty(t)),
            self.enter.is_some(),
            self.sent_unread,
            self.anchors.as_ref().map_or(0, |a| a.0.chars().count()),
            self.anchors.as_ref().map_or(0, |a| a.1.chars().count()),
        )
    }

    fn bounded(&self) -> bool {
        self.anchors
            .as_ref()
            .is_some_and(|(b, a)| !b.trim().is_empty() && !a.trim().is_empty())
    }

    /// One reading (`None`: it failed or timed out); `Some` ends the observation.
    pub fn read(&mut self, now: Instant, text: Option<&str>) -> Option<End> {
        self.reads += 1;
        self.last_len = text.map(|t| t.chars().count());
        let Some(text) = text.map(unify) else {
            return (now - self.ok >= BLIND).then_some(End::Unreadable);
        };
        self.ok = now;
        let sent = self
            .enter
            .is_some_and(|e| now.saturating_duration_since(e) <= SENT);
        if !self.terminal && text.chars().count() > crate::context::WATCH_CHARS {
            return Some(End::TooLong);
        }
        if self.looks_empty(&text) {
            return match (&self.anchors, sent) {
                // Rule 13: the paste may not have landed yet.
                (None, _) if now - self.started < LAND => None,
                (Some(_), true) => Some(End::Sent),
                _ => Some(End::Emptied),
            };
        }
        if self.anchors.is_none() {
            let found = if self.terminal {
                locate_tail(&text, &self.inserted)
            } else {
                locate(&text, &self.inserted, &self.before, &self.after)
            };
            match found {
                Located::Found(b, a) => {
                    // Nothing of what the field showed before is left: it was
                    // a prompt, not text (claude.ai's "Reply to Claude…").
                    let (was_before, was_after) = (self.before.trim(), self.after.trim());
                    let left = |s: &str| !s.is_empty() && text.contains(s);
                    if !(was_before.is_empty() && was_after.is_empty())
                        && !left(was_before)
                        && !left(was_after)
                    {
                        self.ghost =
                            Some(format!("{}{}", self.before, self.after).trim().to_string());
                    }
                    if self.terminal {
                        if let [r] = copies(&text, &self.inserted).as_slice() {
                            self.lines = text[r.clone()].matches('\n').count() + 1;
                        }
                    }
                    // Blanks that came with the paste tell nothing, and an
                    // editor drops them as the text is edited (claude.ai ends
                    // a paragraph with a new line). Blanks already there at
                    // release stay anchors; a terminal keeps all (its R6 guard).
                    let came = |s: &str, at_release: &str| {
                        let blank_side = !at_release.is_empty() && at_release.trim().is_empty();
                        !self.terminal && s.trim().is_empty() && s != at_release && !blank_side
                    };
                    let b = if came(&b, &self.before) {
                        String::new()
                    } else {
                        b
                    };
                    let a = if came(&a, &self.after) {
                        String::new()
                    } else {
                        a
                    };
                    self.anchors = Some((b, a));
                }
                _ if now - self.started < LAND => return None,
                Located::Missing => {
                    log::debug!("Learning: {}", mismatch(&text, &self.inserted));
                    return Some(End::NotFound);
                }
                Located::Ambiguous => return Some(End::Ambiguous),
            }
        }
        let Some(r) = self.cut(&text) else {
            // Text typed outside the dictation (Wispr: anchor_mismatch).
            return Some(if sent { End::Sent } else { End::AroundChanged });
        };
        let ok = self.fits(&r);
        // Enter, then another text in its place: the next message. A fix
        // then Enter for a new line (a mail) is still followed, even one not
        // read twice yet.
        if sent && !plausible(&self.inserted, &r, self.bounded()) {
            return Some(End::Sent);
        }
        self.stable = self.prev.as_ref() == Some(&r);
        if !self.stable {
            self.changed = now;
        }
        if ok {
            self.plausible = Some(r.clone());
        }
        self.prev = Some(r);
        (now - self.started >= WINDOW).then_some(End::Window)
    }

    /// How many readings the field took, for the observation's log.
    pub fn reads(&self) -> u32 {
        self.reads
    }

    /// What the user kept once the observation ended, and the end to record.
    /// `final_read` is the field read once more at the end (`None`: it
    /// failed, so nothing is certain, R7). Sent keeps the last plausible
    /// reading; emptied by hand, only a plausible last one (rule 15).
    pub fn kept(&self, end: End, final_read: Option<&str>) -> (End, Option<String>) {
        match self.keep(end, final_read) {
            // Rule 15: read, but never like the dictation (a terminal region
            // cut short by a word repeated after it).
            // A failure end (unreadable, not found…) stays what it is.
            (
                End::Window | End::NextDictation | End::Sent | End::Emptied | End::AroundChanged,
                None,
            ) if self.prev.is_some() && self.plausible.is_none() => (End::OtherText, None),
            kept => kept,
        }
    }

    fn keep(&self, end: End, final_read: Option<&str>) -> (End, Option<String>) {
        // Emptied was seen by a reading: a failed one after it changes nothing.
        let final_read = final_read.or((end == End::Emptied).then_some(""));
        match end {
            End::Sent => (end, self.plausible.clone()),
            End::Window | End::NextDictation | End::Emptied | End::AroundChanged => {
                // Cut at the limit, it may hold half a word: as a failed reading.
                let Some(text) = final_read
                    .filter(|t| self.terminal || t.chars().count() <= crate::context::WATCH_CHARS)
                    .map(unify)
                else {
                    return (end, None);
                };
                // The last reading counts only if the watch took it (a cut
                // word read once is not).
                let last = self
                    .prev
                    .clone()
                    .filter(|p| self.plausible.as_deref() == Some(p.as_str()));
                let last = if end == End::Emptied {
                    last
                } else {
                    last.or_else(|| self.plausible.clone())
                };
                if self.looks_empty(&text) {
                    (end, last)
                } else {
                    match self.cut(&text) {
                        // Erased whole, the text around it still there.
                        Some(r) if r.is_empty() => (end, None),
                        Some(r) if self.fits(&r) => (end, Some(r)),
                        Some(_) => (end, last),
                        // Wispr anchor_mismatch_transcript_intact.
                        None => {
                            let intact = self.bounded()
                                || self
                                    .prev
                                    .as_ref()
                                    .is_some_and(|p| text.contains(p.as_str()));
                            (End::AroundChanged, last.filter(|_| intact))
                        }
                    }
                }
            }
            _ => (end, None),
        }
    }
}

#[cfg(test)]
mod tests;
