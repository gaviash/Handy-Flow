//! UI Automation reading of the destination (F20, F21, F23, F24, F26, F27,
//! F32, F34). Every UIA call runs on one dedicated worker thread with a
//! deadline; a worker that stops answering is abandoned and replaced.

use super::session::PageReading;
use super::{
    classify, is_browser, is_excluded, is_placeholder, names_near_emails, normalize_host,
    normalize_newlines, process_key, Capture, Field,
};
use std::collections::VecDeque;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{Interface, BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetAncestor, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    GA_ROOT,
};

/// Whole reading budget (F34). Past it, the dictation goes on without context.
const DEADLINE: Duration = Duration::from_millis(700);
/// Page text walk budget, inside the deadline.
const PAGE_BUDGET: Duration = Duration::from_millis(300);
const PAGE_NODES: usize = 600;
const PAGE_CHARS: usize = 12_000;
/// Field text read around the caret (trimmed to the sent size later).
const FIELD_CHARS: i32 = 1_000;

/// Localized names of the browsers' address bar (PAR §3.2).
const ADDRESS_BAR_NAMES: &[&str] = &[
    "Address and search bar",
    "Barre d'adresse et de recherche",
    "Adress- und Suchleiste",
    "Barra de direcciones y de búsqueda",
    "Barra degli indirizzi e di ricerca",
    "Address bar",
    "Search or enter address",
    "Search with Google or enter address",
    "Saisir une recherche ou une adresse",
    "Rechercher avec Google ou saisir une adresse",
];

type Job = Box<dyn FnOnce(&IUIAutomation) + Send>;

/// Plan 2: four UIA workers, so none waits behind another. Captures at
/// release (and Polish) on one; the page walk at key press on its own, so a
/// slow app can never delay the password check at release; the F80
/// observation of the pasted field (its element kept outside the worker),
/// on the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Capture,
    Watch,
    Prefetch,
    /// Plan 9: the conversation, slower than anything a dictation waits for.
    Thread,
}

static WORKERS: [Mutex<Option<mpsc::Sender<Job>>>; 4] = [const { Mutex::new(None) }; 4];

fn worker(lane: Lane) -> &'static Mutex<Option<mpsc::Sender<Job>>> {
    &WORKERS[lane as usize]
}

fn spawn_worker() -> Option<mpsc::Sender<Job>> {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("uia-context".into())
        .spawn(move || {
            // SAFETY: COM is initialized on this thread before any UIA call.
            let automation: IUIAutomation = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                match CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
                    Ok(a) => a,
                    Err(e) => {
                        log::warn!("UI Automation is unavailable: {e}");
                        return;
                    }
                }
            };
            if let Ok(a2) = automation.cast::<IUIAutomation2>() {
                // SAFETY: plain setters on a live interface.
                unsafe {
                    let _ = a2.SetConnectionTimeout(1_000);
                    let _ = a2.SetTransactionTimeout(500);
                }
            }
            for job in rx {
                job(&automation);
            }
        })
        .ok()?;
    Some(tx)
}

fn reset_worker(lane: Lane) {
    *worker(lane).lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Runs `f` on the watch worker; `None` if it doesn't answer in time.
fn run<T: Send + 'static>(
    timeout: Duration,
    f: impl FnOnce(&IUIAutomation) -> T + Send + 'static,
) -> Option<T> {
    run_on(Lane::Watch, timeout, f)
}

/// Runs `f` on the lane's UIA worker; `None` if it doesn't answer in time.
pub fn run_on<T: Send + 'static>(
    lane: Lane,
    timeout: Duration,
    f: impl FnOnce(&IUIAutomation) -> T + Send + 'static,
) -> Option<T> {
    let (reply_tx, reply_rx) = mpsc::channel();
    let job: Job = Box::new(move |a| {
        let _ = reply_tx.send(f(a));
    });
    {
        let mut worker = worker(lane).lock().unwrap_or_else(|e| e.into_inner());
        if worker.is_none() {
            *worker = spawn_worker();
        }
        let sent = worker.as_ref().is_some_and(|tx| tx.send(job).is_ok());
        if !sent {
            *worker = None;
            return None;
        }
    }
    match reply_rx.recv_timeout(timeout) {
        Ok(v) => Some(v),
        Err(RecvTimeoutError::Timeout) => {
            log::warn!("The focused app didn't answer UI Automation in {timeout:?}; dictating without context");
            // The stuck thread is left to finish on its own.
            reset_worker(lane);
            None
        }
        Err(RecvTimeoutError::Disconnected) => {
            reset_worker(lane);
            None
        }
    }
}

fn process_name(pid: u32) -> String {
    let path = process_path(pid);
    if path.is_empty() {
        return path;
    }
    process_key(&path)
}

