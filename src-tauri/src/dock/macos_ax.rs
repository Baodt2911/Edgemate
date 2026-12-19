//! The Accessibility side of making room for the dock on macOS: find the other apps' standard
//! windows, move or shrink the ones that overlap the dock's strip, and put them back later.
//! The geometry decisions are in `push.rs`; this file only talks to the system.
//!
//! Plain `extern "C"` declarations keep this free of extra crates; no private API is used.
#![cfg(target_os = "macos")]

use super::push::{refit, restore_to, squeeze, Frame};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFRelease, CFTypeRef};
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use core_foundation_sys::number::{CFNumberGetValue, CFNumberRef, kCFNumberSInt32Type};
use core_foundation_sys::string::CFStringRef;
use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;

type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
const AX_OK: i32 = 0;
const AX_VALUE_POINT: u32 = 1;
const AX_VALUE_SIZE: u32 = 2;
/// kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
const CG_ON_SCREEN: u32 = 1 | 16;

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
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: *mut CFTypeRef) -> i32;
    fn AXUIElementSetAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> AXValueRef;
    fn AXValueGetValue(value: AXValueRef, kind: u32, out: *mut c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGWindowOwnerPID: CFStringRef;
    static kCGWindowLayer: CFStringRef;
    static kCGWindowBounds: CFStringRef;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut Rc) -> bool;
}

/// A window Edgemate moved: the retained element, where it was, and where Edgemate put it.
struct Pushed {
    el: CFType,
    before: Frame,
    after: Frame,
}
// SAFETY: an AXUIElementRef is a plain CF object that the system allows to be used from any thread;
// the list is only touched under its mutex.
unsafe impl Send for Pushed {}
static PUSHED: Mutex<Vec<Pushed>> = Mutex::new(Vec::new());

/// Whether Edgemate may use the Accessibility API; `prompt` shows the system dialog when it may not.
pub fn trusted(prompt: bool) -> bool {
    // SAFETY: the constant is a valid CFString for the process lifetime.
    let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
    let opts = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(prompt).as_CFType())]);
    // SAFETY: `opts` is a valid CFDictionary.
    unsafe { AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef()) }
}

fn copy_attr(el: AXUIElementRef, name: &str) -> Option<CFType> {
    let key = CFString::new(name);
    let mut value: CFTypeRef = ptr::null();
    // SAFETY: `el` is a live element, `key` a valid CFString, `value` a valid out-pointer.
    let err = unsafe { AXUIElementCopyAttributeValue(el, key.as_concrete_TypeRef(), &mut value) };
    if err != AX_OK || value.is_null() {
        return None;
    }
    // SAFETY: Copy* returns a +1 reference.
    Some(unsafe { CFType::wrap_under_create_rule(value) })
}

fn set_attr(el: AXUIElementRef, name: &str, value: CFTypeRef) -> bool {
    let key = CFString::new(name);
    // SAFETY: as in `copy_attr`; `value` is a valid CF object.
    unsafe { AXUIElementSetAttributeValue(el, key.as_concrete_TypeRef(), value) == AX_OK }
}

fn read_frame(el: AXUIElementRef) -> Option<Frame> {
    let pos = copy_attr(el, "AXPosition")?;
    let size = copy_attr(el, "AXSize")?;
    let (mut p, mut s) = (Pt::default(), Sz::default());
    // SAFETY: both values are AXValues of the asked kind; the out-pointers match the kinds.
    let ok = unsafe {
        AXValueGetValue(pos.as_CFTypeRef(), AX_VALUE_POINT, &mut p as *mut Pt as *mut c_void)
            && AXValueGetValue(size.as_CFTypeRef(), AX_VALUE_SIZE, &mut s as *mut Sz as *mut c_void)
    };
    ok.then_some(Frame { x: p.x, y: p.y, w: s.w, h: s.h })
}

/// Apply `f`: position first, then size, then the position again (a window that was clamped
/// while the size changed ends up where it was asked to be).
fn write_frame(el: AXUIElementRef, f: Frame) -> bool {
    let p = Pt { x: f.x, y: f.y };
    let s = Sz { w: f.w, h: f.h };
    // SAFETY: the pointers are to live locals of the asked kinds; the created values are released below.
    unsafe {
        let pv = AXValueCreate(AX_VALUE_POINT, &p as *const Pt as *const c_void);
        let sv = AXValueCreate(AX_VALUE_SIZE, &s as *const Sz as *const c_void);
        if pv.is_null() || sv.is_null() {
            if !pv.is_null() {
                CFRelease(pv);
            }
            if !sv.is_null() {
                CFRelease(sv);
            }
            return false;
        }
        let a = set_attr(el, "AXPosition", pv);
        let b = set_attr(el, "AXSize", sv);
        let c = set_attr(el, "AXPosition", pv);
        CFRelease(pv);
        CFRelease(sv);
        a && b && c
    }
}

fn number_i32(dict: CFDictionaryRef, key: CFStringRef) -> Option<i32> {
    // SAFETY: `dict` is a window-info dictionary; a present value is a CFNumber.
    unsafe {
        let v = CFDictionaryGetValue(dict, key as *const c_void);
        if v.is_null() {
            return None;
        }
        let mut out: i32 = 0;
        CFNumberGetValue(v as CFNumberRef, kCFNumberSInt32Type, &mut out as *mut i32 as *mut c_void)
            .then_some(out)
    }
}

