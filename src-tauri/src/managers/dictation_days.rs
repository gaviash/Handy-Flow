//! What was dictated each day, in numbers only: no text, no app. Kept apart
//! from the history, whose retention deletes old dictations.

use anyhow::Result;
use chrono::{DateTime, Local, NaiveDate};
use rusqlite::{params, Connection};

/// Below this much measured speech, a pace means nothing.
const PACE_AFTER_MS: u64 = 60_000;

const CREATE: &str = "CREATE TABLE dictation_days (
    day TEXT PRIMARY KEY,
    dictations INTEGER NOT NULL,
    words INTEGER NOT NULL,
    spoken_words INTEGER NOT NULL,
    speech_ms INTEGER NOT NULL
);";

/// One local calendar day.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub day: NaiveDate,
    pub dictations: u32,
    pub words: u32,
    /// Words said during `speech_ms`; those of unmeasured speech are left out.
    pub spoken_words: u32,
    pub speech_ms: u64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub dictations: u32,
    pub words: u32,
    pub words_today: u32,
    pub since: Option<NaiveDate>,
    /// Words a minute, once enough speech was measured.
    pub pace: Option<u32>,
    /// Days in a row, up to today, or to yesterday until today's first.
    pub streak: u32,
}

fn count_words(text: &str) -> u32 {
    text.split_whitespace().count() as u32
}

fn local_day(timestamp: i64) -> NaiveDate {
    DateTime::from_timestamp(timestamp, 0)
        .unwrap_or_default()
        .with_timezone(&Local)
        .date_naive()
}

/// Creates the table and fills it from the history, once. A starred dictation
/// outlives its neighbours: the ones older than all others are left out, or
/// the first day would be followed by months of nothing.
pub fn init(conn: &mut Connection) -> Result<()> {
    let exists: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'dictation_days'",
        [],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.execute_batch(CREATE)?;
    let past: Vec<(i64, String)> = tx
        .prepare(
            "SELECT timestamp, COALESCE(post_processed_text, transcription_text)
             FROM transcription_history
             WHERE source_name IS NULL AND transcription_text != '' AND timestamp >= (
                SELECT COALESCE(MIN(timestamp), 0) FROM transcription_history
                WHERE source_name IS NULL AND saved = 0
             )",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (timestamp, text) in past {
        // How long it took to say was never kept.
        record(&tx, timestamp, &text, &text, 0)?;
    }
    Ok(tx.commit()?)
}

/// Counts one dictation: what was `delivered`, what was `said`, and for how
/// long, 0 when that wasn't measured.
pub fn record(
    conn: &Connection,
    timestamp: i64,
    delivered: &str,
    said: &str,
    speech_ms: u64,
) -> Result<()> {
    let spoken_words = if speech_ms > 0 { count_words(said) } else { 0 };
    conn.execute(
        "INSERT INTO dictation_days (day, dictations, words, spoken_words, speech_ms)
         VALUES (?1, 1, ?2, ?3, ?4)
         ON CONFLICT(day) DO UPDATE SET
            dictations = dictations + 1,
            words = words + excluded.words,
            spoken_words = spoken_words + excluded.spoken_words,
            speech_ms = speech_ms + excluded.speech_ms",
        params![
            local_day(timestamp).to_string(),
            count_words(delivered),
            spoken_words,
            speech_ms as i64,
        ],
    )?;
    Ok(())
}

/// Every day with a dictation, oldest first.
pub fn load(conn: &Connection) -> Result<Vec<Day>> {
    let rows = conn
        .prepare(
            "SELECT day, dictations, words, spoken_words, speech_ms
             FROM dictation_days ORDER BY day",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(day, dictations, words, spoken_words, speech_ms)| {
            Ok(Day {
                day: day.parse()?,
                dictations,
                words,
                spoken_words,
                speech_ms: speech_ms as u64,
            })
        })
        .collect()
}

/// `days`, oldest first, as seen on `today`.
pub fn summary(days: &[Day], today: NaiveDate) -> Summary {
    let on = |date: NaiveDate| days.iter().find(|d| d.day == date);
    let speech_ms: u64 = days.iter().map(|d| d.speech_ms).sum();
    let spoken: u64 = days.iter().map(|d| u64::from(d.spoken_words)).sum();
    let last = if on(today).is_some() {
        Some(today)
    } else {
        today.pred_opt()
    };
    Summary {
        dictations: days.iter().map(|d| d.dictations).sum(),
        words: days.iter().map(|d| d.words).sum(),
        words_today: on(today).map_or(0, |d| d.words),
        since: days.first().map(|d| d.day),
        pace: (speech_ms >= PACE_AFTER_MS).then(|| (spoken * 60_000 / speech_ms) as u32),
        streak: std::iter::successors(last, |d| d.pred_opt())
            .take_while(|d| on(*d).is_some())
            .count() as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn day(d: u32, words: u32, spoken_words: u32, speech_ms: u64) -> Day {
        Day {
            day: date(d),
            dictations: 1,
            words,
            spoken_words,
            speech_ms,
        }
    }

    #[test]
    fn totals_and_today_are_told_apart() {
        let days = [day(1, 100, 0, 0), day(24, 30, 0, 0)];
        let s = summary(&days, date(24));
        assert_eq!((s.dictations, s.words, s.words_today), (2, 130, 30));
        assert_eq!(s.since, Some(date(1)));
        assert_eq!(summary(&days, date(25)).words_today, 0);
        assert_eq!(summary(&[], date(24)), Summary::default());
    }

    #[test]
    fn a_streak_holds_until_the_end_of_the_next_day() {
        let days = [20, 22, 23, 24].map(|d| day(d, 1, 0, 0));
        assert_eq!(summary(&days, date(24)).streak, 3);
        assert_eq!(summary(&days, date(25)).streak, 3, "nothing dictated yet");
        assert_eq!(summary(&days, date(26)).streak, 0);
        // The clock was set back: days to come don't count.
        assert_eq!(summary(&days, date(20)).streak, 1);
    }

    #[test]
    fn pace_needs_a_minute_of_speech() {
        assert_eq!(summary(&[day(24, 90, 90, 59_999)], date(24)).pace, None);
        let days = [day(23, 100, 100, 30_000), day(24, 80, 80, 30_000)];
        assert_eq!(summary(&days, date(24)).pace, Some(180));
    }

    #[test]
    fn old_words_never_make_a_pace() {
        let days = [day(1, 20_000, 0, 0), day(24, 170, 170, 60_000)];
        assert_eq!(summary(&days, date(24)).pace, Some(170));
    }

    #[test]
    fn unmeasured_speech_adds_words_but_no_pace() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CREATE).unwrap();
        record(
            &conn,
            1_000_000,
            "Bonjour à tous.",
            "euh bonjour à tous",
            2_000,
        )
        .unwrap();
        record(&conn, 1_000_000, "Merci.", "merci", 0).unwrap();
        let days = load(&conn).unwrap();
        assert_eq!(days.len(), 1);
        assert_eq!((days[0].dictations, days[0].words), (2, 4));
        assert_eq!((days[0].spoken_words, days[0].speech_ms), (4, 2_000));
    }
}
