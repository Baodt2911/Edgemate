//! The bookkeeping behind moving other windows aside (macOS), free of any system call so it is
//! built and tested on every OS: what was moved, restoring it (also after a crash, through a
//! journal), keeping new windows out of the strip, and the order of the work the single worker
//! thread does. `macos_ax.rs` supplies the real [`Ax`] adapter.
//!
//! Rules: nothing here blocks the main thread (the caller queues jobs); a record is kept until
//! its window was restored, found closed, or given up on after bounded retries; a window is never
//! moved without being recorded first-hand (read back after every write, even a failed one).

use super::push::{close, refit, squeeze, touches_strip, Frame};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// How often the worker looks for windows to keep out of the strip while the dock shows.
pub const TICK_MS: u64 = 1500;
/// Restores that failed on a read error are retried this many times, then given up on.
const MAX_RESTORE_TRIES: u8 = 5;
/// A window that stays in the strip after a push is pushed again this many times, then left.
const MAX_PUSH_TRIES: u8 = 3;

/// What the journal file keeps of a pushed window, enough to restore it after a crash.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub pid: i32,
    pub before: Frame,
    pub after: Frame,
}

/// A read of a window's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Read {
    Frame(Frame),
    /// The window is closed (the element is invalid): nothing to restore.
    Gone,
    /// The app did not answer (busy, timeout, permission revoked for now): try again later.
    Transient,
}

/// A window found overlapping the strip.
#[derive(Clone, Debug)]
pub struct Cand<W> {
    pub win: W,
    pub pid: i32,
    pub frame: Frame,
}

/// The system, as the engine sees it. Every call may be slow; the engine only runs on the worker.
pub trait Ax {
    type Win: Clone + PartialEq;
    fn trusted(&self) -> bool;
    /// Standard, visible, unambiguous windows of other apps that overlap `strip` on the screen
    /// list; None when the windows could not be listed.
    fn scan(&self, strip: Frame) -> Option<Vec<Cand<Self::Win>>>;
    fn read(&self, w: &Self::Win) -> Read;
    /// Not minimized and not full screen (re-checked before touching a window again).
    fn eligible(&self, w: &Self::Win) -> bool;
    /// Best effort: position, and size only when it differs. A false answer may still have moved it.
    fn write(&self, w: &Self::Win, f: Frame) -> bool;
    /// Save the records (an empty list deletes the file).
    fn journal(&self, entries: &[JournalEntry]);
    /// Every standard window of an app, for restoring after a crash.
    fn windows_of(&self, pid: i32) -> Vec<(Self::Win, Frame)>;
}

/// How a pass over the windows ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every window that overlapped the strip is out of it.
    Clear,
    /// Some window stays in the strip (an app clamps its size, or refuses).
    Unresolved,
    /// Not trusted, or the windows could not be listed: nothing was checked.
    Failed,
}

struct Rec<W> {
    win: W,
    pid: i32,
    before: Frame,
    after: Frame,
    /// Pushes tried while the window stayed in the strip.
    pushes: u8,
    /// Failed restores (read errors or a write that did not stick).
    restores: u8,
    /// The changed frame seen on the previous pass (a move is acted on once it holds still).
    seen: Option<Frame>,
}

pub struct Engine<W> {
    recs: Vec<Rec<W>>,
    desired: Option<(Frame, f64)>,
    applied_w: Option<f64>,
    refit_pending: bool,
    saved: Vec<JournalEntry>,
    to_recover: Vec<JournalEntry>,
}

impl<W: Clone + PartialEq> Engine<W> {
    /// `journal` is what a previous run left behind (restored once Accessibility allows it).
    pub fn new(journal: Vec<JournalEntry>) -> Self {
        Engine { recs: Vec::new(), desired: None, applied_w: None, refit_pending: false, saved: journal.clone(), to_recover: journal }
    }

    /// Whether the worker still has something to do while no dock shows (restores to retry).
    pub fn has_pending(&self) -> bool {
        !self.recs.is_empty() || !self.to_recover.is_empty()
    }
    pub fn is_active(&self) -> bool {
        self.desired.is_some()
    }
    #[cfg(test)]
    fn recorded(&self) -> usize {
        self.recs.len()
    }

    fn save<A: Ax<Win = W>>(&mut self, ax: &A) {
        let mut now: Vec<JournalEntry> = self.recs.iter().map(|r| JournalEntry { pid: r.pid, before: r.before, after: r.after }).collect();
        now.extend(self.to_recover.iter().copied());
        if now != self.saved {
            ax.journal(&now);
            self.saved = now;
        }
    }