fn process_path(pid: u32) -> String {
    // SAFETY: the handle is checked and closed; the buffer outlives the call.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if ok.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain query with a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Packaged apps (WhatsApp, Calculator…) run inside ApplicationFrameHost:
/// the real process owns a child window.
fn packaged_child_pid(hwnd: HWND, host_pid: u32) -> Option<u32> {
    unsafe extern "system" fn visit(child: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points at the (host pid, found pid) pair below.
        let pair = unsafe { &mut *(data.0 as *mut (u32, u32)) };
        let pid = window_pid(child);
        if pid != 0 && pid != pair.0 {
            pair.1 = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut pair = (host_pid, 0u32);
    // SAFETY: the callback only runs during this call, while `pair` lives.
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(visit),
            LPARAM(&mut pair as *mut _ as isize),
        );
    }
    (pair.1 != 0).then_some(pair.1)
}

/// UIA runtime id of an element: the same field gives the same id while it lives.
unsafe fn runtime_id(el: &IUIAutomationElement) -> Vec<i32> {
    use windows::Win32::System::Ole::{
        SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
    };
    let Ok(sa) = el.GetRuntimeId() else {
        return Vec::new();
    };
    if sa.is_null() {
        return Vec::new();
    }
    // A part that can't be read makes the whole id unknown, never shorter.
    let mut id = Vec::new();
    if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) {
        for i in lo..=hi {
            let mut v = 0i32;
            if SafeArrayGetElement(sa, &i, &mut v as *mut i32 as *mut _).is_err() {
                id.clear();
                break;
            }
            id.push(v);
        }
    }
    let _ = SafeArrayDestroy(sa);
    id
}

/// Plan 2 (W3): the foreground window, for the pill's icon.
pub fn foreground_window() -> Option<isize> {
    // SAFETY: plain Win32 query.
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then_some(hwnd.0 as isize)
}

/// The window's process (the real one for a packaged app): pid, name and
/// full exe path. Plain Win32, no UI Automation.
pub fn window_process(hwnd: isize) -> (u32, String, String) {
    let hwnd = HWND(hwnd as *mut _);
    let mut owner = window_pid(hwnd);
    let mut path = process_path(owner);
    if process_key(&path) == "applicationframehost" {
        if let Some(child) = packaged_child_pid(hwnd, owner) {
            owner = child;
            path = process_path(child);
        }
    }
    (owner, process_key(&path), path)
}

pub fn window_title(hwnd: isize) -> String {
    let mut title = [0u16; 512];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetWindowTextW(HWND(hwnd as *mut _), &mut title) };
    String::from_utf16_lossy(&title[..n.max(0) as usize])
}

fn bstr(r: windows::core::Result<windows::core::BSTR>) -> String {
    r.map(|b| b.to_string()).unwrap_or_default()
}

/// Plan 2: also returns the page walk, for the release reading of the same
/// field to reuse (`reuse`) instead of walking the page again. Captures run on
/// their own lane, apart from the F80 observation.
pub fn capture_with(
    read_context: bool,
    apps: &[String],
    domains: &[String],
    reuse: Option<PageReading>,
) -> (Capture, Option<PageReading>) {
    capture_on(Lane::Capture, read_context, apps, domains, reuse)
}

/// Plan 11: Weaver's own look at the place, on the slow lane: a dictation's
/// privacy check never waits behind it.
pub fn capture_apart(read_context: bool, apps: &[String], domains: &[String]) -> Capture {
    capture_on(Lane::Thread, read_context, apps, domains, None).0
}

/// Plan 2: the page walk at key press, on its own lane.
pub fn prefetch_page(apps: &[String], domains: &[String]) -> Option<PageReading> {
    capture_on(Lane::Prefetch, true, apps, domains, None).1
}

fn capture_on(
    lane: Lane,
    read_context: bool,
    apps: &[String],
    domains: &[String],
    reuse: Option<PageReading>,
) -> (Capture, Option<PageReading>) {
    let started = Instant::now();
    // SAFETY: plain Win32 queries on the foreground window.
    let hwnd = unsafe { GetForegroundWindow() };
    let mut cap = Capture::default();
    let mut owner = 0u32;
    if !hwnd.is_invalid() {
        owner = window_pid(hwnd);
        cap.process = process_name(owner);
        if cap.process == "applicationframehost" {
            if let Some(child) = packaged_child_pid(hwnd, owner) {
                owner = child;
                cap.process = process_name(child);
            }
        }
        cap.title = window_title(hwnd.0 as isize);
    }
    let (content, terminal) = classify(&cap.process, None);
    cap.content = Some(content);
    cap.terminal = terminal;
    cap.excluded = is_excluded(&cap.process, None, apps, domains);

    let hwnd_raw = hwnd.0 as isize;
    cap.window = hwnd_raw;
    let base = cap.clone();
    let (apps, domains) = (apps.to_vec(), domains.to_vec());
    let (cap, page) = run_on(lane, DEADLINE, move |a| {
        read(
            a,
            hwnd_raw,
            owner,
            cap,
            read_context,
            &apps,
            &domains,
            reuse,
        )
    })
    .unwrap_or((base, None));
    log::debug!(
        "Context read in {:?}: {} {:?} {:?} sensitive={} excluded={} field={} names={}",
        started.elapsed(),
        cap.process,
        cap.host,
        cap.content,
        cap.sensitive,
        cap.excluded,
        cap.field.is_some(),
        cap.names.len()
    );
    (cap, page)
}

