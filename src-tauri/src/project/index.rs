//! The names of a project: git's own list where there is a repository, a walk
//! of the folders elsewhere. Built in the background, bounded in time, kept
//! in memory under the project's folder.

use super::hidden;
use crate::audio_toolkit::text::fold_accent;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Limits {
    pub time: Duration,
    /// Distinct names.
    pub names: usize,
    /// Levels of folders walked below the root, outside git.
    pub depth: usize,
}

const LIMITS: Limits = Limits {
    time: Duration::from_secs(2),
    names: 20_000,
    depth: 6,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    File,
    Branch,
}

/// A name with what comparing it to speech needs.
#[derive(Debug, Clone)]
pub struct Name {
    pub text: String,
    pub kind: Kind,
    /// [`key`] of a file without its extension, or of a whole branch.
    pub stem: Vec<char>,
    pub extension: Vec<char>,
}

/// Letters and digits, lowercased, without accents: `Réunion_Budget` and
/// "réunion budget" are the same.
pub fn key(s: &str) -> Vec<char> {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(fold_accent)
        .collect()
}

impl Name {
    pub fn new(text: &str, kind: Kind) -> Self {
        let (stem, extension) = match (kind, text.rsplit_once('.')) {
            (Kind::File, Some((stem, extension))) if !stem.is_empty() => (stem, extension),
            _ => (text, ""),
        };
        Self {
            text: text.to_string(),
            kind,
            stem: key(stem),
            extension: key(extension),
        }
    }
}

#[derive(Debug, Default)]
pub struct Index {
    pub names: Vec<Name>,
    /// Incomplete, long to build or refused: not tried again for a while.
    pub slow: bool,
}

/// Never kept: secrets, lock files, generated or random names.
fn is_kept(name: &str) -> bool {
    const SECRET_STARTS: &[&str] = &[
        ".env",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "credentials",
        "secrets",
    ];
    const ENDS: &[&str] = &[
        ".pem",
        ".key",
        ".pfx",
        ".p12",
        ".ppk",
        ".kdbx",
        ".jks",
        ".keystore",
        ".lock",
        "-lock.json",
        "-lock.yaml",
        ".min.js",
        ".min.css",
    ];
    let lower = name.to_lowercase();
    let mut digits = 0;
    let long_number = name.chars().any(|c| {
        digits = if c.is_ascii_digit() { digits + 1 } else { 0 };
        digits >= 6
    });
    (3..=60).contains(&name.chars().count())
        && !long_number
        && !SECRET_STARTS.iter().any(|s| lower.starts_with(s))
        && !ENDS.iter().any(|s| lower.ends_with(s))
        && !crate::context::is_opaque(name)
}

/// Folders of dependencies and build results; those starting with a dot are
/// skipped too.
const SKIPPED: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "bin",
    "obj",
    "vendor",
    "venv",
    "__pycache__",
    "coverage",
];

struct Builder<'a> {
    limits: &'a Limits,
    deadline: Instant,
    names: Vec<Name>,
    seen: HashSet<(Kind, String)>,
    partial: bool,
}

pub fn build(root: &Path, limits: &Limits) -> Index {
    let started = Instant::now();
    let mut b = Builder {
        limits,
        deadline: started + limits.time,
        names: Vec::new(),
        seen: HashSet::new(),
        partial: false,
    };
    if root.ancestors().skip(1).any(|d| d.join(".git").exists()) {
        b.repository(root);
    } else {
        b.walk(root);
    }
    Index {
        slow: b.partial || started.elapsed() >= Duration::from_secs(1),
        names: b.names,
    }
}