/// The on-screen layer-0 windows of other apps: (pid, bounds). Layer 0 is the normal window layer.
fn on_screen_windows() -> Vec<(i32, Frame)> {
    let own = std::process::id() as i32;
    let mut out = Vec::new();
    // SAFETY: the list is a +1 CFArray of CFDictionaries, released below; values are borrowed from it.
    unsafe {
        let list = CGWindowListCopyWindowInfo(CG_ON_SCREEN, 0);
        if list.is_null() {
            return out;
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
            if !b.is_null() && CGRectMakeWithDictionaryRepresentation(b, &mut r) {
                out.push((pid, Frame { x: r.origin.x, y: r.origin.y, w: r.size.w, h: r.size.h }));
            }
        }
        CFRelease(list as CFTypeRef);
    }
    out
}

fn near(a: Frame, b: Frame) -> bool {
    (a.x - b.x).abs() <= 2.0 && (a.y - b.y).abs() <= 2.0 && (a.w - b.w).abs() <= 2.0 && (a.h - b.h).abs() <= 2.0
}

fn flag(el: AXUIElementRef, name: &str) -> bool {
    copy_attr(el, name).and_then(|v| v.downcast::<CFBoolean>()).is_some_and(bool::from)
}

fn is_standard(el: AXUIElementRef) -> bool {
    let sub = copy_attr(el, "AXSubrole").and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string());
    sub.as_deref() == Some("AXStandardWindow") && !flag(el, "AXMinimized") && !flag(el, "AXFullScreen")
}

/// Standard, visible windows of other apps with their frames.
fn candidates() -> Vec<(CFType, Frame)> {
    let shown = on_screen_windows();
    let mut pids: Vec<i32> = shown.iter().map(|(p, _)| *p).collect();
    pids.sort_unstable();
    pids.dedup();
    let mut out = Vec::new();
    for pid in pids {
        // SAFETY: Create* returns a +1 reference, owned by `app`.
        let app = unsafe {
            let r = AXUIElementCreateApplication(pid);
            if r.is_null() {
                continue;
            }
            CFType::wrap_under_create_rule(r as CFTypeRef)
        };
        let Some(list) = copy_attr(app.as_CFTypeRef() as AXUIElementRef, "AXWindows") else { continue };
        let arr = list.as_CFTypeRef() as CFArrayRef;
        // SAFETY: the attribute is a CFArray of AXUIElements; items are borrowed and retained here.
        let count = unsafe { CFArrayGetCount(arr) };
        for i in 0..count {
            let el = unsafe { CFType::wrap_under_get_rule(CFArrayGetValueAtIndex(arr, i) as CFTypeRef) };
            let raw = el.as_CFTypeRef() as AXUIElementRef;
            let Some(frame) = read_frame(raw) else { continue };
            // Only a window the screen shows right now (not one on another Space).
            if !shown.iter().any(|(p, b)| *p == pid && near(*b, frame)) || !is_standard(raw) {
                continue;
            }
            out.push((el, frame));
        }
    }
    out
}

/// Move or shrink every window that overlaps the dock's strip. `screen` is the visible frame of
/// the dock's screen and `dock_w` the strip's width, both in points. Returns how many moved.
pub fn push_aside(screen: Frame, dock_w: f64) -> usize {
    let mut moved = 0;
    for (el, before) in candidates() {
        let mut list = PUSHED.lock().unwrap();
        if list.iter().any(|p| p.el == el) {
            continue; // already recorded: it keeps its first `before` and follows `refit_all`
        }
        let Some(target) = squeeze(before, screen, dock_w) else { continue };
        let raw = el.as_CFTypeRef() as AXUIElementRef;
        if !write_frame(raw, target) {
            continue;
        }
        // The app may clamp the frame; what is on screen now is what the user must not have moved.
        let after = read_frame(raw).unwrap_or(target);
        list.push(Pushed { el, before, after });
        moved += 1;
    }
    moved
}

/// Put back every window the user has not moved since, and forget all records.
pub fn put_back() {
    let list = std::mem::take(&mut *PUSHED.lock().unwrap());
    for p in list {
        let raw = p.el.as_CFTypeRef() as AXUIElementRef;
        let Some(now) = read_frame(raw) else { continue };
        if let Some(back) = restore_to(p.before, p.after, now) {
            write_frame(raw, back);
        }
    }
}

/// The dock changed width: refit the recorded windows from their original frames, then push the
/// windows that were not recorded yet.
pub fn refit_all(screen: Frame, dock_w: f64) {
    {
        let mut list = PUSHED.lock().unwrap();
        list.retain_mut(|p| {
            let raw = p.el.as_CFTypeRef() as AXUIElementRef;
            let Some(now) = read_frame(raw) else { return false }; // closed
            if let Some(new) = refit(p.before, p.after, now, screen, dock_w) {
                if write_frame(raw, new) {
                    p.after = read_frame(raw).unwrap_or(new);
                }
            }
            true // a window the user moved stays recorded so it is never pushed again
        });
    }
    push_aside(screen, dock_w);
}
