//! The Accessibility side of making room for the dock on macOS. This file only talks to the
//! system (CGWindowList + AXUIElement) and runs a worker thread; every decision, record and
//! retry lives in `push_engine.rs` (tested on every OS) and `push.rs` (geometry).
//!
//! The main thread never makes an Accessibility call except the cheap trust check: it queues a
//! job and returns. Every element gets a short messaging timeout, so one beachballing app cannot
//! stall the worker for long, and a journal file lets the next start restore what a crash left.
//!
//! Plain `extern "C"` declarations keep this free of extra crates; no private API is used.
#![cfg(target_os = "macos")]

use super::push::{unambiguous, Frame};
use super::push_engine::{Ax, Cand, Engine, Job, JournalEntry, Queue, Read, TICK_MS};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef};
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use core_foundation_sys::number::{kCFNumberSInt32Type, CFNumberGetValue, CFNumberRef};
use core_foundation_sys::string::CFStringRef;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
const AX_OK: i32 = 0;
/// kAXErrorInvalidUIElement: the window is gone.
const AX_INVALID_ELEMENT: i32 = -25202;
const AX_VALUE_POINT: u32 = 1;
const AX_VALUE_SIZE: u32 = 2;
/// kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
const CG_ON_SCREEN: u32 = 1 | 16;
/// Seconds one Accessibility call may wait for an app (the system default is about 6).
const AX_TIMEOUT: f32 = 0.25;
/// How often restores that could not be done are tried again while no dock shows.
const RETRY_MS: u64 = 2000;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Pt {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sz {
    w: f64,
    h: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rc {
    origin: Pt,
    size: Sz,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementSetMessagingTimeout(el: AXUIElementRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: *mut CFTypeRef) -> i32;
    fn AXUIElementSetAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, value: *const c_void) -> AXValueRef;
    fn AXValueGetValue(value: AXValueRef, kind: u32, out: *mut c_void) -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGWindowOwnerPID: CFStringRef;
    static kCGWindowLayer: CFStringRef;
    static kCGWindowBounds: CFStringRef;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut Rc) -> u8;
}

/// Whether Edgemate may use the Accessibility API; `prompt` shows the system dialog when it may
/// not. A quick check, safe on the main thread.
pub fn trusted(prompt: bool) -> bool {
    // SAFETY: the constant is a valid CFString for the process lifetime.
    let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
    let opts = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(prompt).as_CFType())]);
    // SAFETY: `opts` is a valid CFDictionary.
    unsafe { AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef()) != 0 }
}

/// A retained AXUIElement (a window).
#[derive(Clone, PartialEq)]
struct Win(CFType);

fn is_type(v: &CFType, id: usize) -> bool {
    // SAFETY: `v` holds a valid CF object.
    unsafe { CFGetTypeID(v.as_CFTypeRef()) == id }
}

/// The attribute's value, or the AXError code.
fn copy_attr(el: AXUIElementRef, name: &str) -> Result<CFType, i32> {
    let key = CFString::new(name);
    let mut value: CFTypeRef = ptr::null();
    // SAFETY: `el` is a live element, `key` a valid CFString, `value` a valid out-pointer.
    let err = unsafe { AXUIElementCopyAttributeValue(el, key.as_concrete_TypeRef(), &mut value) };
    if err != AX_OK || value.is_null() {
        return Err(if err == AX_OK { -1 } else { err });
    }
    // SAFETY: Copy* returns a +1 reference.
    Ok(unsafe { CFType::wrap_under_create_rule(value) })
}

fn set_attr(el: AXUIElementRef, name: &str, value: CFTypeRef) -> bool {
    let key = CFString::new(name);
    // SAFETY: as in `copy_attr`; `value` is a valid CF object.
    unsafe { AXUIElementSetAttributeValue(el, key.as_concrete_TypeRef(), value) == AX_OK }
}

fn raw(w: &Win) -> AXUIElementRef {
    w.0.as_CFTypeRef() as AXUIElementRef
}