impl Builder<'_> {
    /// False once there is no more room.
    fn add(&mut self, name: &str, kind: Kind) -> bool {
        let entry = (kind, name.to_string());
        if !is_kept(name) || self.seen.contains(&entry) {
            return true;
        }
        // shortcut: a project with more names loses the last ones listed;
        // rank them if anyone ever dictates in one that big.
        if self.names.len() >= self.limits.names {
            self.partial = true;
            return false;
        }
        self.seen.insert(entry);
        self.names.push(Name::new(name, kind));
        true
    }

    fn walk(&mut self, root: &Path) {
        let mut queue = VecDeque::from([(root.to_path_buf(), 0)]);
        while let Some((dir, depth)) = queue.pop_front() {
            if dir.join(".git").exists() {
                self.repository(&dir);
                continue;
            }
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if Instant::now() >= self.deadline {
                    self.partial = true;
                    return;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                // A link (junctions too) is neither a file nor a folder here.
                match entry.file_type() {
                    Ok(t) if t.is_dir() => {
                        let skipped = name.starts_with('.')
                            || SKIPPED.contains(&name.to_lowercase().as_str());
                        if !skipped && depth < self.limits.depth {
                            queue.push_back((entry.path(), depth + 1));
                        }
                    }
                    Ok(t) if t.is_file() && !self.add(&name, Kind::File) => return,
                    _ => {}
                }
            }
        }
    }

    /// A repository git can't read (not installed, refused) gives nothing: a
    /// walk would list what it ignores.
    fn repository(&mut self, dir: &Path) {
        const BRANCHES: &[&str] = &[
            "for-each-ref",
            "--sort=-committerdate",
            "--count=200",
            "--format=%(refname:lstrip=2)",
            "refs/heads",
        ];
        for branch in self.git(dir, BRANCHES, b'\n') {
            self.add(&branch, Kind::Branch);
        }
        // git goes through junctions, even out of the project.
        let mut linked: HashMap<PathBuf, bool> = HashMap::new();
        for args in [
            &["ls-files", "-z", "-c"][..],
            &["ls-files", "-z", "-o", "--exclude-standard"],
        ] {
            for file in self.git(dir, args, 0) {
                let path = Path::new(&file);
                // `nested/`: another repository, not a file.
                let Some(name) = path.file_name().filter(|_| !file.ends_with('/')) else {
                    continue;
                };
                if path
                    .parent()
                    .is_some_and(|p| is_linked(dir, p, &mut linked))
                {
                    continue;
                }
                if !self.add(&name.to_string_lossy(), Kind::File) {
                    return;
                }
            }
        }
    }

    /// git's output cut at `separator`: what was read so far when time runs
    /// out, nothing when git fails. Never `status`, `log` or `ls-files -m`:
    /// they can run a command named by the repository's own configuration.
    fn git(&mut self, dir: &Path, args: &[&str], separator: u8) -> Vec<String> {
        let spawned = hidden("git")
            .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
            .arg(dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else {
            self.partial = true;
            return Vec::new();
        };
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.read_to_end(&mut out);
            let _ = tx.send(out);
        });
        let left = self.deadline.saturating_duration_since(Instant::now());
        let mut out = match rx.recv_timeout(left) {
            Ok(out) => {
                if !child.wait().is_ok_and(|s| s.success()) {
                    self.partial = true;
                    return Vec::new();
                }
                out
            }
            Err(_) => {
                self.partial = true;
                let _ = child.kill();
                let _ = child.wait();
                rx.recv_timeout(Duration::from_millis(500))
                    .unwrap_or_default()
            }
        };
        // The last name may be cut.
        out.truncate(out.iter().rposition(|b| *b == separator).unwrap_or(0));
        out.split(|b| *b == separator)
            .filter(|n| !n.is_empty())
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .collect()
    }
}

/// Whether `folder`, or one above it in the repository, is a link.
fn is_linked(repository: &Path, folder: &Path, known: &mut HashMap<PathBuf, bool>) -> bool {
    if folder.as_os_str().is_empty() {
        return false;
    }
    if let Some(linked) = known.get(folder) {
        return *linked;
    }
    let linked = folder
        .parent()
        .is_some_and(|p| is_linked(repository, p, known))
        || std::fs::symlink_metadata(repository.join(folder)).is_ok_and(|m| m.is_symlink());
    known.insert(folder.to_path_buf(), linked);
    linked
}

struct Cached {
    index: Arc<Index>,
    at: Instant,
}

/// One entry per project used since Handy started.
static CACHE: Mutex<BTreeMap<PathBuf, Cached>> = Mutex::new(BTreeMap::new());

fn store(root: PathBuf, index: Index) {
    let cached = Cached {
        index: Arc::new(index),
        at: Instant::now(),
    };
    CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(root, cached);
}

/// The names of `root` if they are ready, whatever their age.
pub fn ready(root: &Path) -> Option<Arc<Index>> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    Some(Arc::clone(&cache.get(root)?.index))
}

fn fresh(age: Duration, slow: bool) -> bool {
    age < Duration::from_secs(if slow { 600 } else { 30 })
}

static BUILDING: AtomicBool = AtomicBool::new(false);

/// The right to build; given back when dropped, even by a panic.
struct Building;

impl Building {
    fn start() -> Option<Self> {
        // Not `then_some`: it would make a guard, and drop it, even when refused.
        (!BUILDING.swap(true, Ordering::AcqRel)).then(|| Building)
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        BUILDING.store(false, Ordering::Release);
    }
}