#[allow(clippy::too_many_arguments)]
fn read(
    a: &IUIAutomation,
    hwnd: isize,
    owner: u32,
    mut cap: Capture,
    read_context: bool,
    apps: &[String],
    domains: &[String],
    reuse: Option<PageReading>,
) -> (Capture, Option<PageReading>) {
    // SAFETY: all calls go through live COM interfaces on the worker thread.
    unsafe {
        let focused = a.GetFocusedElement().ok();
        // An app no list names may be a browser, showing an excluded site.
        let unlisted = focused.as_ref().filter(|_| !super::is_listed(&cap.process));
        let pages = unlisted.map_or(Vec::new(), |f| page_roots(a, f));
        // Chrome's kin, but in no page: the address bar, whose site is unknown.
        let blind = pages.is_empty()
            && unlisted
                .and_then(|f| f.CurrentFrameworkId().ok())
                .is_some_and(|b| b == "Chrome");
        let pid = focused.as_ref().and_then(|f| f.CurrentProcessId().ok());
        let pid = pid.map_or(0, |p| p as u32);
        let walked = needs_root(cap.content, pid, owner);
        let root = focused
            .as_ref()
            .filter(|_| walked)
            .and_then(|f| root_window(a, pages.last().unwrap_or(f)));
        // Our own window holds nothing to read.
        let own = owner == std::process::id();
        cap.rooted = (root == Some(hwnd) || !walked) && focused.is_some() && !blind && !own;
        let here = focused.is_some() && in_window(pid, owner, root, hwnd);
        let password = focused.as_ref().and_then(|f| f.CurrentIsPassword().ok());
        cap.password_checked = password.is_some();
        cap.sensitive = password.is_some_and(|b| b.as_bool());
        // The site is read even with context off: domain exclusions need it.
        let browser = is_browser(&cap.process);
        cap.host = if browser {
            read_host(a, HWND(hwnd as *mut _), focused.as_ref().filter(|_| here))
        } else {
            pages.iter().filter(|_| here).find_map(|p| address(p))
        };
        if browser || cap.host.is_some() {
            let (content, terminal) = classify(&cap.process, cap.host.as_deref());
            cap.content = Some(content);
            cap.terminal = terminal;
            cap.excluded = is_excluded(&cap.process, cap.host.as_deref(), apps, domains);
        }
        // Which field it is, even when nothing in it may be read: Weaver pastes
        // back there.
        if let Some(f) = focused.as_ref().filter(|_| here && !cap.sensitive) {
            cap.element = runtime_id(f);
            cap.field_label = bstr(f.CurrentName());
            cap.on_page = f
                .CurrentControlType()
                .is_ok_and(|t| t == UIA_DocumentControlTypeId);
        }
        if cap.sensitive || cap.excluded || !read_context {
            return (cap, None);
        }
        // The focus must still be in the window identified above, or its
        // text would be sent under another window's identity.
        let Some(focused) = focused.filter(|_| here) else {
            return (cap, None);
        };
        cap.field = read_field(&focused, FIELD_CHARS);
        let element = cap.element.clone();
        let mut texts = match reuse {
            Some(p) if p.holds_for(hwnd, &element) => {
                log::debug!("Context: page read at key press reused");
                p.texts
            }
            _ => page_texts(a, &focused),
        };
        let page = (!element.is_empty()).then(|| PageReading {
            window: hwnd,
            element,
            texts: texts.clone(),
        });
        cap.page_chars = texts.iter().map(|t| t.chars().count() as u32).sum();
        if let Some(f) = &cap.field {
            texts.push(format!("{}{}{}", f.before, f.selection, f.after));
        }
        cap.names = names_near_emails(&texts);
        let code = cap.content == Some(super::Content::Code);
        cap.terms = super::extract_terms(&texts, &cap.title, code, cap.terminal, &cap.names);
        (cap, page)
    }
}

/// The site of a page, as the browser gives it.
unsafe fn address(page: &IUIAutomationElement) -> Option<String> {
    let value = page
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .ok()?
        .CurrentValue()
        .ok()?;
    // Every Tauri app says this one: it names none.
    normalize_host(&value.to_string()).filter(|h| h != "tauri.localhost")
}

/// The site an element's page is from.
pub(super) unsafe fn page_site(a: &IUIAutomation, el: &IUIAutomationElement) -> Option<String> {
    page_roots(a, el).iter().find_map(|p| address(p))
}

/// The pages an element is in, in Chrome and its kin, the nearest first: a
/// page may hold another one (Google Docs types in one of its own).
unsafe fn page_roots(a: &IUIAutomation, el: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
    let mut found = Vec::new();
    let Ok(walker) = a.ControlViewWalker() else {
        return found;
    };
    let mut current = el.clone();
    for _ in 0..80 {
        if bstr(current.CurrentAutomationId()) == "RootWebArea" {
            found.push(current.clone());
        }
        let Ok(parent) = walker.GetParentElement(&current) else {
            break;
        };
        current = parent;
    }
    found
}