fn frame_of(el: AXUIElementRef) -> Result<Frame, i32> {
    // SAFETY: only the id of a type.
    let value_id = unsafe { AXValueGetTypeID() };
    let pos = copy_attr(el, "AXPosition")?;
    let size = copy_attr(el, "AXSize")?;
    if !is_type(&pos, value_id) || !is_type(&size, value_id) {
        return Err(-1);
    }
    let (mut p, mut s) = (Pt::default(), Sz::default());
    // SAFETY: both values are AXValues (checked); the out-pointers match the asked kinds.
    let ok = unsafe {
        AXValueGetValue(pos.as_CFTypeRef(), AX_VALUE_POINT, &mut p as *mut Pt as *mut c_void) != 0
            && AXValueGetValue(size.as_CFTypeRef(), AX_VALUE_SIZE, &mut s as *mut Sz as *mut c_void) != 0
    };
    if ok { Ok(Frame { x: p.x, y: p.y, w: s.w, h: s.h }) } else { Err(-1) }
}

fn set_position(el: AXUIElementRef, x: f64, y: f64) -> bool {
    let p = Pt { x, y };
    // SAFETY: `p` is a live local of the asked kind; the created value is released.
    unsafe {
        let v = AXValueCreate(AX_VALUE_POINT, &p as *const Pt as *const c_void);
        if v.is_null() {
            return false;
        }
        let ok = set_attr(el, "AXPosition", v);
        CFRelease(v);
        ok
    }
}

fn set_size(el: AXUIElementRef, w: f64, h: f64) -> bool {
    let s = Sz { w, h };
    // SAFETY: as in `set_position`.
    unsafe {
        let v = AXValueCreate(AX_VALUE_SIZE, &s as *const Sz as *const c_void);
        if v.is_null() {
            return false;
        }
        let ok = set_attr(el, "AXSize", v);
        CFRelease(v);
        ok
    }
}

fn flag(el: AXUIElementRef, name: &str) -> bool {
    copy_attr(el, name).ok().and_then(|v| v.downcast::<CFBoolean>()).is_some_and(bool::from)
}

fn is_standard(el: AXUIElementRef) -> bool {
    let sub = copy_attr(el, "AXSubrole").ok().and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string());
    sub.as_deref() == Some("AXStandardWindow") && !flag(el, "AXMinimized") && !flag(el, "AXFullScreen")
}

fn number_i32(dict: CFDictionaryRef, key: CFStringRef) -> Option<i32> {
    // SAFETY: `dict` is a window-info dictionary; a present value is a CFNumber.
    unsafe {
        let v = CFDictionaryGetValue(dict, key as *const c_void);
        if v.is_null() {
            return None;
        }
        let mut out: i32 = 0;
        (CFNumberGetValue(v as CFNumberRef, kCFNumberSInt32Type, &mut out as *mut i32 as *mut c_void)).then_some(out)
    }
}

/// The on-screen layer-0 windows of other apps: (pid, bounds). Layer 0 is the normal window layer.
fn on_screen_windows() -> Option<Vec<(i32, Frame)>> {
    let own = std::process::id() as i32;
    let mut out = Vec::new();
    // SAFETY: the list is a +1 CFArray of CFDictionaries, released below; values are borrowed from it.
    unsafe {
        let list = CGWindowListCopyWindowInfo(CG_ON_SCREEN, 0);
        if list.is_null() {
            return None;
        }
        for i in 0..CFArrayGetCount(list) {
            let d = CFArrayGetValueAtIndex(list, i) as CFDictionaryRef;
            let (Some(pid), Some(layer)) = (number_i32(d, kCGWindowOwnerPID), number_i32(d, kCGWindowLayer)) else {
                continue;
            };
            if pid == own || layer != 0 {
                continue;
            }
            let b = CFDictionaryGetValue(d, kCGWindowBounds as *const c_void) as CFDictionaryRef;
            let mut r = Rc::default();
            if !b.is_null() && CGRectMakeWithDictionaryRepresentation(b, &mut r) != 0 {
                out.push((pid, Frame { x: r.origin.x, y: r.origin.y, w: r.size.w, h: r.size.h }));
            }
        }
        CFRelease(list as CFTypeRef);
    }
    Some(out)
}

