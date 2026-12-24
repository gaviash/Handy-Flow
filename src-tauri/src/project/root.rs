//! Which project a window shows: VS Code's own list of folders matched with
//! the window title, a terminal's prompt or the folders its programs run in.
//! Any doubt gives no project.

use once_cell::sync::Lazy;
use regex::Regex;
use std::path::{Path, PathBuf};

/// The folder open in the VS Code window called `title`. `storage` is its
/// `storage.json`: `backupWorkspaces.folders` holds every open folder (VS Code
/// writes it as a window opens), plus a few older ones.
pub fn vscode_root(title: &str, storage: &str) -> Option<PathBuf> {
    let storage: serde_json::Value = serde_json::from_str(storage).ok()?;
    let list = |v: &serde_json::Value, key: &str| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.get(key)?.as_str()?.to_string()))
            .collect()
    };
    let folders: Vec<PathBuf> = list(&storage["backupWorkspaces"]["folders"], "folderUri")
        .iter()
        // A remote folder (SSH, WSL) has another scheme.
        .filter_map(|uri| tauri::Url::parse(uri).ok()?.to_file_path().ok())
        .collect();
    // `tab - folder - app`, or `tab - folder - profile - app`.
    let shown = title.rsplit_once(" - ")?.0;
    let named = |shown: &str| {
        folders
            .iter()
            .filter(|f| {
                f.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    shown == n || shown.strip_suffix(n).is_some_and(|s| s.ends_with(" - "))
                })
            })
            .collect::<Vec<_>>()
    };
    let mut found = named(shown);
    for profile in list(&storage["userDataProfiles"], "name") {
        let before = shown.strip_suffix(profile.as_str());
        found.extend(
            before
                .and_then(|s| s.strip_suffix(" - "))
                .map(named)
                .unwrap_or_default(),
        );
    }
    let first = found.pop()?;
    found
        .iter()
        .all(|f| parts(f) == parts(first))
        .then(|| first.clone())
}

/// The folder of the last shell prompt shown in `before`.
pub fn prompt_root(before: &str, home: &Path) -> Option<PathBuf> {
    static PROMPT: Lazy<Regex> = Lazy::new(|| {
        Regex::new(concat!(
            r"^(?:\([^)]*\) )?(?:PS )?([A-Za-z]:\\[^<>|]*)>",
            r"|^\S+@\S+ (?:MINGW|UCRT|CLANG|MSYS)\w* (~|~?/[^(]+?)(?: \([^)]*\))?\s*$"
        ))
        .expect("valid regex")
    });
    let found = before.lines().rev().find_map(|l| PROMPT.captures(l))?;
    if let Some(windows) = found.get(1) {
        return Some(PathBuf::from(windows.as_str()));
    }
    // Git Bash: `~/dev`, `/c/Users/…`.
    let path = found.get(2)?.as_str();
    if let Some(rest) = path.strip_prefix('~') {
        return Some(home.join(rest.trim_start_matches('/').replace('/', "\\")));
    }
    let (drive, rest) = path.strip_prefix('/')?.split_once('/')?;
    (drive.len() == 1).then(|| PathBuf::from(format!("{drive}:\\{}", rest.replace('/', "\\"))))
}

/// The one folder under `home` that holds all the others.
pub fn common_root(dirs: &[PathBuf], home: &Path) -> Option<PathBuf> {
    // A tool's own folder (`~/.claude`) says nothing about the project.
    let dirs: Vec<&PathBuf> = dirs
        .iter()
        .filter(|d| inside(d, home).is_some_and(|first| !first.starts_with('.')))
        .collect();
    let top = dirs.iter().min_by_key(|d| parts(d).len())?;
    dirs.iter()
        .all(|d| parts(d).starts_with(&parts(top)))
        .then(|| top.to_path_buf())
}