/// Whether an element of process `pid` belongs to the window `hwnd` of
/// process `owner`. A web view's elements are another process's (Outlook,
/// Teams): then the window they sit in tells.
fn in_window(pid: u32, owner: u32, root: Option<isize>, hwnd: isize) -> bool {
    match root {
        Some(root) => root == hwnd,
        // The window doesn't tell: the process alone, as before.
        None => pid == owner,
    }
}

/// Whether to look for an element's window: about 30 ms in a deep page, so
/// not where no conversation is ever read and the process already tells.
fn needs_root(content: Option<super::Content>, pid: u32, owner: u32) -> bool {
    use super::Content::{Code, Document};
    pid != owner || !matches!(content, Some(Code | Document))
}

/// The top-level window an element sits in.
pub(super) unsafe fn root_window(a: &IUIAutomation, el: &IUIAutomationElement) -> Option<isize> {
    let walker = a.ControlViewWalker().ok()?;
    let mut current = el.clone();
    for _ in 0..80 {
        let handle = current.CurrentNativeWindowHandle().ok()?;
        if !handle.is_invalid() {
            return Some(GetAncestor(handle, GA_ROOT).0 as isize);
        }
        current = walker.GetParentElement(&current).ok()?;
    }
    None
}

/// Time a conversation may take: past the speech, it is no use to a dictation.
pub const THREAD_LIMITS: super::conversation::Limits = super::conversation::Limits {
    time: Duration::from_millis(2_500),
    ..super::conversation::LIMITS
};

/// The focused element, if it still is the field of `c`.
unsafe fn same_field(a: &IUIAutomation, c: &Capture) -> Option<IUIAutomationElement> {
    a.GetFocusedElement().ok().filter(|f| {
        !c.element.is_empty()
            && runtime_id(f) == c.element
            && (root_window(a, f) == Some(c.window) || !needs_root(c.content, 0, 0))
    })
}

/// Plan 11: the field of `c` with `chars` on each side of the cursor, and
/// where its page is on the screen (`None`: no page, the window is the page).
pub fn read_around(c: &Capture, chars: i32) -> (Option<Field>, Option<super::Area>) {
    let c = c.clone();
    run_on(Lane::Thread, DEADLINE, move |a| {
        // SAFETY: plain queries on live COM interfaces, on the worker thread.
        unsafe {
            let field = same_field(a, &c)?;
            let pages = page_roots(a, &field);
            let area = pages.last().and_then(|p| p.CurrentBoundingRectangle().ok());
            let area = area.map(|r| (r.left, r.top, r.right, r.bottom));
            Some((read_field(&field, chars), area))
        }
    })
    .flatten()
    .unwrap_or_default()
}

/// What has the focus: quick, for Weaver to know whose Tab it is.
pub struct Focused {
    pub window: isize,
    pub element: Vec<i32>,
    /// A web field to write a text of several lines in; no password.
    pub writable: bool,
}

pub fn focused() -> Option<Focused> {
    let window = foreground_window()?;
    run_on(Lane::Thread, Duration::from_millis(400), move |a| {
        // SAFETY: plain queries on live COM interfaces, on the worker thread.
        unsafe {
            let el = a.GetFocusedElement().ok()?;
            // Several lines: a text to write, not a search box.
            let edit = el
                .CurrentControlType()
                .is_ok_and(|t| t == UIA_EditControlTypeId)
                && bstr(el.CurrentAriaProperties()).contains("multiline=true");
            let password = !el.CurrentIsPassword().is_ok_and(|b| !b.as_bool());
            Some(Focused {
                window,
                element: runtime_id(&el),
                writable: edit && !password,
            })
        }
    })
    .flatten()
}

/// Plan 9: the conversation around the field of `c`, if that field still has
/// the focus of the same window.
pub fn read_thread(
    c: &Capture,
    user_name: &str,
    limits: super::conversation::Limits,
) -> Option<super::conversation::Conversation> {
    use super::conversation::{Me, BUILT_IN};
    let recipe = super::thread::recipe(&c.process, c.host.as_deref());
    let me = Me {
        user_name: user_name.to_string(),
        title: c.title.clone(),
    };
    let draft = c.field.as_ref().map_or(String::new(), |f| {
        format!("{}{}{}", f.before, f.selection, f.after)
    });
    let (window, element) = (c.window, c.element.clone());
    run_on(
        Lane::Thread,
        limits.time + Duration::from_millis(500),
        move |a| {
            // SAFETY: plain queries on live COM interfaces, on the worker thread.
            let focused = unsafe {
                a.GetFocusedElement().ok().filter(|f| {
                    !element.is_empty()
                        && runtime_id(f) == element
                        && root_window(a, f) == Some(window)
                })?
            };
            super::uia::read(a, &focused, &draft, recipe, &BUILT_IN.mine, &me, &limits)
        },
    )
    .flatten()
}