/// Lists `root`'s names again if they are old. Returns at once; one build at a
/// time, so a project asked for during another's waits for the next dictation.
pub fn refresh(root: PathBuf, home: PathBuf) {
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.get(&root) {
            if fresh(c.at.elapsed(), c.index.slow) {
                return;
            }
        }
    }
    let Some(building) = Building::start() else {
        return;
    };
    std::thread::spawn(move || {
        let _building = building;
        let started = Instant::now();
        let index = match super::root::allowed(&root, &home) {
            Some(real) => build(&real, &LIMITS),
            None => Index {
                slow: true,
                ..Default::default()
            },
        };
        log::debug!(
            "project: {} names in {:?}, slow={}",
            index.names.len(),
            started.elapsed(),
            index.slow
        );
        store(root, index);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    const PLENTY: Limits = Limits {
        time: Duration::from_secs(30),
        names: 20_000,
        depth: 6,
    };

    fn write(root: &Path, files: &[&str]) {
        for f in files {
            let path = root.join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
    }

    fn run(dir: &Path, args: &[&str]) {
        let out = hidden("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Lea", "-c", "user.email=lea@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn repo(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        run(dir.path(), &["init", "-q"]);
        write(dir.path(), files);
        dir
    }

    fn commit(dir: &Path) {
        run(dir, &["add", "-A"]);
        run(dir, &["commit", "-qm", "x"]);
    }

    fn texts(ix: &Index, kind: Kind) -> Vec<&str> {
        ix.names
            .iter()
            .filter(|n| n.kind == kind)
            .map(|n| n.text.as_str())
            .collect()
    }

    fn files(root: &Path) -> Vec<String> {
        let ix = build(root, &PLENTY);
        let mut files: Vec<String> = texts(&ix, Kind::File)
            .iter()
            .map(|s| s.to_string())
            .collect();
        files.sort();
        files
    }

    #[test]
    fn tracked_and_new_files_are_listed_ignored_ones_are_not() {
        let dir = repo(&["src/zorblax.rs", ".gitignore"]);
        commit(dir.path());
        write(dir.path(), &["src/quintavex.rs", "logs/merindor.log"]);
        fs::write(dir.path().join(".gitignore"), "logs/").unwrap();
        assert_eq!(
            files(dir.path()),
            [".gitignore", "quintavex.rs", "zorblax.rs"]
        );
    }

    #[test]
    fn accented_names_are_whole() {
        let dir = repo(&["notes/réunion_budget.md"]);
        run(dir.path(), &["checkout", "-qb", "corrigé/été"]);
        commit(dir.path());
        let ix = build(dir.path(), &PLENTY);
        assert_eq!(texts(&ix, Kind::File), ["réunion_budget.md"]);
        assert_eq!(texts(&ix, Kind::Branch), ["corrigé/été"]);
    }

    #[test]
    fn a_repository_inside_the_folder_is_found() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            &["notes.txt", "app/src/zorblax.rs", "app/dist/out.js"],
        );
        let app = root.path().join("app");
        run(&app, &["init", "-q"]);
        fs::write(app.join(".gitignore"), "dist").unwrap();
        commit(&app);
        assert_eq!(
            files(root.path()),
            [".gitignore", "notes.txt", "zorblax.rs"]
        );
        let ix = build(root.path(), &PLENTY);
        assert_eq!(texts(&ix, Kind::Branch), ["main"]);
    }

    #[test]
    fn a_folder_inside_a_repository_works() {
        let dir = repo(&["src/zorblax.rs", "other/quintavex.rs"]);
        commit(dir.path());
        let ix = build(&dir.path().join("src"), &PLENTY);
        assert_eq!(texts(&ix, Kind::File), ["zorblax.rs"]);
        assert_eq!(texts(&ix, Kind::Branch), ["main"]);
    }

    #[test]
    fn a_branch_never_hides_a_file() {
        let dir = repo(&["zorblax.md"]);
        run(dir.path(), &["checkout", "-qb", "zorblax.md"]);
        commit(dir.path());
        let ix = build(dir.path(), &PLENTY);
        assert_eq!(texts(&ix, Kind::Branch), ["zorblax.md"]);
        assert_eq!(texts(&ix, Kind::File), ["zorblax.md"]);
    }

    #[test]
    fn a_worktree_works() {
        let dir = repo(&["zorblax.rs"]);
        commit(dir.path());
        let tree = tempfile::tempdir().unwrap();
        let path = tree.path().join("tree");
        run(
            dir.path(),
            &[
                "worktree",
                "add",
                "-qb",
                "fix/lesson-retries",
                path.to_str().unwrap(),
            ],
        );
        assert!(path.join(".git").is_file());
        let ix = build(&path, &PLENTY);
        assert_eq!(texts(&ix, Kind::File), ["zorblax.rs"]);
        assert!(texts(&ix, Kind::Branch).contains(&"fix/lesson-retries"));
    }

    #[test]
    fn a_repository_without_commit_has_files_and_no_branch() {
        let dir = repo(&["zorblax.rs"]);
        let ix = build(dir.path(), &PLENTY);
        assert_eq!(texts(&ix, Kind::File), ["zorblax.rs"]);
        assert!(texts(&ix, Kind::Branch).is_empty());
    }

    #[test]
    fn without_git_the_folders_are_walked() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            &[
                "tp/zorblax.py",
                "tp/.venv/lib/a_lib.py",
                "tp/node_modules/x/b_lib.js",
                "tp/build/c_lib.js",
                "tp/__pycache__/d_lib.pyc",
            ],
        );
        assert_eq!(files(root.path()), ["zorblax.py"]);
    }

    #[test]
    fn a_repository_git_refuses_gives_nothing() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), &["notes.txt", "broken/quintavex.py"]);
        fs::write(root.path().join("broken/.git"), "nonsense").unwrap();
        assert_eq!(files(root.path()), ["notes.txt"]);
        // Not asked again at every dictation.
        assert!(build(root.path(), &PLENTY).slow);
    }

    #[cfg(windows)]
    #[test]
    fn links_are_never_followed() {
        let out = tempfile::tempdir().unwrap();
        write(out.path(), &["deep/quintavex.rs"]);
        let dir = repo(&["src/zorblax.rs"]);
        crate::project::junction(&dir.path().join("link"), out.path());
        assert_eq!(files(dir.path()), ["zorblax.rs"]);
        commit(dir.path());
        assert_eq!(files(dir.path()), ["zorblax.rs"]);
        let plain = tempfile::tempdir().unwrap();
        write(plain.path(), &["merindor.rs"]);
        crate::project::junction(&plain.path().join("link"), out.path());
        assert_eq!(files(plain.path()), ["merindor.rs"]);
    }

    #[test]
    fn secrets_and_noise_are_left_out() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            &[
                ".env",
                ".env.local",
                "server.pem",
                "sign.KEY",
                "id_rsa",
                "id_ed25519.pub",
                "credentials.json",
                "secrets.yaml",
                "bun.lock",
                "package-lock.json",
                "app.min.js",
                "handy-1797901024778-12.wav",
                "UCqPVdXkT9.png",
                &format!("{}.md", "long_".repeat(20)),
                "tokenizer.rs",
                "keyboard.rs",
            ],
        );
        assert_eq!(files(root.path()), ["keyboard.rs", "tokenizer.rs"]);
    }

    #[test]
    fn limits_give_a_partial_index() {
        let dir = repo(&["aaa.rs", "bbb.rs", "ccc.rs", "one/two/three/ddd.rs"]);
        commit(dir.path());
        let few = Limits { names: 2, ..PLENTY };
        let ix = build(dir.path(), &few);
        assert_eq!((ix.names.len(), ix.slow), (2, true));
        let none = Limits {
            time: Duration::ZERO,
            ..PLENTY
        };
        assert!(build(dir.path(), &none).slow);
        assert_eq!(build(dir.path(), &PLENTY).names.len(), 5);
        let plain = tempfile::tempdir().unwrap();
        write(plain.path(), &["aaa.rs", "one/two/three/ddd.rs"]);
        let shallow = Limits { depth: 2, ..PLENTY };
        assert_eq!(
            texts(&build(plain.path(), &shallow), Kind::File),
            ["aaa.rs"]
        );
    }

    #[test]
    fn a_missing_folder_gives_an_empty_index() {
        let dir = tempfile::tempdir().unwrap();
        assert!(build(&dir.path().join("gone"), &PLENTY).names.is_empty());
    }

    #[test]
    fn an_index_only_serves_its_own_root() {
        let (a, b) = (PathBuf::from("/test/a"), PathBuf::from("/test/b"));
        let index = Index {
            names: vec![Name::new("zorblax.rs", Kind::File)],
            slow: false,
        };
        store(a.clone(), index);
        assert_eq!(ready(&a).unwrap().names[0].text, "zorblax.rs");
        assert!(ready(&b).is_none());
    }

    #[test]
    fn a_fresh_index_is_kept_and_a_slow_one_waits_ten_minutes() {
        let s = Duration::from_secs;
        assert!(fresh(s(29), false) && !fresh(s(31), false));
        assert!(fresh(s(599), true) && !fresh(s(601), true));
    }

    #[test]
    fn one_build_at_a_time() {
        let first = Building::start().expect("free");
        assert!(Building::start().is_none());
        // A refusal gives nothing back.
        assert!(Building::start().is_none());
        drop(first);
        assert!(Building::start().is_some());
    }
}
