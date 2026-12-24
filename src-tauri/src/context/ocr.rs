//! Plan 11: the text a window shows, read as an image by Windows itself. For
//! the apps that hide their text (Google Docs draws it). The image is never
//! written nor sent: only the text leaves this file.

use super::Area;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};

/// Asks the window for all it draws, what the graphics card does included.
const PW_RENDERFULLCONTENT: u32 = 2;

/// What `window` shows inside `area`, line by line. Slow (some 100 ms) and at
/// the mercy of the window: never on a thread something waits for.
pub fn read_window(window: isize, area: Option<Area>) -> Result<String, String> {
    // A window that hangs keeps its reader: never a second one behind it.
    static BUSY: AtomicBool = AtomicBool::new(false);
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::SeqCst);
        }
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("another window is still being read".into());
    }
    let _free = Free;
    // SAFETY: only for this thread, which does nothing else with COM.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let shot = shoot(HWND(window as *mut _), area)?;
    text_of(shot).map_err(|e| format!("reading failed: {e}"))
}

struct Shot {
    /// Four bytes a pixel, top line first.
    pixels: Vec<u8>,
    width: i32,
    height: i32,
}

fn shoot(window: HWND, area: Option<Area>) -> Result<Shot, String> {
    let mut r = RECT::default();
    // SAFETY: plain queries; every handle made here is freed here.
    unsafe {
        if IsIconic(window).as_bool() {
            return Err("minimized window".into());
        }
        GetWindowRect(window, &mut r).map_err(|e| format!("no window: {e}"))?;
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        if width <= 0 || height <= 0 {
            return Err("empty window".into());
        }
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(dc, bitmap.into());
        let drawn = PrintWindow(window, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the top line first.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if !drawn || lines != height {
            return Err("the window did not draw itself".into());
        }
        let shot = Shot {
            pixels,
            width,
            height,
        };
        Ok(match area {
            Some((left, top, right, bottom)) => crop(
                shot,
                (left - r.left, top - r.top, right - r.left, bottom - r.top),
            ),
            None => shot,
        })
    }
}

/// The part of `shot` inside `area`; all of it when they don't meet.
fn crop(shot: Shot, area: Area) -> Shot {
    let (left, right) = (area.0.clamp(0, shot.width), area.2.clamp(0, shot.width));
    let (top, bottom) = (area.1.clamp(0, shot.height), area.3.clamp(0, shot.height));
    if right <= left || bottom <= top {
        return shot;
    }
    let row = shot.width as usize * 4;
    let pixels = (top..bottom)
        .flat_map(|y| {
            let line = y as usize * row;
            &shot.pixels[line + left as usize * 4..line + right as usize * 4]
        })
        .copied()
        .collect();
    Shot {
        pixels,
        width: right - left,
        height: bottom - top,
    }
}

fn text_of(mut shot: Shot) -> windows::core::Result<String> {
    // GDI leaves the opacity at zero.
    for pixel in shot.pixels.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&shot.pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        shot.width,
        shot.height,
    )?;
    // The languages of the user's Windows.
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let mut lines = Vec::new();
    for line in engine.RecognizeAsync(&bitmap)?.get()?.Lines()? {
        let line = line.Text()?.to_string();
        // A lone sign is an icon.
        if line.trim().chars().count() > 1 {
            lines.push(line);
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_cut_out_of_its_window() {
        // 3 by 2, each pixel told by its number.
        let shot = || Shot {
            pixels: (0..6u8).flat_map(|n| [n; 4]).collect(),
            width: 3,
            height: 2,
        };
        let numbers = |s: &Shot| s.pixels.chunks(4).map(|p| p[0]).collect::<Vec<_>>();
        let part = crop(shot(), (1, 1, 9, 9));
        assert_eq!((part.width, part.height), (2, 1));
        assert_eq!(numbers(&part), [4, 5]);
        // Off the window: all of it.
        assert_eq!(numbers(&crop(shot(), (50, 50, 60, 60))).len(), 6);
    }

    /// Real check, on a Windows desktop of its own (`bench-uia/desk.py`).
    #[test]
    #[ignore]
    fn reads_the_window_on_this_desktop() {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
        let title = std::env::var("OCR_TITLE").unwrap();
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let find = || {
            let mut last = None;
            // SAFETY: plain queries.
            while let Ok(w) =
                unsafe { FindWindowExW(None, last, windows::core::w!("Chrome_WidgetWin_1"), None) }
            {
                if super::super::window_title(w.0 as isize).contains(&title) {
                    return Some(w);
                }
                last = Some(w);
            }
            None
        };
        let window = (0..80)
            .find_map(|_| {
                wait(250);
                find()
            })
            .expect("the window");
        wait(4_000);
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let text = read_window(window.0 as isize, None).unwrap();
            println!("OCR {:?}, {} chars\n{text}", started.elapsed(), text.len());
            assert!(text.contains(&std::env::var("OCR_NEEDLE").unwrap()));
        }
    }
}