/// F21: the browser's address bar value, unless the user is typing in it.
/// Without a bar (an installed web app, a language not listed), the page's own
/// address.
unsafe fn read_host(
    a: &IUIAutomation,
    hwnd: HWND,
    focused: Option<&IUIAutomationElement>,
) -> Option<String> {
    let root = a.ElementFromHandle(hwnd).ok()?;
    let edit = a
        .CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_EditControlTypeId.0),
        )
        .ok()?;
    let mut names: Option<IUIAutomationCondition> = None;
    for name in ADDRESS_BAR_NAMES {
        let c = a
            .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(*name))
            .ok()?;
        names = Some(match names {
            Some(prev) => a.CreateOrCondition(&prev, &c).ok()?,
            None => c,
        });
    }
    let Ok(bar) = root.FindFirst(
        TreeScope_Descendants,
        &a.CreateAndCondition(&edit, &names?).ok()?,
    ) else {
        return page_site(a, focused?);
    };
    if bar.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool()) {
        return None;
    }
    let value = bar
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .ok()?
        .CurrentValue()
        .ok()?;
    normalize_host(&value.to_string())
}

/// F23, F24: text around the caret, or the whole value when the caret is unknown.
unsafe fn read_field(focused: &IUIAutomationElement, chars: i32) -> Option<Field> {
    let value = focused
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .ok()
        .and_then(|v| v.CurrentValue().ok())
        .map(|b| normalize_newlines(&b.to_string()));
    let name = bstr(focused.CurrentName());
    let help = bstr(focused.CurrentHelpText());
    // Chrome: an empty field has Value "" while TextPattern may return an artifact.
    if value
        .as_deref()
        .is_some_and(|v| v.is_empty() || is_placeholder(v, &name, &help))
    {
        return Some(Field {
            caret_known: true,
            ..Default::default()
        });
    }
    if let Some(field) = read_caret(focused, chars) {
        let whole = format!("{}{}{}", field.before, field.selection, field.after);
        if is_placeholder(&whole, &name, &help) {
            return Some(Field {
                caret_known: true,
                ..Default::default()
            });
        }
        return Some(field);
    }
    value.map(|v| Field {
        before: v,
        ..Default::default()
    })
}

unsafe fn read_caret(focused: &IUIAutomationElement, chars: i32) -> Option<Field> {
    let tp = focused
        .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        .ok()?;
    let ranges = tp.GetSelection().ok()?;
    if ranges.Length().ok()? < 1 {
        return None;
    }
    let sel = ranges.GetElement(0).ok()?;
    let before = sel.Clone().ok()?;
    before
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &sel,
            TextPatternRangeEndpoint_Start,
        )
        .ok()?;
    before
        .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -chars)
        .ok()?;
    let after = sel.Clone().ok()?;
    after
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            &sel,
            TextPatternRangeEndpoint_End,
        )
        .ok()?;
    after
        .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, chars)
        .ok()?;
    // Chrome's ranges run across the whole page: keep them inside this field.
    let field = tp.DocumentRange().ok()?;
    if before
        .CompareEndpoints(
            TextPatternRangeEndpoint_Start,
            &field,
            TextPatternRangeEndpoint_Start,
        )
        .is_ok_and(|c| c < 0)
    {
        before
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &field,
                TextPatternRangeEndpoint_Start,
            )
            .ok()?;
    }
    if after
        .CompareEndpoints(
            TextPatternRangeEndpoint_End,
            &field,
            TextPatternRangeEndpoint_End,
        )
        .is_ok_and(|c| c > 0)
    {
        after
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &field,
                TextPatternRangeEndpoint_End,
            )
            .ok()?;
    }
    Some(Field {
        before: normalize_newlines(&bstr(before.GetText(-1))),
        after: normalize_newlines(&bstr(after.GetText(-1))),
        // One more than the limit, so a longer selection is refused, not cut.
        selection: normalize_newlines(&bstr(sel.GetText(super::SELECTION_MAX as i32 + 1))),
        caret_known: true,
    })
}

/// F26, F32: page text near the field, node by node (a zone holding a
/// password field is never read in bulk), nearest ancestors first, bounded.
/// Only the page `Document` is read: no tabs, bookmarks, profile or buttons.
/// Plan 2 (C1): menus, toolbars, tab strips and navigation landmarks hold
/// interface labels, not names: skipped with everything inside. Buttons stay,
/// as recipients are often buttons (names next to emails).
fn skipped_zone(kind: UIA_CONTROLTYPE_ID, landmark: i32) -> bool {
    [
        UIA_MenuControlTypeId,
        UIA_MenuBarControlTypeId,
        UIA_ToolBarControlTypeId,
        UIA_TabControlTypeId,
    ]
    .contains(&kind)
        || landmark == UIA_NavigationLandmarkTypeId.0
}

