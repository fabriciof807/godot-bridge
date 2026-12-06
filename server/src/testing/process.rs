//! Runs a child process in its own group/job with a timeout; kills the whole tree on timeout or drop.

use super::ProcOutcome;
use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

const TAIL_LINES: usize = 200;
const MAX_DIAGNOSTIC_LINES: usize = 2000;
/// How long to keep draining pipes after the direct child exited (background grandchildren may hold them).
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Kills the process tree when dropped unless disarmed.
struct TreeGuard {
    #[cfg(unix)]
    pgid: i32,
    #[cfg(windows)]
    job: windows_job::Job,
    armed: bool,
}

impl TreeGuard {
    fn kill(&self) {
        #[cfg(unix)]
        // SAFETY: plain syscall; negative pid targets the process group we created.
        unsafe {
            libc::kill(-self.pgid, libc::SIGKILL);
        }
        #[cfg(windows)]
        self.job.terminate();
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        if self.armed {
            self.kill();
        }
    }
}

#[cfg(windows)]
mod windows_job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct Job(HANDLE);
    // SAFETY: a job handle can be used from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn new(process: HANDLE) -> std::io::Result<Job> {
            // SAFETY: standard Win32 calls; handles are checked and closed on drop.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let job = Job(h);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                    || AssignProcessToJobObject(h, process) == 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        pub fn terminate(&self) {
            // SAFETY: valid job handle owned by self.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closing our own handle; KILL_ON_JOB_CLOSE reaps the tree.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn spawn_reader<R: AsyncRead + Unpin + Send + 'static>(
    r: R,
    tx: mpsc::UnboundedSender<String>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut lines = BufReader::new(r).lines();
        // Invalid UTF-8 ends the stream with an error; keep what was read.
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send(line).is_err() {
                break;
            }
        }
    })
}

/// Returns true if a stdout/stderr line is a diagnostic line (error, warning, exception, or leak)
/// that must be preserved for the post-run log/leak gate even if more than `TAIL_LINES` follow it.
pub fn is_diagnostic_line(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("ERROR:")
        || t.starts_with("USER ERROR:")
        || t.starts_with("SCRIPT ERROR:")
        || t.starts_with("SHADER ERROR:")
        || t.starts_with("WARNING:")
        || t.starts_with("USER WARNING:")
        || t.starts_with("Unhandled exception")
        || t.starts_with("Unhandled Exception")
    {
        return true;
    }
    if (t.starts_with("E ") || t.starts_with("W "))
        && t[2..]
            .trim_start()
            .split_once(char::is_whitespace)
            .is_some_and(|(stamp, _)| {
                stamp.contains(':') && stamp.chars().all(|c| c.is_ascii_digit() || c == ':')
            })
    {
        return true;
    }
    if t.contains("ObjectDB instances leaked")
        || t.contains("RID allocations")
        || t.contains("Orphan StringName")
        || t.contains("leaked at exit")
        || t.contains("Leaked instance:")
        || (t.contains("Exception:") && (t.contains("System.") || t.contains("Godot.")))
    {
        return true;
    }
    false
}

async fn drain(mut rx: mpsc::UnboundedReceiver<String>) -> (Vec<String>, Vec<String>) {
    let mut tail: VecDeque<String> = VecDeque::with_capacity(TAIL_LINES);
    let mut diag: Vec<String> = Vec::new();
    let mut prev_was_diag = false;
    while let Some(line) = rx.recv().await {
        let is_diag = is_diagnostic_line(&line);
        let is_ctx = prev_was_diag && line.starts_with("   at: ");
        if (is_diag || is_ctx) && diag.len() < MAX_DIAGNOSTIC_LINES {
            diag.push(line.clone());
        }
        prev_was_diag = is_diag;
        if tail.len() == TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }
    (tail.into(), diag)
}

fn guard_for(child: &Child) -> std::io::Result<TreeGuard> {
    #[cfg(unix)]
    {
        let pid = child
            .id()
            .ok_or_else(|| std::io::Error::other("child exited before start"))?;
        Ok(TreeGuard {
            pgid: pid as i32,
            armed: true,
        })
    }
    #[cfg(windows)]
    {
        let h = child
            .raw_handle()
            .ok_or_else(|| std::io::Error::other("child exited before start"))?;
        Ok(TreeGuard {
            job: windows_job::Job::new(h as _)?,
            armed: true,
        })
    }
}

/// Runs `argv` (never through a shell) and returns its outcome. On timeout, or when the future is
/// dropped, the whole process tree is killed.
pub async fn run_with_timeout(
    argv: &[String],
    cwd: &Path,
    env_set: &[(String, String)],
    env_unset: &[String],
    timeout: Duration,
) -> std::io::Result<ProcOutcome> {
    let (prog, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty argv"))?;
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for k in env_unset {
        cmd.env_remove(k);
    }
    for (k, v) in env_set {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    cmd.process_group(0);

    let start = Instant::now();
    let mut child = cmd.spawn()?;
    let mut guard = match guard_for(&child) {
        Ok(g) => g,
        Err(e) => {
            let _ = child.start_kill();
            return Err(e);
        }
    };

    let (tx, rx) = mpsc::unbounded_channel();
    let mut readers = Vec::new();
    if let Some(o) = child.stdout.take() {
        readers.push(spawn_reader(o, tx.clone()));
    }
    if let Some(e) = child.stderr.take() {
        readers.push(spawn_reader(e, tx.clone()));
    }
    drop(tx);
    let collector = tokio::spawn(drain(rx));

    let (exit_code, timed_out) = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(status) => (status?.code(), false),
        Err(_) => {
            guard.kill();
            let _ = child.wait().await;
            (None, true)
        }
    };
    if timed_out {
        // The group is dead, so pipes close promptly.
        for r in readers {
            let _ = r.await;
        }
    } else {
        // Leftover background processes may still hold the pipes; give them a short grace period.
        let _ = tokio::time::timeout(DRAIN_GRACE, async {
            for r in &mut readers {
                let _ = r.await;
            }
        })
        .await;
        for r in &readers {
            r.abort();
        }
    }
    guard.armed = false;
    let (output_tail, diagnostic_lines) = collector.await.unwrap_or_default();
    Ok(ProcOutcome {
        exit_code,
        timed_out,
        output_tail,
        diagnostic_lines,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}