/// An app's standard, restorable windows (not minimized, not full screen), with frames.
fn app_windows(pid: i32) -> Vec<(Win, Frame)> {
    // SAFETY: Create* returns a +1 reference, owned by `app`.
    let app = unsafe {
        let r = AXUIElementCreateApplication(pid);
        if r.is_null() {
            return vec![];
        }
        CFType::wrap_under_create_rule(r as CFTypeRef)
    };
    let app_ref = app.as_CFTypeRef() as AXUIElementRef;
    // SAFETY: `app_ref` is a live element.
    unsafe { AXUIElementSetMessagingTimeout(app_ref, AX_TIMEOUT) };
    let Ok(list) = copy_attr(app_ref, "AXWindows") else { return vec![] };
    // SAFETY: only ids of types.
    let (arr_id, el_id) = unsafe { (CFArrayGetTypeID(), AXUIElementGetTypeID()) };
    if !is_type(&list, arr_id) {
        return vec![];
    }
    let arr = list.as_CFTypeRef() as CFArrayRef;
    let mut out = Vec::new();
    // SAFETY: the attribute is a CFArray (checked); items are borrowed and retained here.
    let count = unsafe { CFArrayGetCount(arr) };
    for i in 0..count {
        let el = unsafe { CFType::wrap_under_get_rule(CFArrayGetValueAtIndex(arr, i) as CFTypeRef) };
        if !is_type(&el, el_id) {
            continue;
        }
        let r = el.as_CFTypeRef() as AXUIElementRef;
        // SAFETY: `r` is a live element.
        unsafe { AXUIElementSetMessagingTimeout(r, AX_TIMEOUT) };
        let Ok(frame) = frame_of(r) else { continue };
        if is_standard(r) {
            out.push((Win(el), frame));
        }
    }
    out
}

fn journal_path() -> &'static OnceLock<PathBuf> {
    static P: OnceLock<PathBuf> = OnceLock::new();
    &P
}

struct Real;

impl Ax for Real {
    type Win = Win;

    fn trusted(&self) -> bool {
        trusted(false)
    }

    fn scan(&self, strip: Frame) -> Option<Vec<Cand<Win>>> {
        let shown = on_screen_windows()?;
        // Only apps with a window over the strip are asked anything.
        let hit = |f: &Frame| f.x + f.w > strip.x && f.x < strip.x + strip.w && f.y + f.h > strip.y && f.y < strip.y + strip.h;
        let mut pids: Vec<i32> = shown.iter().filter(|(_, f)| hit(f)).map(|(p, _)| *p).collect();
        pids.sort_unstable();
        pids.dedup();
        let mut out = Vec::new();
        for pid in pids {
            let on_screen: Vec<Frame> = shown.iter().filter(|(p, _)| *p == pid).map(|(_, f)| *f).collect();
            let wins = app_windows(pid);
            let frames: Vec<Frame> = wins.iter().map(|(_, f)| *f).collect();
            for ((win, frame), ok) in wins.into_iter().zip(unambiguous(&on_screen, &frames)) {
                if ok && hit(&frame) {
                    out.push(Cand { win, pid, frame });
                }
            }
        }
        Some(out)
    }

    fn read(&self, w: &Win) -> Read {
        match frame_of(raw(w)) {
            Ok(f) => Read::Frame(f),
            Err(AX_INVALID_ELEMENT) => Read::Gone,
            Err(_) => Read::Transient,
        }
    }

    fn eligible(&self, w: &Win) -> bool {
        is_standard(raw(w))
    }