unsafe fn page_texts(a: &IUIAutomation, focused: &IUIAutomationElement) -> Vec<String> {
    let Ok(walker) = a.ControlViewWalker() else {
        return Vec::new();
    };
    // Ancestors up to the page Document; none → no page text.
    let mut chain = Vec::new();
    let mut current = focused.clone();
    let mut in_document = false;
    for _ in 0..12 {
        let Ok(parent) = walker.GetParentElement(&current) else {
            break;
        };
        chain.push(parent.clone());
        if parent
            .CurrentControlType()
            .is_ok_and(|t| t == UIA_DocumentControlTypeId)
        {
            in_document = true;
            break;
        }
        current = parent;
    }
    if !in_document {
        return Vec::new();
    }
    let started = Instant::now();
    let (mut texts, mut nodes, mut chars) = (Vec::new(), 0usize, 0usize);
    let mut done: Option<IUIAutomationElement> = Some(focused.clone());
    for ancestor in &chain {
        let mut queue = VecDeque::new();
        let mut child = walker.GetFirstChildElement(ancestor).ok();
        while let Some(c) = child {
            let seen = done
                .as_ref()
                .is_some_and(|d| a.CompareElements(&c, d).is_ok_and(|b| b.as_bool()));
            if !seen {
                queue.push_back(c.clone());
            }
            child = walker.GetNextSiblingElement(&c).ok();
        }
        while let Some(el) = queue.pop_front() {
            if nodes >= PAGE_NODES || chars >= PAGE_CHARS || started.elapsed() > PAGE_BUDGET {
                return texts;
            }
            nodes += 1;
            if el.CurrentIsPassword().is_ok_and(|b| b.as_bool()) {
                continue;
            }
            let kind = el.CurrentControlType().unwrap_or_default();
            let landmark = el
                .cast::<IUIAutomationElement8>()
                .and_then(|e| e.CurrentLandmarkType())
                .map_or(0, |l| l.0);
            if skipped_zone(kind, landmark) {
                continue;
            }
            if kind == UIA_TextControlTypeId
                || kind == UIA_HyperlinkControlTypeId
                || kind == UIA_ListItemControlTypeId
                || kind == UIA_ButtonControlTypeId
            {
                let name = bstr(el.CurrentName());
                if !name.trim().is_empty() {
                    chars += name.chars().count();
                    texts.push(name);
                }
            }
            let mut child = walker.GetFirstChildElement(&el).ok();
            while let Some(c) = child {
                queue.push_back(c.clone());
                child = walker.GetNextSiblingElement(&c).ok();
            }
        }
        done = Some(ancestor.clone());
    }
    texts
}

/// A UI Automation element read from any lane's worker: they all live in
/// the multithreaded apartment, where UIA's proxies are agile.
struct Agile(IUIAutomationElement);
// SAFETY: UIA client proxies are free-threaded in the MTA every worker joins.
unsafe impl Send for Agile {}

/// The field under observation and its generation, outside the worker's
/// thread-locals: a worker replaced after a timeout no longer loses it.
static WATCHED: Mutex<Option<(u64, Watched)>> = Mutex::new(None);

/// The watched field, with its label and help as they were when the watch
/// began (plan 3, rule 12): a placeholder back in it after a send reads empty.
struct Watched {
    el: Agile,
    name: String,
    help: String,
}

/// What `slot` holds for observation `generation`: never a newer one's field.
fn for_generation<T>(slot: &Option<(u64, T)>, generation: u64) -> Option<&T> {
    slot.as_ref()
        .filter(|(g, _)| *g == generation)
        .map(|(_, t)| t)
}

/// Puts observation `generation`'s field in `slot` unless a newer one is
/// there (a start answering after its deadline); hands back what leaves,
/// the old field or this one, to release once the lock is gone.
fn publish<T>(slot: &mut Option<(u64, T)>, generation: u64, item: T) -> Option<(u64, T)> {
    if slot.as_ref().is_some_and(|(g, _)| *g > generation) {
        return Some((generation, item));
    }
    slot.replace((generation, item))
}

/// One more than the limit: a field of exactly 50 000 chars is read whole.
const READ_CHARS: i32 = super::WATCH_CHARS as i32 + 1;

pub fn watch_focused(generation: u64, window: isize) -> Result<(), &'static str> {
    run(DEADLINE, move |a| {
        // Checked where the element is taken, so it is that window's.
        // SAFETY: a plain Win32 query, then live COM interfaces on the worker.
        let elsewhere = || window != 0 && unsafe { GetForegroundWindow() }.0 as isize != window;
        if elsewhere() {
            return Err("focus");
        }
        let el = unsafe { a.GetFocusedElement().ok() }
            .filter(|f| unsafe { !f.CurrentIsPassword().is_ok_and(|b| b.as_bool()) })
            .ok_or("field")?;
        // Alt-Tab between the two calls: the element must be that window's.
        if elsewhere() {
            return Err("focus");
        }
        let (name, help) = unsafe { (bstr(el.CurrentName()), bstr(el.CurrentHelpText())) };
        let gone = publish(
            &mut WATCHED.lock().unwrap_or_else(|e| e.into_inner()),
            generation,
            Watched {
                el: Agile(el),
                name,
                help,
            },
        );
        drop(gone);
        Ok(())
    })
    .unwrap_or(Err("field"))
}