    /// Restore what a crashed run left moved: a window of that app that is still where Edgemate
    /// put it goes back to its original frame. Entries stay until the permission allows it.
    fn recover<A: Ax<Win = W>>(&mut self, ax: &A) {
        if self.to_recover.is_empty() || !ax.trusted() {
            return;
        }
        for e in std::mem::take(&mut self.to_recover) {
            if let Some((w, _)) = ax.windows_of(e.pid).into_iter().find(|(_, f)| close(*f, e.after, 2.0)) {
                ax.write(&w, e.before);
            }
        }
        self.save(ax);
    }

    /// The dock is showing with this screen and strip width (also called again when either
    /// changes): refit what is recorded from its original frame, then look for windows to push.
    pub fn show<A: Ax<Win = W>>(&mut self, ax: &A, screen: Frame, dock_w: f64) -> Outcome {
        self.recover(ax);
        let changed = self.applied_w.is_none_or(|w| (w - dock_w).abs() > 0.5);
        self.desired = Some((screen, dock_w));
        if changed || self.refit_pending {
            self.refit_all(ax);
        }
        self.scan(ax)
    }

    /// One look for windows in the strip (the worker's tick while the dock shows).
    pub fn tick<A: Ax<Win = W>>(&mut self, ax: &A) -> Option<Outcome> {
        self.recover(ax);
        if self.desired.is_some() {
            if self.refit_pending {
                self.refit_all(ax);
            }
            Some(self.scan(ax))
        } else {
            if !self.recs.is_empty() {
                self.restore_all(ax);
            }
            None
        }
    }

    /// The dock is gone (hidden or quitting): put back what the user has not moved. True when
    /// nothing is left to restore; entries that could not be read are kept for a retry.
    pub fn put_back<A: Ax<Win = W>>(&mut self, ax: &A) -> bool {
        self.desired = None;
        self.applied_w = None;
        self.recover(ax);
        self.restore_all(ax);
        self.recs.is_empty()
    }

    fn restore_all<A: Ax<Win = W>>(&mut self, ax: &A) {
        let trusted = ax.trusted();
        let recs = std::mem::take(&mut self.recs);
        for mut r in recs {
            if !trusted {
                self.recs.push(r); // revoked for now: nothing is lost, nothing is tried
                continue;
            }
            match ax.read(&r.win) {
                Read::Gone => {}
                Read::Transient => {
                    r.restores += 1;
                    if r.restores < MAX_RESTORE_TRIES {
                        self.recs.push(r);
                    }
                }
                Read::Frame(now) if !close(r.after, now, 2.0) => {} // the user moved it: it stays
                Read::Frame(_) => {
                    ax.write(&r.win, r.before);
                    let done = matches!(ax.read(&r.win), Read::Frame(f) if close(f, r.before, 2.0));
                    r.restores += 1;
                    if !done && r.restores < MAX_RESTORE_TRIES {
                        if let Read::Frame(f) = ax.read(&r.win) {
                            if !close(f, r.after, 2.0) && !close(f, r.before, 2.0) {
                                r.after = f; // partly restored: what is there now is what to compare with
                            }
                        }
                        self.recs.push(r);
                    }
                }
            }
        }
        self.save(ax);
    }

    fn refit_all<A: Ax<Win = W>>(&mut self, ax: &A) {
        let Some((screen, dock_w)) = self.desired else { return };
        if !ax.trusted() {
            self.refit_pending = true;
            return;
        }
        self.refit_pending = false;
        self.applied_w = Some(dock_w);
        let recs = std::mem::take(&mut self.recs);
        for mut r in recs {
            match ax.read(&r.win) {
                Read::Gone => continue,
                Read::Transient => {
                    self.refit_pending = true;
                }
                Read::Frame(now) => {
                    if ax.eligible(&r.win) && close(r.after, now, 2.0) {
                        if let Some(new) = refit(r.before, r.after, now, screen, dock_w) {
                            ax.write(&r.win, new);
                            if let Read::Frame(f) = ax.read(&r.win) {
                                r.after = f;
                            }
                            r.pushes = 0;
                            if close(r.after, r.before, 2.0) {
                                continue; // back where it was and out of the strip: nothing to track
                            }
                        }
                    }
                }
            }
            self.recs.push(r);
        }
        self.save(ax);
    }