    fn write(&self, w: &Win, f: Frame) -> bool {
        let el = raw(w);
        let cur = frame_of(el).ok();
        let differs = |a: f64, b: f64| (a - b).abs() > 0.5;
        let mut ok = true;
        // Position first (a window moved left first has room to grow), the size after, then the
        // position again for an app that clamped it while the size changed.
        if cur.is_none_or(|c| differs(c.x, f.x) || differs(c.y, f.y)) {
            ok &= set_position(el, f.x, f.y);
        }
        if cur.is_none_or(|c| differs(c.w, f.w) || differs(c.h, f.h)) {
            ok &= set_size(el, f.w, f.h);
            if let Ok(c) = frame_of(el) {
                if (c.x - f.x).abs() > 0.5 || (c.y - f.y).abs() > 0.5 {
                    ok &= set_position(el, f.x, f.y);
                }
            }
        }
        ok
    }

    fn journal(&self, entries: &[JournalEntry]) {
        let Some(path) = journal_path().get() else { return };
        if entries.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Ok(json) = serde_json::to_vec(entries) {
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    fn windows_of(&self, pid: i32) -> Vec<(Win, Frame)> {
        app_windows(pid)
    }
}

fn load_journal(path: &PathBuf) -> Vec<JournalEntry> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

#[derive(Default)]
struct Shared {
    queue: Queue,
    waiters: HashMap<u64, Sender<()>>,
    next_token: u64,
}

fn shared() -> &'static (Mutex<Shared>, Condvar) {
    static S: OnceLock<(Mutex<Shared>, Condvar)> = OnceLock::new();
    S.get_or_init(|| (Mutex::new(Shared::default()), Condvar::new()))
}

/// Start the worker (once). `dir` is where the journal of moved windows is kept.
pub fn init(dir: PathBuf) {
    let path = dir.join("push-journal.json");
    if journal_path().set(path.clone()).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("edgemate-ax".into()).spawn(move || worker(path));
}

fn worker(path: PathBuf) {
    let ax = Real;
    let mut engine: Engine<Win> = Engine::new(load_journal(&path));
    let (lock, cv) = shared();
    loop {
        let job = {
            let mut g = lock.lock().unwrap();
            loop {
                if let Some(j) = g.queue.pop() {
                    break Some(j);
                }
                let wait = if engine.is_active() {
                    Some(TICK_MS)
                } else if engine.has_pending() {
                    Some(RETRY_MS)
                } else {
                    None
                };
                match wait {
                    None => g = cv.wait(g).unwrap(),
                    Some(ms) => {
                        let (g2, t) = cv.wait_timeout(g, Duration::from_millis(ms)).unwrap();
                        g = g2;
                        if t.timed_out() && g.queue.is_empty() {
                            break None;
                        }
                    }
                }
            }
        };
        // A panic in one pass must not end the worker (the records would be lost with it).
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match job {
            Some(Job::Show { screen, dock_w }) => {
                engine.show(&ax, screen, dock_w);
            }
            Some(Job::PutBack { token }) => {
                engine.put_back(&ax);
                if let Some(tx) = lock.lock().unwrap().waiters.remove(&token) {
                    let _ = tx.send(());
                }
            }
            None => {
                engine.tick(&ax);
            }
        }));
    }
}

fn enqueue(job: Job) {
    let (lock, cv) = shared();
    lock.lock().unwrap().queue.push(job);
    cv.notify_all();
}

/// The dock shows (or changed width) over `screen` (visible frame, points) with a strip `dock_w`
/// wide: other windows are kept out of it until `put_back`. Returns at once.
pub fn show(screen: Frame, dock_w: f64) {
    enqueue(Job::Show { screen, dock_w });
}

/// The dock is gone: restore what the user has not moved. Returns at once.
pub fn put_back_async() {
    let (lock, _) = shared();
    let token = {
        let mut g = lock.lock().unwrap();
        g.next_token += 1;
        g.next_token
    };
    enqueue(Job::PutBack { token });
}

/// Like `put_back_async` but waits up to `limit` for the restore (quit).
pub fn put_back_blocking(limit: Duration) {
    let (lock, _) = shared();
    let (tx, rx) = channel();
    let token = {
        let mut g = lock.lock().unwrap();
        g.next_token += 1;
        let t = g.next_token;
        g.waiters.insert(t, tx);
        t
    };
    enqueue(Job::PutBack { token });
    let _ = rx.recv_timeout(limit);
}