/// `tail`: the last `READ_CHARS` instead of the first (a terminal's
/// dictation sits at the bottom of its scrollback). A field longer than
/// that comes back cut: the observation ends it as too long.
pub fn read_watched(generation: u64, tail: bool) -> Option<String> {
    run(DEADLINE, move |_| {
        let (el, name, help) = {
            let slot = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            let w = for_generation(&slot, generation)?;
            (w.el.0.clone(), w.name.clone(), w.help.clone())
        };
        // SAFETY: live COM interfaces on the worker thread.
        // TextPattern first, as the capture whose anchors are matched here
        // (and as Wispr); ValuePattern only when there's none.
        unsafe {
            let tail_of = |r: IUIAutomationTextRange| -> Option<IUIAutomationTextRange> {
                if tail {
                    r.MoveEndpointByRange(
                        TextPatternRangeEndpoint_Start,
                        &r,
                        TextPatternRangeEndpoint_End,
                    )
                    .ok()?;
                    r.MoveEndpointByUnit(
                        TextPatternRangeEndpoint_Start,
                        TextUnit_Character,
                        -READ_CHARS,
                    )
                    .ok()?;
                }
                Some(r)
            };
            let text = match el
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()
                .and_then(|tp| tp.DocumentRange().ok())
                .and_then(tail_of)
                .and_then(|r| r.GetText(READ_CHARS).ok())
            {
                Some(text) => text.to_string(),
                None => el
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()?
                    .CurrentValue()
                    .ok()?
                    .to_string(),
            };
            // Plan 3 (J A2): a field back to its placeholder after a send is empty.
            Some(if super::is_placeholder(&text, &name, &help) {
                String::new()
            } else {
                normalize_newlines(&text)
            })
        }
    })
    .flatten()
}

/// UI Automation's "element not available": the element left its page.
const ELEMENT_NOT_AVAILABLE: u32 = 0x8004_0201;

/// The watched field of `generation` no longer exists (claude.ai replaces
/// its input when it sends), unlike a reading that timed out.
pub fn watched_gone(generation: u64) -> bool {
    run(DEADLINE, move |_| {
        let el = {
            let slot = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            for_generation(&slot, generation)?.el.0.clone()
        };
        // SAFETY: a live COM interface on the worker thread.
        let probe = unsafe { el.CurrentProcessId() };
        Some(probe.is_err_and(|e| e.code().0 as u32 == ELEMENT_NOT_AVAILABLE))
    })
    .flatten()
    .unwrap_or(false)
}

/// Enter is held down now: its high bit, the only reliable one (plan 3, J C6).
pub fn enter_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RETURN};
    // SAFETY: a plain Win32 query.
    unsafe { GetAsyncKeyState(VK_RETURN.0 as i32) as u16 & 0x8000 != 0 }
}

#[cfg(test)]
mod tests {
    /// F34/S21: a reader stuck past its deadline is dropped and the next read
    /// gets a fresh one.
    /// The lanes' workers are shared: tests that block them run one at a time.
    static LANES: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_code_editor_is_not_walked_up() {
        use crate::context::Content;
        assert!(!super::needs_root(Some(Content::Code), 7, 7));
        assert!(!super::needs_root(Some(Content::Document), 7, 7));
        // Its conversation may be read, or the element is a web view's.
        assert!(super::needs_root(Some(Content::Email), 7, 7));
        assert!(super::needs_root(Some(Content::Other), 7, 7));
        assert!(super::needs_root(Some(Content::Code), 8, 7));
    }

    #[test]
    fn a_web_view_field_belongs_to_its_window() {
        assert!(super::in_window(7, 7, Some(100), 100));
        assert!(super::in_window(7, 7, None, 100));
        // Two windows of one browser share a process: one may be excluded.
        assert!(!super::in_window(7, 7, Some(200), 100));
        // Another process, in this window.
        assert!(super::in_window(8, 7, Some(100), 100));
        assert!(!super::in_window(8, 7, Some(200), 100));
        assert!(!super::in_window(8, 7, None, 100));
    }

    #[test]
    fn a_stuck_reader_is_replaced() {
        use super::{run_on, Lane};
        use std::time::Duration;
        let _lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
        for lane in [Lane::Capture, Lane::Watch] {
            let stuck = run_on(lane, Duration::from_millis(100), |_| {
                std::thread::sleep(Duration::from_millis(1_500));
                1
            });
            assert_eq!(stuck, None);
            assert_eq!(run_on(lane, Duration::from_millis(1_000), |_| 2), Some(2));
        }
    }

    /// Codex review of task 2: a start that answers late never replaces a
    /// newer observation's field; what is replaced or refused is handed back.
    #[test]
    fn a_late_start_never_replaces_a_newer_watch() {
        let mut slot = Some((2u64, "B"));
        assert_eq!(super::publish(&mut slot, 1, "A"), Some((1, "A")));
        assert_eq!(slot, Some((2, "B")));
        assert_eq!(super::publish(&mut slot, 3, "C"), Some((2, "B")));
        assert_eq!(slot, Some((3, "C")));
        let mut empty = None;
        assert_eq!(super::publish(&mut empty, 1, "A"), None);
    }

    /// Plan 3: an older observation never reads the field a newer one watches.
    #[test]
    fn an_old_watch_never_reads_the_new_field() {
        let slot = Some((2u64, "new field"));
        assert_eq!(super::for_generation(&slot, 1), None);
        assert_eq!(super::for_generation(&slot, 2), Some(&"new field"));
        assert_eq!(super::for_generation::<&str>(&None, 2), None);
    }