/// `root` with its links resolved, if it stays strictly inside the user's
/// home and out of `AppData`. Reads the disk: never on a dictation's path.
pub fn allowed(root: &Path, home: &Path) -> Option<PathBuf> {
    let real = |p: &Path| {
        let p = std::fs::canonicalize(p).ok()?;
        // git doesn't take the `\\?\C:\…` form.
        let plain = p.to_str()?.strip_prefix(r"\\?\").map(PathBuf::from);
        Some(plain.unwrap_or(p))
    };
    let root = real(root)?;
    inside(&root, &real(home)?)?;
    root.is_dir().then_some(root)
}

/// Lowercased, since Windows paths compare without case.
fn parts(p: &Path) -> Vec<String> {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// The first folder of `p` under `home`; `None` when `p` is not strictly
/// inside, or is application data.
fn inside(p: &Path, home: &Path) -> Option<String> {
    let first = parts(p).strip_prefix(&parts(home)[..])?.first()?.clone();
    (first != "appdata").then_some(first)
}

/// The working folders of `pid` and of everything it started.
#[cfg(windows)]
pub fn working_dirs(pid: u32) -> Vec<PathBuf> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut all: Vec<(u32, u32)> = Vec::new();
    // SAFETY: the entry outlives the calls; the snapshot is closed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Vec::new();
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            all.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    let mut tree = vec![pid];
    let mut next = 0;
    while next < tree.len() {
        for (child, parent) in &all {
            if *parent == tree[next] && !tree.contains(child) {
                tree.push(*child);
            }
        }
        next += 1;
    }
    tree.into_iter().filter_map(working_dir).collect()
}

/// A process's current folder, read from its PEB (64-bit layout, the only one
/// Handy is built for).
#[cfg(windows)]
fn working_dir(pid: u32) -> Option<PathBuf> {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };
    const PARAMETERS: usize = 0x20;
    const CURRENT_DIRECTORY: usize = 0x38;

    /// Reads `buf` whole at `address`, or nothing.
    unsafe fn read<T>(process: HANDLE, address: usize, buf: &mut [T]) -> Option<()> {
        ReadProcessMemory(
            process,
            address as *const _,
            buf.as_mut_ptr().cast(),
            size_of_val(buf),
            None,
        )
        .ok()
    }
    // SAFETY: every read goes to a buffer of the size asked for, and a wrong
    // address only makes ReadProcessMemory fail; the handle is closed.
    unsafe {
        let process = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
        .ok()?;
        let dir = (|| {
            // PROCESS_BASIC_INFORMATION: the PEB's address is its second field.
            let mut info = [0usize; 6];
            NtQueryInformationProcess(
                process,
                ProcessBasicInformation,
                info.as_mut_ptr().cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
            .ok()
            .ok()?;
            let mut parameters = [0usize];
            read(process, info[1] + PARAMETERS, &mut parameters)?;
            // UNICODE_STRING: length in bytes, then the text's address.
            let mut path = [0usize; 2];
            read(process, parameters[0] + CURRENT_DIRECTORY, &mut path)?;
            let mut text = vec![0u16; (path[0] & 0xffff) / 2];
            read(process, path[1], &mut text)?;
            Some(PathBuf::from(String::from_utf16_lossy(&text)))
        })();
        let _ = CloseHandle(process);
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage(folders: &[&str]) -> String {
        serde_json::json!({
            "backupWorkspaces": {
                "folders": folders.iter().map(|f| serde_json::json!({ "folderUri": f })).collect::<Vec<_>>(),
            },
            "userDataProfiles": [{ "location": "abc", "name": "Travail" }],
            "windowsState": { "openedWindows": [] },
        })
        .to_string()
    }

    const ZORBLAX: &str = "file:///c%3A/Users/lea/dev/zorblax";
    const QUINTAVEX: &str = "file:///c%3A/Users/lea/dev/quintavex";

    fn root(title: &str, folders: &[&str]) -> Option<String> {
        vscode_root(title, &storage(folders))
            .map(|p| p.to_string_lossy().to_lowercase().replace('\\', "/"))
    }

    #[cfg(windows)]
    #[test]
    fn the_window_title_picks_its_folder() {
        for title in [
            "zorblax - Visual Studio Code",
            "main.rs - zorblax - Visual Studio Code",
            "● main.rs - zorblax - Visual Studio Code",
            "Revue du plan - suite - zorblax - Cursor",
            "main.rs - zorblax - Visual Studio Code [Administrator]",
        ] {
            assert_eq!(
                root(title, &[QUINTAVEX, ZORBLAX]).as_deref(),
                Some("c:/users/lea/dev/zorblax"),
                "{title}"
            );
        }
    }

    #[test]
    fn two_folders_with_one_name_give_none() {
        let twin = "file:///c%3A/Users/lea/old/zorblax";
        assert_eq!(root("zorblax - Visual Studio Code", &[ZORBLAX, twin]), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_same_folder_listed_twice_is_one() {
        let again = "file:///C%3A/Users/lea/dev/zorblax/";
        assert!(root("zorblax - Visual Studio Code", &[ZORBLAX, again]).is_some());
    }

    #[cfg(windows)]
    #[test]
    fn a_profile_name_is_skipped() {
        let title = "main.rs - zorblax - Travail - Visual Studio Code";
        assert!(root(title, &[ZORBLAX]).is_some());
        // A folder called like the profile: which one is it?
        let homonym = "file:///c%3A/Users/lea/old/Travail";
        assert_eq!(root(title, &[ZORBLAX, homonym]), None);
    }

    #[test]
    fn a_tab_named_like_another_project_is_not_it() {
        for title in [
            "zorblax - merindor - Visual Studio Code",
            "zorblax.rs - merindor - Visual Studio Code",
            "old-zorblax - Visual Studio Code",
            "Visual Studio Code",
            "",
        ] {
            assert_eq!(root(title, &[ZORBLAX, QUINTAVEX]), None, "{title}");
        }
    }

    #[test]
    fn a_remote_folder_gives_none() {
        let wsl = "vscode-remote://wsl%2Bubuntu/home/lea/zorblax";
        assert_eq!(root("zorblax - Visual Studio Code", &[wsl]), None);
    }

    #[cfg(windows)]
    #[test]
    fn accents_and_spaces_in_the_path_are_decoded() {
        let uri = "file:///c%3A/Users/lea/Mes%20projets/R%C3%A9union%20budget";
        assert_eq!(
            root("Réunion budget - Visual Studio Code", &[uri]).as_deref(),
            Some("c:/users/lea/mes projets/réunion budget")
        );
    }

    #[test]
    fn broken_storage_gives_none() {
        for text in ["", "{", "[]", r#"{"backupWorkspaces":{"folders":[{}, 3]}}"#] {
            assert_eq!(vscode_root("zorblax - Visual Studio Code", text), None);
        }
    }

    const HOME: &str = r"C:\Users\lea";

    #[test]
    fn the_last_prompt_wins() {
        let at = |text: &str| prompt_root(text, Path::new(HOME));
        let zorblax = Some(PathBuf::from(r"C:\Users\lea\dev\zorblax"));
        for text in [
            "PS C:\\Users\\lea> cd dev\\zorblax\nPS C:\\Users\\lea\\dev\\zorblax> git checkout ",
            "(venv) PS C:\\Users\\lea\\dev\\zorblax> ",
            "C:\\Users\\lea\\dev\\zorblax>dir",
            "PS C:\\Users\\lea\\dev\\zorblax> claude\n╭────╮\n│ > Bonjour\n",
            "lea@PC MINGW64 ~/dev/zorblax (fix/lesson-retries)\n$ git ",
            "lea@PC MINGW64 /c/Users/lea/dev/zorblax\n$ ",
        ] {
            assert_eq!(at(text), zorblax, "{text}");
        }
        for text in [
            "",
            "$ ls",
            "le chemin C:\\Users\\lea\\dev>",
            "~/dev/zorblax",
        ] {
            assert_eq!(at(text), None, "{text}");
        }
    }

    fn common(dirs: &[&str]) -> Option<PathBuf> {
        let dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
        common_root(&dirs, Path::new(HOME))
    }

    #[cfg(windows)]
    #[test]
    fn nested_folders_share_a_root() {
        assert_eq!(
            common(&[
                r"C:\Users\lea\dev\zorblax\src",
                r"c:\users\lea\dev\Zorblax\",
                r"C:\Users\lea\dev\zorblax",
            ]),
            Some(PathBuf::from(r"c:\users\lea\dev\Zorblax\"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn two_projects_give_none() {
        assert_eq!(
            common(&[r"C:\Users\lea\dev\zorblax", r"C:\Users\lea\dev\quintavex"]),
            None
        );
        assert_eq!(common(&[]), None);
    }

    #[cfg(windows)]
    #[test]
    fn folders_outside_home_do_not_count() {
        let zorblax = r"C:\Users\lea\dev\zorblax";
        assert_eq!(
            common(&[
                r"C:\Windows\System32",
                HOME,
                r"C:\Users\leandre\dev",
                r"C:\Users\lea\AppData\Local\Temp",
                r"C:\Users\lea\.claude\plugins",
                zorblax,
            ]),
            Some(PathBuf::from(zorblax))
        );
    }

    #[test]
    fn home_itself_and_appdata_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        for d in ["dev/zorblax", "AppData/Local/x"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        assert!(allowed(&home.join("dev/zorblax"), home).is_some());
        assert_eq!(allowed(home, home), None);
        assert_eq!(allowed(&home.join("AppData/Local/x"), home), None);
        assert_eq!(
            allowed(&home.join("dev/zorblax"), &home.join("AppData")),
            None
        );
        assert_eq!(allowed(&home.join("missing"), home), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_out_of_home_is_refused() {
        let (home, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let link = home.path().join("link");
        crate::project::junction(&link, out.path());
        assert_eq!(allowed(&link, home.path()), None);
        // Inside, the link is resolved: git and the walk get a plain path.
        let real = home.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = home.path().join("inside");
        crate::project::junction(&link, &real);
        let got = allowed(&link, home.path()).unwrap();
        assert!(got.ends_with("real"), "{got:?}");
        assert!(!got.to_string_lossy().starts_with(r"\\?\"), "{got:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_child_process_shows_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = crate::project::hidden("cmd")
            .args(["/c", "ping -n 4 127.0.0.1 >nul"])
            .current_dir(dir.path())
            .spawn()
            .unwrap();
        let name = dir.path().file_name().unwrap();
        let seen = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            working_dirs(std::process::id())
                .iter()
                .any(|d| d.file_name() == Some(name))
        });
        let _ = child.kill();
        assert!(seen);
    }
}
