//! Plan 10: the file and branch names of the project open in VS Code or in a
//! terminal, so a dictation writes them right. Names only, never a file's
//! contents; kept in memory; nothing here makes a dictation wait.

mod heard;
mod index;
mod root;

use crate::context::Capture;
use crate::settings::AppSettings;
use index::Index;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What was read at key press about the app dictated into: enough to tell its
/// project at release without touching the disk.
struct Seen {
    process: String,
    window: isize,
    source: Source,
}

enum Source {
    /// VS Code's `storage.json`.
    Editor(String),
    /// The folders a terminal's programs run in.
    Terminal(Vec<PathBuf>),
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

impl Seen {
    fn project(&self, capture: &Capture, home: &Path) -> Option<PathBuf> {
        if capture.process != self.process {
            return None;
        }
        match &self.source {
            Source::Editor(storage) => root::vscode_root(&capture.title, storage),
            Source::Terminal(dirs) => {
                let field = capture.field.as_ref().filter(|f| f.caret_known);
                field
                    .and_then(|f| root::prompt_root(&f.before, home))
                    .or_else(|| {
                        (capture.window == self.window)
                            .then(|| root::common_root(dirs, home))
                            .flatten()
                    })
            }
        }
    }
}

/// The user lets the rewrite see the screen and the project's names.
fn allowed(s: &AppSettings) -> bool {
    s.project_names && s.context_enabled && s.context_send_enabled && s.rewrite_context.screen
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// At key press: finds the project in the foreground and lists its names, in
/// the background.
pub fn prepare(settings: &AppSettings) {
    if !allowed(settings) {
        return;
    }
    #[cfg(windows)]
    {
        let excluded = settings.context_excluded_apps.clone();
        std::thread::spawn(move || {
            let seen = look(&excluded);
            if let (Some((seen, title)), Some(home)) = (&seen, home()) {
                let shown = Capture {
                    process: seen.process.clone(),
                    title: title.clone(),
                    window: seen.window,
                    ..Default::default()
                };
                if let Some(root) = seen.project(&shown, &home) {
                    index::refresh(root, home);
                }
            }
            *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = seen.map(|(seen, _)| seen);
        });
    }
}

/// The foreground app if it is an editor or a terminal, and its window title.
#[cfg(windows)]
fn look(excluded: &[String]) -> Option<(Seen, String)> {
    let window = crate::context::foreground_window()?;
    let (pid, process, _) = crate::context::window_process(window);
    if crate::context::is_excluded(&process, None, excluded, &[]) {
        return None;
    }
    let source = if let Some(storage) = crate::vscode::storage(&process) {
        Source::Editor(storage)
    } else if crate::context::classify(&process, None).1 {
        Source::Terminal(root::working_dirs(pid))
    } else {
        return None;
    };
    let title = crate::context::window_title(window);
    let seen = Seen {
        process,
        window,
        source,
    };
    Some((seen, title))
}

/// The project's names said in this dictation, as the rewrite's terms:
/// `asr_context.rs (heard as "asr context")`. Nothing is waited for: names
/// that aren't ready are left out.
pub fn hints(settings: &AppSettings, capture: &Capture, transcription: &str) -> Vec<String> {
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(seen), Some(home)) = (seen.as_ref(), home()) else {
        return Vec::new();
    };
    let started = std::time::Instant::now();
    let hints = hints_from(seen, settings, capture, transcription, &home, |root| {
        index::ready(root).or_else(|| {
            // For the next dictation: a prompt or a title that changed since.
            index::refresh(root.to_path_buf(), home.clone());
            None
        })
    });
    log::debug!(
        "project: {} names heard in {:?}",
        hints.len(),
        started.elapsed()
    );
    hints
}

fn hints_from(
    seen: &Seen,
    settings: &AppSettings,
    capture: &Capture,
    transcription: &str,
    home: &Path,
    names: impl Fn(&Path) -> Option<Arc<Index>>,
) -> Vec<String> {
    // Asked again of these settings: they may be newer than the capture.
    let excluded = capture.excluded
        || crate::context::is_excluded(
            &capture.process,
            capture.host.as_deref(),
            &settings.context_excluded_apps,
            &settings.context_excluded_domains,
        );
    if !allowed(settings) || capture.sensitive || excluded || capture.unchecked() {
        return Vec::new();
    }
    let names = seen.project(capture, home).and_then(|root| names(&root));
    names
        .map(|ix| heard::heard(&ix, transcription, Duration::from_millis(50)))
        .unwrap_or_default()
        .into_iter()
        .map(|h| format!("{} (heard as \"{}\")", h.name, h.said))
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn change_project_names_setting(app: tauri::AppHandle, enabled: bool) {
    let mut settings = crate::settings::get_settings(&app);
    settings.project_names = enabled;
    crate::settings::write_settings(&app, settings);
}

/// A program that opens no console window.
fn hidden(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(all(test, windows))]
fn junction(link: &std::path::Path, to: &std::path::Path) {
    let done = hidden("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, to])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Content, Field};
    use index::{Kind, Name};

    const HOME: &str = r"C:\Users\lea";

    fn storage() -> String {
        serde_json::json!({ "backupWorkspaces": { "folders": [
            { "folderUri": "file:///c%3A/Users/lea/dev/zorblax" },
            { "folderUri": "file:///c%3A/Users/lea/dev/quintavex" },
        ]}})
        .to_string()
    }

    fn editor() -> Seen {
        Seen {
            process: "code".into(),
            window: 7,
            source: Source::Editor(storage()),
        }
    }

    fn capture() -> Capture {
        Capture {
            process: "code".into(),
            title: "Revue du plan - zorblax - Visual Studio Code".into(),
            content: Some(Content::Code),
            password_checked: true,
            window: 7,
            ..Default::default()
        }
    }

    /// Each project has its own file.
    fn names(root: &Path) -> Option<Arc<Index>> {
        let file = match root.file_name()?.to_str()?.to_lowercase().as_str() {
            "zorblax" => "asr_context.rs",
            "quintavex" => "asr_contexts.rs",
            _ => return None,
        };
        Some(Arc::new(Index {
            names: vec![Name::new(file, Kind::File)],
            slow: false,
        }))
    }

    fn hints_of(seen: &Seen, settings: &AppSettings, capture: &Capture) -> Vec<String> {
        let said = "ouvre le fichier asr context";
        hints_from(seen, settings, capture, said, Path::new(HOME), names)
    }

    const ZORBLAX: &str = "asr_context.rs (heard as \"asr context\")";
    const QUINTAVEX: &str = "asr_contexts.rs (heard as \"asr context\")";

    #[cfg(windows)]
    #[test]
    fn a_heard_name_becomes_a_hint() {
        let settings = crate::settings::get_default_settings();
        assert_eq!(hints_of(&editor(), &settings, &capture()), [ZORBLAX]);
    }

    #[cfg(windows)]
    #[test]
    fn learning_off_changes_nothing_to_project_names() {
        let mut settings = crate::settings::get_default_settings();
        settings.learning_enabled = false;
        assert_eq!(hints_of(&editor(), &settings, &capture()), [ZORBLAX]);
    }

    #[cfg(windows)]
    #[test]
    fn the_release_title_picks_the_project() {
        let settings = crate::settings::get_default_settings();
        let mut c = capture();
        c.title = "main.rs - quintavex - Visual Studio Code".into();
        c.window = 8;
        assert_eq!(hints_of(&editor(), &settings, &c), [QUINTAVEX]);
        c.title = "main.rs - merindor - Visual Studio Code".into();
        assert!(hints_of(&editor(), &settings, &c).is_empty());
        // Released in another app than the one read at key press.
        c = capture();
        c.process = "cursor".into();
        assert!(hints_of(&editor(), &settings, &c).is_empty());
    }

    #[test]
    fn nothing_when_a_setting_or_the_field_forbids_it() {
        let on = crate::settings::get_default_settings();
        for forbid in [
            |s: &mut AppSettings| s.project_names = false,
            |s: &mut AppSettings| s.context_enabled = false,
            |s: &mut AppSettings| s.context_send_enabled = false,
            |s: &mut AppSettings| s.rewrite_context.screen = false,
        ] {
            let mut s = on.clone();
            forbid(&mut s);
            assert!(hints_of(&editor(), &s, &capture()).is_empty());
        }
        for forbid in [
            |c: &mut Capture| c.sensitive = true,
            |c: &mut Capture| c.excluded = true,
        ] {
            let mut c = capture();
            forbid(&mut c);
            assert!(hints_of(&editor(), &on, &c).is_empty());
        }
        // Excluded while the user was still speaking.
        let mut s = on.clone();
        s.context_excluded_apps = vec![capture().process];
        assert!(hints_of(&editor(), &s, &capture()).is_empty());
        let mut c = capture();
        c.password_checked = false;
        assert_eq!(hints_of(&editor(), &on, &c).is_empty(), cfg!(windows));
    }

    #[cfg(windows)]
    #[test]
    fn another_window_forgets_the_terminal_folders() {
        let settings = crate::settings::get_default_settings();
        let seen = Seen {
            process: "windowsterminal".into(),
            window: 7,
            source: Source::Terminal(vec![
                r"C:\Users\lea\dev\zorblax\src".into(),
                r"C:\Users\lea\dev\zorblax".into(),
            ]),
        };
        let mut c = capture();
        c.process = "windowsterminal".into();
        assert_eq!(hints_of(&seen, &settings, &c), [ZORBLAX]);
        c.window = 8;
        assert!(hints_of(&seen, &settings, &c).is_empty());
        // A readable prompt wins over the folders.
        let mut field = Field {
            before: "PS C:\\Users\\lea\\dev\\quintavex> ".into(),
            caret_known: true,
            ..Default::default()
        };
        c.field = Some(field.clone());
        assert_eq!(hints_of(&seen, &settings, &c), [QUINTAVEX]);
        field.caret_known = false;
        c.field = Some(field);
        assert!(hints_of(&seen, &settings, &c).is_empty());
    }

    /// The real project of the VS Code windows open on this PC: numbers only.
    #[cfg(windows)]
    #[test]
    #[ignore = "reads this PC's projects"]
    fn live() {
        let storage = crate::vscode::storage("code").expect("VS Code is installed");
        let title = std::env::var("HANDY_TITLE").expect("HANDY_TITLE: a window title");
        let home = home().unwrap();
        let root = root::vscode_root(&title, &storage);
        println!("project found: {}", root.is_some());
        let Some(root) = root else { return };
        let started = std::time::Instant::now();
        index::refresh(root.clone(), home);
        let ix = loop {
            if let Some(ix) = index::ready(&root) {
                break ix;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let branches = ix.names.iter().filter(|n| n.kind == Kind::Branch).count();
        println!(
            "{} files, {branches} branches in {:?}, slow={}",
            ix.names.len() - branches,
            started.elapsed(),
            ix.slow
        );
    }
}