    /// Plan 2: a stuck key press reading never holds up the release check.
    #[test]
    fn a_stuck_prefetch_does_not_delay_the_release_reading() {
        use super::{run_on, Lane};
        use std::time::{Duration, Instant};
        let _lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
        let press = std::thread::spawn(|| {
            run_on(Lane::Prefetch, Duration::from_millis(2_000), |_| {
                std::thread::sleep(Duration::from_millis(1_500));
            })
        });
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        assert_eq!(
            run_on(Lane::Capture, Duration::from_millis(1_000), |_| 4),
            Some(4)
        );
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "{:?}",
            started.elapsed()
        );
        let _ = press.join();
    }

    /// Plan 2: a stuck observation never holds up a capture.
    #[test]
    fn a_stuck_watch_does_not_delay_a_capture() {
        use super::{run_on, Lane};
        use std::time::{Duration, Instant};
        let _lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
        let page = std::thread::spawn(|| {
            run_on(Lane::Watch, Duration::from_millis(2_000), |_| {
                std::thread::sleep(Duration::from_millis(1_500));
            })
        });
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        assert_eq!(
            run_on(Lane::Capture, Duration::from_millis(1_000), |_| 3),
            Some(3)
        );
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "{:?}",
            started.elapsed()
        );
        let _ = page.join();
    }

    /// Plan 2 (C1): menus, toolbars, tab strips and navigation are not page text.
    #[test]
    fn chrome_of_the_page_is_skipped() {
        use windows::Win32::UI::Accessibility::*;
        for kind in [
            UIA_MenuControlTypeId,
            UIA_MenuBarControlTypeId,
            UIA_ToolBarControlTypeId,
            UIA_TabControlTypeId,
        ] {
            assert!(super::skipped_zone(kind, 0), "{kind:?}");
        }
        assert!(super::skipped_zone(
            UIA_GroupControlTypeId,
            UIA_NavigationLandmarkTypeId.0
        ));
        for kind in [
            UIA_TextControlTypeId,
            UIA_HyperlinkControlTypeId,
            UIA_ListItemControlTypeId,
            UIA_ButtonControlTypeId,
        ] {
            assert!(!super::skipped_zone(kind, 0), "{kind:?}");
        }
    }

    /// Manual check: `cargo test --release --lib context::windows -- --ignored --nocapture`,
    /// then focus a field within 3 s.
    /// Manual probe: what the learning observation reads from the focused field.
    #[test]
    #[ignore]
    fn compares_value_and_text_readings() {
        use windows::Win32::UI::Accessibility::*;
        std::thread::sleep(std::time::Duration::from_secs(2));
        super::run(super::DEADLINE, |a| unsafe {
            let el = a.GetFocusedElement().unwrap();
            println!(
                "type {:?} class {:?}",
                el.CurrentLocalizedControlType().map(|b| b.to_string()),
                el.CurrentClassName().map(|b| b.to_string())
            );
            if let Ok(v) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                let s = v.CurrentValue().map(|b| b.to_string()).unwrap_or_default();
                println!(
                    "Value: {} chars, ends {:?}",
                    s.chars().count(),
                    s.chars()
                        .rev()
                        .take(40)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()
                );
            }
            if let Ok(tp) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                let s = tp
                    .DocumentRange()
                    .unwrap()
                    .GetText(15000)
                    .unwrap()
                    .to_string();
                println!(
                    "Text: {} chars, ends {:?}",
                    s.chars().count(),
                    s.chars()
                        .rev()
                        .take(40)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()
                );
            }
        });
    }

    /// Manual probe: Notepad's editors read without focusing them.
    #[test]
    #[ignore]
    fn reads_notepad_without_focus() {
        use windows::Win32::UI::Accessibility::*;
        super::run(super::DEADLINE * 4, |a| unsafe {
            let root = a.GetRootElement().unwrap();
            let cond = a
                .CreatePropertyCondition(
                    UIA_ClassNamePropertyId,
                    &windows::Win32::System::Variant::VARIANT::from("RichEditD2DPT"),
                )
                .unwrap();
            let all = root.FindAll(TreeScope_Descendants, &cond).unwrap();
            for i in 0..all.Length().unwrap() {
                let el = all.GetElement(i).unwrap();
                let v = el
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()
                    .and_then(|v| v.CurrentValue().ok())
                    .map(|b| b.to_string());
                let t = el
                    .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                    .ok()
                    .and_then(|t| t.DocumentRange().ok()?.GetText(15000).ok())
                    .map(|b| b.to_string());
                let tail = |s: &Option<String>| {
                    s.as_ref().map(|s| {
                        (
                            s.chars().count(),
                            s.chars()
                                .rev()
                                .take(30)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect::<String>(),
                        )
                    })
                };
                println!("editor {i}: Value {:?} | Text {:?}", tail(&v), tail(&t));
            }
        });
    }

    #[test]
    #[ignore]
    fn reads_the_focused_field() {
        std::thread::sleep(std::time::Duration::from_secs(3));
        let cap = super::capture_with(true, &[], &[], None).0;
        println!("{}", serde_json::to_string_pretty(&cap).unwrap());
        println!("{:?}", super::super::llm_context(&cap));
    }
}