    /// Find windows in the strip: new ones are pushed at once; one the user (or the app) changed
    /// is pushed again once its frame holds still, so a drag is not fought.
    fn scan<A: Ax<Win = W>>(&mut self, ax: &A) -> Outcome {
        let Some((screen, dock_w)) = self.desired else { return Outcome::Failed };
        if !ax.trusted() {
            return Outcome::Failed;
        }
        let strip = Frame { x: screen.x + screen.w - dock_w, y: screen.y, w: dock_w, h: screen.h };
        let Some(cands) = ax.scan(strip) else { return Outcome::Failed };
        let mut outcome = Outcome::Clear;
        for c in cands {
            if !touches_strip(c.frame, screen, dock_w) {
                continue;
            }
            let idx = self.recs.iter().position(|r| r.win == c.win);
            let clear = match idx {
                None => self.push_one(ax, None, c.win, c.pid, c.frame, true),
                Some(i) => {
                    let r = &mut self.recs[i];
                    if close(r.after, c.frame, 2.0) {
                        // still where it was put, yet in the strip: an app that clamped the size
                        if r.pushes >= MAX_PUSH_TRIES {
                            false
                        } else {
                            r.pushes += 1;
                            self.push_one(ax, Some(i), c.win, c.pid, c.frame, false)
                        }
                    } else if r.seen.is_some_and(|s| close(s, c.frame, 2.0)) {
                        r.seen = None;
                        r.pushes = 0;
                        self.push_one(ax, Some(i), c.win, c.pid, c.frame, true) // a new baseline
                    } else {
                        r.seen = Some(c.frame);
                        false
                    }
                }
            };
            if !clear {
                outcome = Outcome::Unresolved;
            }
        }
        self.save(ax);
        outcome
    }

    /// Move one window out of the strip. `new_before`: its current frame becomes what a restore
    /// goes back to (a first push, or the user's new frame); false keeps the original.
    fn push_one<A: Ax<Win = W>>(&mut self, ax: &A, idx: Option<usize>, win: W, pid: i32, cur: Frame, new_before: bool) -> bool {
        let Some((screen, dock_w)) = self.desired else { return true };
        let Some(target) = squeeze(cur, screen, dock_w) else { return true };
        ax.write(&win, target);
        let mut actual = match ax.read(&win) {
            Read::Frame(f) => f,
            _ => target,
        };
        // An app that clamped the size is moved left instead, by the width it has.
        if squeeze(actual, screen, dock_w).is_some() {
            let strip_left = screen.x + screen.w - dock_w;
            let moved = Frame { x: screen.x.max(strip_left - actual.w), ..actual };
            if !close(moved, actual, 1.0) {
                ax.write(&win, moved);
                if let Read::Frame(f) = ax.read(&win) {
                    actual = f;
                }
            }
        }
        let clear = squeeze(actual, screen, dock_w).is_none();
        let changed = !close(actual, cur, 1.0);
        match idx {
            Some(i) => {
                let r = &mut self.recs[i];
                if new_before {
                    r.before = cur;
                }
                r.after = actual;
            }
            None if changed => self.recs.push(Rec { win, pid, before: cur, after: actual, pushes: 1, restores: 0, seen: None }),
            None => {}
        }
        clear
    }
}

/// The work the worker thread does, in order. Repeated or superseded work is dropped on the way in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Show { screen: Frame, dock_w: f64 },
    /// `token` identifies a caller that waits for it (quit).
    PutBack { token: u64 },
}

#[derive(Default)]
pub struct Queue {
    jobs: VecDeque<Job>,
}

impl Queue {
    pub fn push(&mut self, job: Job) {
        match job {
            // Only the latest show matters, and a show a restore follows is moot.
            Job::Show { .. } => {
                if matches!(self.jobs.back(), Some(Job::Show { .. })) {
                    self.jobs.pop_back();
                }
            }
            Job::PutBack { .. } => self.jobs.retain(|j| !matches!(j, Job::Show { .. })),
        }
        self.jobs.push_back(job);
    }
    pub fn pop(&mut self) -> Option<Job> {
        self.jobs.pop_front()
    }
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    const SCREEN: Frame = Frame { x: 0., y: 25., w: 1440., h: 875. };
    const MAX: Frame = Frame { x: 0., y: 25., w: 1440., h: 875. };
    fn f(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame { x, y, w, h }
    }

