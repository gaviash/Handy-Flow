//! Plan 9: when the conversation on screen may be read, and what a dictation
//! gets of it. Read at release, while the speech is recognized: it is the
//! conversation shown then, and nothing waits for it.

use super::conversation::{received_for, Conversation, Received, Recipe, BUILT_IN};
use super::{Capture, Content};
use crate::settings::AppSettings;
use std::sync::mpsc;

/// The recipe of a known app, by its site, else by its process.
pub fn recipe(process: &str, host: Option<&str>) -> Option<&'static Recipe> {
    BUILT_IN.recipes.iter().find(|r| match host {
        Some(h) => r.hosts.iter().any(|p| super::host_matches(h, p)),
        None => r.processes.iter().any(|p| p == process),
    })
}

/// Why a place may not be read, from what the settings say now and what the
/// capture could check; `None`: it may.
pub fn refusal(s: &AppSettings, c: &Capture) -> Option<&'static str> {
    let host = c.host.as_deref();
    let excluded = || {
        let (apps, domains) = (&s.context_excluded_apps, &s.context_excluded_domains);
        super::is_excluded(&c.process, host, apps, domains)
    };
    if !(s.context_enabled && s.context_send_enabled) {
        Some("context is off")
    } else if c.sensitive {
        Some("password field")
    } else if c.excluded || excluded() {
        Some("excluded app or site")
    } else if c.unchecked() {
        Some("the password check did not answer")
    } else if c.terminal {
        Some("terminal")
    } else if host.is_none() && super::is_browser(&c.process) {
        // It may show an excluded site.
        Some("the browser's site could not be read")
    } else if !c.rooted {
        Some("the field's window is not known")
    } else {
        None
    }
}

/// Whether a place may be read at all.
pub fn open_place(s: &AppSettings, c: &Capture) -> bool {
    refusal(s, c).is_none()
}

/// Whether this dictation reads the conversation around its field.
pub fn wanted(s: &AppSettings, c: &Capture) -> bool {
    s.last_message_in_dictation == Some(true)
        && s.rewrite_context.screen
        && matches!(
            c.content,
            Some(Content::Email | Content::WorkChat | Content::PersonalChat | Content::Other)
        )
        && open_place(s, c)
}

/// Reads in the background. The receiver gets one answer, soon or never.
pub fn start(s: &AppSettings, c: &Capture, wanted: bool) -> mpsc::Receiver<Option<Conversation>> {
    let (tx, rx) = mpsc::channel();
    if wanted {
        let (c, name) = (c.clone(), s.user_name.clone());
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let read = super::read_thread(&c, &name, super::THREAD_LIMITS, super::Lane::Thread);
            log::debug!(
                "conversation: {}, {} messages, {} chars, {:?}",
                read.as_ref()
                    .map_or("none".into(), |r| format!("{:?}", r.origin)),
                read.as_ref().map_or(0, |r| r.messages.len()),
                read.as_ref().map_or(0, |r| r
                    .messages
                    .iter()
                    .map(|m| m.text.chars().count())
                    .sum::<usize>()),
                started.elapsed()
            );
            let _ = tx.send(read);
        });
    }
    rx
}

/// The message a dictation gets, with the settings of now.
pub fn received(s: &AppSettings, c: &Capture, read: &Conversation) -> Option<Received> {
    if !wanted(s, c) {
        return None;
    }
    let known = recipe(&c.process, c.host.as_deref()).is_some();
    received_for(read, c.content?, known)
}

/// Once the dictation is pasted: asks what an unknown place is for, or points
/// at the question the user hasn't answered, once per run.
pub fn after_paste(
    app: &tauri::AppHandle,
    c: Capture,
    read: Option<Option<Conversation>>,
    thread: mpsc::Receiver<Option<Conversation>>,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static TOLD: AtomicBool = AtomicBool::new(false);
    let settings = crate::settings::get_settings(app);
    if settings.last_message_in_dictation.is_none() {
        let chat = matches!(
            c.content,
            Some(Content::Email | Content::WorkChat | Content::PersonalChat)
        );
        if chat && open_place(&settings, &c) && !TOLD.swap(true, Ordering::SeqCst) {
            let _ = tauri::Emitter::emit(app, "conversation-choice", ());
        }
        return;
    }
    super::sites::ask(app, c, move || {
        read.unwrap_or_else(|| {
            thread
                .recv_timeout(std::time::Duration::from_secs(3))
                .ok()
                .flatten()
        })
    });
}

#[cfg(test)]
mod tests {
    use super::super::conversation::{Message, Origin, Who};
    use super::*;

    fn settings() -> AppSettings {
        let mut s = crate::settings::get_default_settings();
        s.last_message_in_dictation = Some(true);
        s
    }
    fn mail() -> Capture {
        Capture {
            process: "chrome".into(),
            host: Some("mail.google.com".into()),
            content: Some(Content::Email),
            password_checked: true,
            rooted: true,
            ..Default::default()
        }
    }

    #[test]
    fn nothing_is_read_without_consent_or_with_context_off() {
        assert!(wanted(&settings(), &mail()));
        type Change = fn(&mut AppSettings);
        let changes: [Change; 7] = [
            |s| s.last_message_in_dictation = None,
            |s| s.last_message_in_dictation = Some(false),
            |s| s.context_enabled = false,
            |s| s.context_send_enabled = false,
            |s| s.rewrite_context.screen = false,
            |s| s.context_excluded_domains = vec!["google.com".into()],
            |s| s.context_excluded_apps = vec!["chrome".into()],
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut s = settings();
            change(&mut s);
            assert!(!wanted(&s, &mail()), "{i}");
        }
    }

    #[test]
    fn private_blind_or_other_places_are_not_read() {
        type Change = fn(&mut Capture);
        let changes: [Change; 9] = [
            |c| c.rooted = false,
            |c| c.sensitive = true,
            |c| c.excluded = true,
            |c| c.password_checked = false,
            |c| c.terminal = true,
            // A browser whose site can't be read: it may be an excluded one.
            |c| c.host = None,
            |c| c.content = Some(Content::Ai),
            |c| c.content = Some(Content::Code),
            |c| c.content = Some(Content::Document),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut c = mail();
            change(&mut c);
            assert!(!wanted(&settings(), &c), "{i}");
        }
        // An unknown site is read, to tell what it is.
        let mut c = mail();
        c.content = Some(Content::Other);
        assert!(wanted(&settings(), &c));
        let app = Capture {
            process: "slack".into(),
            host: None,
            content: Some(Content::WorkChat),
            ..mail()
        };
        assert!(wanted(&settings(), &app));
    }

    #[test]
    fn consent_withdrawn_while_speaking_sends_nothing() {
        let read = Conversation {
            origin: Origin::Recipe,
            subject: None,
            messages: vec![Message {
                author: Some("Bérénice".into()),
                who: Who::Other,
                text: "Jeudi ?".into(),
            }],
            field_inside: Some(true),
            complete: true,
        };
        assert!(received(&settings(), &mail(), &read).is_some());
        let mut s = settings();
        s.last_message_in_dictation = Some(false);
        assert_eq!(received(&s, &mail(), &read), None);
    }

    #[test]
    fn a_known_app_has_its_recipe_by_site_or_by_process() {
        assert_eq!(
            recipe("chrome", Some("mail.google.com")).unwrap().app,
            "gmail"
        );
        assert_eq!(recipe("olk", None).unwrap().app, "outlook");
        assert_eq!(recipe("ms-teams", None).unwrap().app, "teams");
        assert!(recipe("chrome", Some("example.com")).is_none());
        assert!(recipe("chrome", None).is_none());
    }
}
