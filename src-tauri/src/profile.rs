//! Plan 11: who the user is, for Weaver only: a free text and a mail
//! signature. Encrypted with the Windows account, never given to a dictation.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::Path;
use std::sync::Mutex;
use tauri::AppHandle;

pub const ABOUT_MAX: usize = 2_000;
pub const SIGNATURE_MAX: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct Profile {
    pub about: String,
    pub signature: String,
}

fn valid(p: Profile) -> Result<Profile, String> {
    let p = Profile {
        about: p.about.trim().to_string(),
        signature: p.signature.trim().to_string(),
    };
    if p.about.chars().count() > ABOUT_MAX {
        return Err("about_too_long".into());
    }
    if p.signature.chars().count() > SIGNATURE_MAX {
        return Err("signature_too_long".into());
    }
    Ok(p)
}

#[cfg(windows)]
use crate::dpapi::run as crypt;
// shortcut: no at-rest encryption outside Windows (fork scope is Windows).
#[cfg(not(windows))]
fn crypt(data: &[u8], _protect: bool) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

fn read(path: &Path) -> Result<Profile, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Profile::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if let Some(p) = crypt(&bytes, false).and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(p);
    }
    // Another Windows account's file, or a damaged one: kept, never overwritten.
    log::warn!("Profile unreadable, set aside");
    let kept = format!("bad-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S%.f"));
    std::fs::rename(path, path.with_extension(kept))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Profile::default())
}

fn write(path: &Path, p: &Profile) -> Result<(), String> {
    let json = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    let bytes = crypt(&json, true).ok_or("Couldn't encrypt the profile")?;
    // Written aside then renamed, so a crash never leaves half a file.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// One save or load at a time.
static FILE: Mutex<()> = Mutex::new(());

fn path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    crate::portable::app_data_dir(app)
        .map(|d| d.join("profile.bin"))
        .map_err(|e| e.to_string())
}

/// For Weaver; a profile that can't be read is no profile.
pub fn load(app: &AppHandle) -> Profile {
    get_profile(app.clone()).unwrap_or_else(|e| {
        log::warn!("Profile not read: {e}");
        Profile::default()
    })
}

#[tauri::command]
#[specta::specta]
pub fn get_profile(app: AppHandle) -> Result<Profile, String> {
    let _file = FILE.lock().unwrap_or_else(|e| e.into_inner());
    read(&path(&app)?)
}

/// Returns the profile as kept.
#[tauri::command]
#[specta::specta]
pub fn save_profile(app: AppHandle, profile: Profile) -> Result<Profile, String> {
    let profile = valid(profile)?;
    let _file = FILE.lock().unwrap_or_else(|e| e.into_inner());
    write(&path(&app)?, &profile)?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ada() -> Profile {
        Profile {
            about: "Ada, cheffe de projet chez Zorblax.".into(),
            signature: "Ada Lovelace\nZorblax".into(),
        }
    }
    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("handy-profile-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_profile_comes_back_and_is_not_readable_on_disk() {
        let d = dir("back");
        let path = d.join("profile.bin");
        assert_eq!(read(&path), Ok(Profile::default()));
        write(&path, &ada()).unwrap();
        assert_eq!(read(&path), Ok(ada()));
        let bytes = std::fs::read(&path).unwrap();
        if cfg!(windows) {
            assert!(!String::from_utf8_lossy(&bytes).contains("Zorblax"));
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_unreadable_profile_is_kept_aside() {
        let d = dir("bad");
        let path = d.join("profile.bin");
        std::fs::write(&path, b"another account's file").unwrap();
        assert_eq!(read(&path), Ok(Profile::default()));
        // A second one doesn't take the place of the first.
        std::fs::write(&path, b"damaged").unwrap();
        assert_eq!(read(&path), Ok(Profile::default()));
        write(&path, &ada()).unwrap();
        let mut kept: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p != &path)
            .map(|p| std::fs::read(p).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, [&b"another account's file"[..], b"damaged"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_save_loses_nothing() {
        let d = dir("failed");
        let path = d.join("profile.bin");
        write(&path, &ada()).unwrap();
        // The file written aside can't be: a folder has its name.
        std::fs::create_dir(path.with_extension("tmp")).unwrap();
        assert!(write(&path, &Profile::default()).is_err());
        assert_eq!(read(&path), Ok(ada()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_profile_is_trimmed_and_bounded() {
        let p = Profile {
            about: "  Ada \n".into(),
            signature: "\n Ada".into(),
        };
        assert_eq!(
            valid(p),
            Ok(Profile {
                about: "Ada".into(),
                signature: "Ada".into()
            })
        );
        assert!(valid(Profile {
            about: "é".repeat(ABOUT_MAX),
            ..Default::default()
        })
        .is_ok());
        assert_eq!(
            valid(Profile {
                about: "é".repeat(ABOUT_MAX + 1),
                ..Default::default()
            }),
            Err("about_too_long".into())
        );
        assert_eq!(
            valid(Profile {
                signature: "x".repeat(SIGNATURE_MAX + 1),
                ..Default::default()
            }),
            Err("signature_too_long".into())
        );
    }
}