    #[derive(Clone)]
    struct Fake {
        frame: Frame,
        pid: i32,
        eligible: bool,
        /// the app refuses to be narrower than this
        min_w: f64,
        /// size writes are rejected
        fixed_size: bool,
        /// reads fail this many more times
        flaky_reads: u32,
        closed: bool,
    }
    fn win(frame: Frame) -> Fake {
        Fake { frame, pid: 1, eligible: true, min_w: 0., fixed_size: false, flaky_reads: 0, closed: false }
    }

    struct FakeAx {
        wins: RefCell<HashMap<u32, Fake>>,
        trusted: Cell<bool>,
        listing_fails: Cell<bool>,
        writes: Cell<u32>,
        journal: RefCell<Vec<JournalEntry>>,
    }
    impl FakeAx {
        fn new(ws: Vec<(u32, Fake)>) -> Self {
            FakeAx {
                wins: RefCell::new(ws.into_iter().collect()),
                trusted: Cell::new(true),
                listing_fails: Cell::new(false),
                writes: Cell::new(0),
                journal: RefCell::new(vec![]),
            }
        }
        fn frame(&self, id: u32) -> Frame {
            self.wins.borrow()[&id].frame
        }
        fn set(&self, id: u32, fr: Frame) {
            self.wins.borrow_mut().get_mut(&id).unwrap().frame = fr;
        }
    }
    impl Ax for FakeAx {
        type Win = u32;
        fn trusted(&self) -> bool {
            self.trusted.get()
        }
        fn scan(&self, strip: Frame) -> Option<Vec<Cand<u32>>> {
            if self.listing_fails.get() {
                return None;
            }
            let right = strip.x + strip.w;
            Some(
                self.wins
                    .borrow()
                    .iter()
                    .filter(|(_, w)| w.eligible && !w.closed && w.frame.x + w.frame.w > strip.x && w.frame.x < right)
                    .map(|(id, w)| Cand { win: *id, pid: w.pid, frame: w.frame })
                    .collect(),
            )
        }
        fn read(&self, id: &u32) -> Read {
            let mut m = self.wins.borrow_mut();
            let w = m.get_mut(id).unwrap();
            if w.closed {
                Read::Gone
            } else if w.flaky_reads > 0 {
                w.flaky_reads -= 1;
                Read::Transient
            } else {
                Read::Frame(w.frame)
            }
        }
        fn eligible(&self, id: &u32) -> bool {
            self.wins.borrow()[id].eligible
        }
        fn write(&self, id: &u32, to: Frame) -> bool {
            self.writes.set(self.writes.get() + 1);
            let mut m = self.wins.borrow_mut();
            let w = m.get_mut(id).unwrap();
            w.frame.x = to.x;
            w.frame.y = to.y;
            if w.fixed_size {
                return close(w.frame, to, 0.5);
            }
            w.frame.w = to.w.max(w.min_w);
            w.frame.h = to.h;
            true
        }
        fn journal(&self, e: &[JournalEntry]) {
            *self.journal.borrow_mut() = e.to_vec();
        }
        fn windows_of(&self, pid: i32) -> Vec<(u32, Frame)> {
            self.wins.borrow().iter().filter(|(_, w)| w.pid == pid && !w.closed).map(|(i, w)| (*i, w.frame)).collect()
        }
    }

    fn engine() -> Engine<u32> {
        Engine::new(vec![])
    }

