//! Plan 2 (W3): the icon of the app the dictation goes to, shown in the pill.
//! Read from the window itself; nothing is downloaded.

use serde::Serialize;
use specta::Type;

/// Raw pixels, drawn on a canvas by the overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AppIcon {
    pub width: u32,
    pub height: u32,
    pub rgba_base64: String,
}

/// The dictation's destination, sent to the overlay at press and whenever the
/// foreground window changes while recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DictationTarget {
    pub name: String,
    pub icon: Option<AppIcon>,
}

/// Windows hands out BGRA; the canvas wants RGBA. An icon with no alpha at
/// all (old 24-bit icons) would be invisible: it becomes opaque.
pub fn bgra_to_rgba(p: &mut [u8]) {
    let no_alpha = p.chunks_exact(4).all(|px| px[3] == 0);
    for px in p.chunks_exact_mut(4) {
        px.swap(0, 2);
        if no_alpha {
            px[3] = 255;
        }
    }
}

/// Icons read, by the exe's full path; a failed read is tried again later.
pub fn cached_icon(
    cache: &mut std::collections::HashMap<String, AppIcon>,
    path: &str,
    read: impl FnOnce() -> Option<AppIcon>,
) -> Option<AppIcon> {
    if let Some(icon) = cache.get(path) {
        return Some(icon.clone());
    }
    let icon = read()?;
    if !path.is_empty() {
        cache.insert(path.to_string(), icon.clone());
    }
    Some(icon)
}

/// `chrome` → `Chrome`, for the pill's accessible name.
pub fn display_name(process: &str) -> String {
    let mut c = process.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(windows)]
mod win {
    use super::{bgra_to_rgba, AppIcon};
    use base64::Engine;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassLongPtrW, GetIconInfo, SendMessageTimeoutW, GCLP_HICON, HICON, ICONINFO, ICON_BIG,
        ICON_SMALL2, SMTO_ABORTIFHUNG, WM_GETICON,
    };

    /// The window's own icon: asked with a 50 ms limit (a hung app never
    /// delays the dictation), then its class icon.
    pub fn window_icon(hwnd: isize) -> Option<AppIcon> {
        let hwnd = HWND(hwnd as *mut _);
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut result = 0usize;
            // SAFETY: plain message with a bounded wait; the icon isn't ours to free.
            let ok = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    WPARAM(kind as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    50,
                    Some(&mut result),
                )
            };
            if ok.0 != 0 && result != 0 {
                if let Some(icon) = pixels(HICON(result as *mut _)) {
                    return Some(icon);
                }
            }
        }
        // SAFETY: plain query; the class icon isn't ours to free.
        let class = unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) };
        (class != 0)
            .then(|| pixels(HICON(class as *mut _)))
            .flatten()
    }

    fn pixels(icon: HICON) -> Option<AppIcon> {
        // SAFETY: the bitmaps GetIconInfo creates are deleted below; the DC is released.
        unsafe {
            let mut info = ICONINFO::default();
            GetIconInfo(icon, &mut info).ok()?;
            let color = info.hbmColor;
            let mut out = None;
            if !color.is_invalid() {
                let mut bm = BITMAP::default();
                let got = GetObjectW(
                    HGDIOBJ(color.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bm as *mut BITMAP as *mut _),
                );
                let (w, h) = (bm.bmWidth, bm.bmHeight);
                if got != 0 && (1..=256).contains(&w) && (1..=256).contains(&h) {
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w,
                            biHeight: -h, // top-down rows
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut buf = vec![0u8; (w * h * 4) as usize];
                    let dc = GetDC(None);
                    let rows = GetDIBits(
                        dc,
                        color,
                        0,
                        h as u32,
                        Some(buf.as_mut_ptr() as *mut _),
                        &mut bi,
                        DIB_RGB_COLORS,
                    );
                    ReleaseDC(None, dc);
                    if rows == h {
                        bgra_to_rgba(&mut buf);
                        out = Some(AppIcon {
                            width: w as u32,
                            height: h as u32,
                            rgba_base64: base64::engine::general_purpose::STANDARD.encode(&buf),
                        });
                    }
                }
                let _ = DeleteObject(HGDIOBJ(color.0));
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
            }
            out
        }
    }
}

#[cfg(windows)]
pub use win::window_icon;

/// The destination when the foreground window differs from `last`. Handy
/// itself (its settings window) gives an empty target: the dot comes back.
#[cfg(windows)]
pub fn target_if_changed(last: &mut isize) -> Option<DictationTarget> {
    use once_cell::sync::Lazy;
    use std::collections::HashMap;
    use std::sync::Mutex;
    static ICONS: Lazy<Mutex<HashMap<String, AppIcon>>> = Lazy::new(Default::default);

    let hwnd = super::windows::foreground_window()?;
    if hwnd == *last {
        return None;
    }
    *last = hwnd;
    let (pid, process, path) = super::windows::window_process(hwnd);
    if pid == std::process::id() {
        return Some(DictationTarget {
            name: String::new(),
            icon: None,
        });
    }
    let mut cache = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    Some(DictationTarget {
        name: display_name(&process),
        icon: cached_icon(&mut cache, &path, || window_icon(hwnd)),
    })
}

#[cfg(not(windows))]
pub fn target_if_changed(_last: &mut isize) -> Option<DictationTarget> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_becomes_rgba() {
        let mut p = vec![1, 2, 3, 200, 10, 20, 30, 0];
        bgra_to_rgba(&mut p);
        assert_eq!(p, vec![3, 2, 1, 200, 30, 20, 10, 0]);
    }

    #[test]
    fn an_icon_without_alpha_is_opaque() {
        let mut p = vec![1, 2, 3, 0, 10, 20, 30, 0];
        bgra_to_rgba(&mut p);
        assert_eq!(p, vec![3, 2, 1, 255, 30, 20, 10, 255]);
    }

    #[test]
    fn only_icons_read_are_kept_per_exe_path() {
        let icon = AppIcon {
            width: 1,
            height: 1,
            rgba_base64: "AAAA".into(),
        };
        let mut cache = std::collections::HashMap::new();
        // A failed read is tried again next time.
        assert_eq!(cached_icon(&mut cache, r"C:pp.exe", || None), None);
        let got = cached_icon(&mut cache, r"C:pp.exe", || Some(icon.clone()));
        assert_eq!(got, Some(icon.clone()));
        assert_eq!(
            cached_icon(&mut cache, r"C:pp.exe", || panic!("read again")),
            Some(icon.clone())
        );
        // Another app.exe elsewhere is another app.
        assert_eq!(cached_icon(&mut cache, r"C:pp.exe", || None), None);
        // No path: never kept.
        let _ = cached_icon(&mut cache, "", || Some(icon.clone()));
        assert!(!cache.contains_key(""));
    }

    #[test]
    fn the_app_name_reads_like_a_name() {
        assert_eq!(display_name("chrome"), "Chrome");
        assert_eq!(display_name("code"), "Code");
        assert_eq!(display_name(""), "");
    }
}
