//! Windows process-tree protection: app-wide Job Object (kills every child when Edgemate dies),
//! per-child Job Object (stops a single chat cleanly), ToolHelp32 snapshot fallback, and `process_running`.
#![cfg(windows)]

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, STILL_ACTIVE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcess, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

#[derive(Debug)]
pub struct JobHandle(HANDLE);

// SAFETY: Win32 Job Object handles are thread-safe kernel objects.
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

static APP_JOB: OnceLock<JobHandle> = OnceLock::new();

fn create_job(flags: JOB_OBJECT_LIMIT) -> Option<JobHandle> {
    unsafe {
        let job = JobHandle(CreateJobObjectW(None, PCWSTR::null()).ok()?);
        set_limits(&job, flags).then_some(job)
    }
}

fn set_limits(job: &JobHandle, flags: JOB_OBJECT_LIMIT) -> bool {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = flags;
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    }
    .is_ok()
}

/// Processes started from now on are not in the app's job, so they live on when Edgemate exits
/// (the update installer, the restarted app). What is already in the job still dies with it.
pub fn let_children_outlive_app() {
    if let Some(job) = APP_JOB.get()
        && !set_limits(job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK)
    {
        eprintln!("edgemate: the installer may be stopped with the app (job limits not changed)");
    }
}

/// Assign Edgemate itself to a kill-on-close Job Object with breakaway allowed (for login terminals).
/// Every child spawned afterwards inherits the Job automatically with no spawn race.
pub fn init_app_job() {
    if APP_JOB.get().is_some() {
        return;
    }
    let Some(job) = create_job(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK) else {
        eprintln!("edgemate: could not create app Job Object");
        return;
    };
    unsafe {
        if let Err(e) = AssignProcessToJobObject(job.0, GetCurrentProcess()) {
            eprintln!("edgemate: could not assign process to Job Object: {e}");
            return;
        }
    }
    let _ = APP_JOB.set(job);
}

/// Assign a single child process to its own nested Job Object so stopping one chat kills its whole tree.
pub fn assign_child_job(pid: u32) -> Option<JobHandle> {
    let job = create_job(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
    unsafe {
        let proc = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid).ok()?;
        let res = AssignProcessToJobObject(job.0, proc);
        let _ = CloseHandle(proc);
        res.ok()?;
    }
    Some(job)
}

/// Terminate every process inside `job`.
pub fn kill_job(job: &JobHandle) {
    if !job.0.is_invalid() {
        unsafe {
            let _ = TerminateJobObject(job.0, 1);
        }
    }
}

/// Fallback when a per-child Job Object could not be assigned: walk the process snapshot and
/// terminate `root_pid` and all its descendants.
pub fn kill_tree_by_snapshot(root_pid: u32) {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
        };
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                children.entry(entry.th32ParentProcessID).or_default().push(entry.th32ProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let mut victims = Vec::new();
        let mut seen = HashSet::new();
        let mut stack = vec![root_pid];
        while let Some(p) = stack.pop() {
            if !seen.insert(p) {
                continue;
            }
            victims.push(p);
            if let Some(kids) = children.get(&p) {
                stack.extend(kids.iter().copied());
            }
        }
        // Kill descendants first, then root.
        for p in victims.into_iter().rev() {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// True when `pid` can be opened and its exit code is `STILL_ACTIVE` (259).
pub fn process_running(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code).is_ok();
        let _ = CloseHandle(h);
        ok && code == STILL_ACTIVE.0 as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_job_accepts_the_limits_an_update_needs() {
        let job = create_job(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK).unwrap();
        assert!(set_limits(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK));
    }
}