    #[test]
    fn show_pushes_and_put_back_restores() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        assert_eq!(e.show(&ax, SCREEN, 420.), Outcome::Clear);
        assert_eq!(ax.frame(1), f(0., 25., 1020., 875.));
        assert!(e.put_back(&ax));
        assert_eq!(ax.frame(1), MAX);
        assert_eq!(*ax.journal.borrow(), vec![]);
    }

    #[test]
    fn a_window_the_user_moved_stays_where_it_was_put() {
        let ax = FakeAx::new(vec![(1, win(MAX)), (2, win(f(100., 100., 800., 500.)))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.set(1, f(40., 25., 900., 875.)); // dragged by hand
        e.put_back(&ax);
        assert_eq!(ax.frame(1), f(40., 25., 900., 875.));
    }

    #[test]
    fn a_fixed_size_window_that_took_only_the_position_is_recorded_and_restored() {
        let mut w = win(f(1140., 100., 300., 400.));
        w.fixed_size = true;
        let ax = FakeAx::new(vec![(1, w)]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        assert_eq!(ax.frame(1), f(720., 100., 300., 400.));
        assert_eq!(e.recorded(), 1, "moved, so it must be recorded even though the size write failed");
        e.put_back(&ax);
        assert_eq!(ax.frame(1), f(1140., 100., 300., 400.));
    }

    #[test]
    fn a_transient_read_error_does_not_lose_the_original_frame() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.wins.borrow_mut().get_mut(&1).unwrap().flaky_reads = 2;
        assert!(!e.put_back(&ax), "unreadable: kept for a retry");
        assert_eq!(e.recorded(), 1);
        assert_eq!(e.tick(&ax), None); // hidden: the worker retries
        assert_eq!(e.tick(&ax), None);
        assert_eq!(ax.frame(1), MAX);
        assert_eq!(e.recorded(), 0);
        assert_eq!(*ax.journal.borrow(), vec![]);
    }

    #[test]
    fn a_closed_window_drops_its_record_and_a_read_that_never_works_is_given_up() {
        let ax = FakeAx::new(vec![(1, win(MAX)), (2, win(f(900., 100., 500., 300.)))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        assert_eq!(e.recorded(), 2);
        ax.wins.borrow_mut().get_mut(&1).unwrap().closed = true;
        ax.wins.borrow_mut().get_mut(&2).unwrap().flaky_reads = 1000;
        e.put_back(&ax);
        for _ in 0..10 {
            e.tick(&ax);
        }
        assert_eq!(e.recorded(), 0, "bounded retries");
    }

    #[test]
    fn an_app_that_clamps_the_width_is_moved_left_instead() {
        let mut w = win(f(600., 25., 840., 700.));
        w.min_w = 600.;
        let ax = FakeAx::new(vec![(1, w)]);
        let mut e = engine();
        assert_eq!(e.show(&ax, SCREEN, 420.), Outcome::Clear);
        assert_eq!(ax.frame(1), f(420., 25., 600., 700.));
    }

    #[test]
    fn a_window_that_stays_in_the_strip_is_unresolved_not_clear() {
        let mut w = win(f(600., 25., 840., 700.));
        w.min_w = 1400.; // stays wider than the room, whatever is asked
        let ax = FakeAx::new(vec![(1, w)]);
        let mut e = engine();
        assert_eq!(e.show(&ax, SCREEN, 420.), Outcome::Unresolved);
        ax.listing_fails.set(true);
        assert_eq!(e.tick(&ax), Some(Outcome::Failed));
    }

    #[test]
    fn untrusted_does_nothing_and_loses_nothing() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.trusted.set(false);
        assert_eq!(e.tick(&ax), Some(Outcome::Failed));
        assert!(!e.put_back(&ax), "permission revoked: the restore waits");
        assert_eq!(e.recorded(), 1);
        ax.trusted.set(true);
        e.tick(&ax);
        assert_eq!(ax.frame(1), MAX);
    }

    #[test]
    fn permission_granted_while_showing_takes_effect_on_the_next_tick() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        ax.trusted.set(false);
        let mut e = engine();
        assert_eq!(e.show(&ax, SCREEN, 420.), Outcome::Failed);
        assert_eq!(ax.frame(1), MAX);
        ax.trusted.set(true);
        assert_eq!(e.tick(&ax), Some(Outcome::Clear));
        assert_eq!(ax.frame(1), f(0., 25., 1020., 875.));
    }

    #[test]
    fn a_window_that_opens_later_is_pushed_on_the_next_tick() {
        let ax = FakeAx::new(vec![]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.wins.borrow_mut().insert(7, win(f(200., 100., 1200., 600.)));
        e.tick(&ax);
        assert_eq!(ax.frame(7), f(200., 100., 820., 600.));
    }

    #[test]
    fn a_pushed_window_the_user_maximizes_is_pushed_again_once_it_holds_still_and_restores_to_that_frame() {
        let ax = FakeAx::new(vec![(1, win(f(100., 100., 1300., 600.)))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.); // pushed to 920 wide
        assert_eq!(ax.frame(1), f(100., 100., 920., 600.));
        ax.set(1, f(0., 25., 1440., 875.)); // the user maximizes it
        e.tick(&ax);
        assert_eq!(ax.frame(1), MAX, "first sight: the user may still be dragging");
        e.tick(&ax);
        assert_eq!(ax.frame(1), f(0., 25., 1020., 875.));
        e.put_back(&ax);
        assert_eq!(ax.frame(1), MAX, "the frame the user chose is what comes back");
    }

    #[test]
    fn a_quiet_tick_writes_nothing_so_nothing_can_loop() {
        let ax = FakeAx::new(vec![(1, win(MAX)), (2, win(f(0., 100., 500., 300.)))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        let n = ax.writes.get();
        for _ in 0..5 {
            assert_eq!(e.tick(&ax), Some(Outcome::Clear));
        }
        assert_eq!(ax.writes.get(), n);
    }

    #[test]
    fn a_dock_width_change_refits_from_the_original_frame_and_a_narrower_dock_gives_room_back() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        e.show(&ax, SCREEN, 600.);
        assert_eq!(ax.frame(1), f(0., 25., 840., 875.));
        e.show(&ax, SCREEN, 52.); // the rail
        assert_eq!(ax.frame(1), f(0., 25., 1388., 875.));
        e.show(&ax, SCREEN, 420.); // shown again whole from the rail (tray Settings)
        assert_eq!(ax.frame(1), f(0., 25., 1020., 875.));
        e.put_back(&ax);
        assert_eq!(ax.frame(1), MAX);
    }

    #[test]
    fn a_minimized_window_is_left_alone_by_a_refit_but_stays_recorded() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.wins.borrow_mut().get_mut(&1).unwrap().eligible = false;
        let n = ax.writes.get();
        e.show(&ax, SCREEN, 600.);
        assert_eq!(ax.writes.get(), n);
        assert_eq!(e.recorded(), 1);
    }

    #[test]
    fn a_transient_error_in_a_refit_is_retried_on_the_next_tick() {
        let ax = FakeAx::new(vec![(1, win(MAX))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        ax.wins.borrow_mut().get_mut(&1).unwrap().flaky_reads = 1;
        e.show(&ax, SCREEN, 52.); // the rail: nothing overlaps, only the refit can give the room back
        assert_eq!(ax.frame(1), f(0., 25., 1020., 875.));
        e.tick(&ax);
        assert_eq!(ax.frame(1), f(0., 25., 1388., 875.));
        e.put_back(&ax);
        assert_eq!(ax.frame(1), MAX, "the original frame survived the error");
    }

    #[test]
    fn the_journal_follows_the_records_and_a_new_run_restores_from_it() {
        let ax = FakeAx::new(vec![(1, win(MAX)), (2, win(f(1140., 100., 300., 400.)))]);
        let mut e = engine();
        e.show(&ax, SCREEN, 420.);
        let kept = ax.journal.borrow().clone();
        assert_eq!(kept.len(), 2);
        // the app crashed: a new engine starts with the journal, the windows are still pushed
        ax.set(2, f(60., 100., 300., 400.)); // the user moved this one meanwhile
        let mut e2 = Engine::new(kept);
        assert!(e2.has_pending());
        e2.tick(&ax);
        assert_eq!(ax.frame(1), MAX);
        assert_eq!(ax.frame(2), f(60., 100., 300., 400.), "moved by the user: left alone");
        assert!(!e2.has_pending());
        assert_eq!(*ax.journal.borrow(), vec![]);
    }

    #[test]
    fn crash_recovery_waits_for_the_permission() {
        let ax = FakeAx::new(vec![(1, f_pushed())]);
        ax.trusted.set(false);
        let entry = JournalEntry { pid: 1, before: MAX, after: f(0., 25., 1020., 875.) };
        let mut e = Engine::new(vec![entry]);
        e.tick(&ax);
        assert!(e.has_pending());
        ax.trusted.set(true);
        e.tick(&ax);
        assert_eq!(ax.frame(1), MAX);
    }
    fn f_pushed() -> Fake {
        win(f(0., 25., 1020., 875.))
    }

    #[test]
    fn queue_keeps_only_the_latest_show_and_drops_one_a_restore_follows() {
        let s = |w| Job::Show { screen: SCREEN, dock_w: w };
        let mut q = Queue::default();
        q.push(s(420.));
        q.push(s(600.));
        q.push(Job::PutBack { token: 1 });
        q.push(s(300.));
        q.push(s(52.));
        assert_eq!(q.pop(), Some(Job::PutBack { token: 1 }));
        assert_eq!(q.pop(), Some(s(52.)));
        assert_eq!(q.pop(), None);
        assert!(q.is_empty());
        q.push(s(420.));
        q.push(Job::PutBack { token: 2 });
        q.push(Job::PutBack { token: 3 });
        assert_eq!(q.pop(), Some(Job::PutBack { token: 2 }), "every waiting restore is answered");
        assert_eq!(q.pop(), Some(Job::PutBack { token: 3 }));
    }
}
