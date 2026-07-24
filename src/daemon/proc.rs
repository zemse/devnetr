//! Supervised child processes.
//!
//! Every process gets its own log file rather than sharing the terminal,
//! because a devnet is a dozen chatty clients at once and interleaved output is
//! unreadable. `dn logs <node>` tails these.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::core::ProcessState;

/// One supervised process.
#[derive(Debug)]
pub struct Process {
    /// e.g. `lighthouse-reth-1/el`.
    pub label: String,
    pub log_path: PathBuf,
    child: Option<Child>,
    state: ProcessState,
    restarts: u32,
    /// Kept so a restart can re-run the identical command.
    program: PathBuf,
    args: Vec<String>,
}

impl Process {
    /// Describe a process without starting it.
    pub fn new(
        label: impl Into<String>,
        program: impl Into<PathBuf>,
        args: Vec<String>,
        log_path: impl Into<PathBuf>,
    ) -> Process {
        Process {
            label: label.into(),
            log_path: log_path.into(),
            child: None,
            state: ProcessState::Stopped,
            restarts: 0,
            program: program.into(),
            args,
        }
    }

    pub fn state(&self) -> ProcessState {
        self.state
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id())
    }

    /// The command as it would be typed, for logs and `dn plan --argv`.
    pub fn command_line(&self) -> String {
        format!("{} {}", self.program.display(), self.args.join(" "))
    }

    /// Spawn the process, appending both streams to its log file.
    pub fn start(&mut self) -> anyhow::Result<()> {
        if self.child.is_some() {
            anyhow::bail!("{} is already running", self.label);
        }
        if let Some(parent) = self.log_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)?;
        let errlog = log.try_clone()?;

        self.state = ProcessState::Starting;
        let child = Command::new(&self.program)
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(errlog))
            .spawn()
            .map_err(|e| anyhow::anyhow!("failed to spawn {}: {e}", self.command_line()))?;

        self.child = Some(child);
        self.state = ProcessState::Running;
        Ok(())
    }

    /// Check whether the process is still alive, without blocking.
    ///
    /// Call this on every poll: a client that exits on its own would otherwise
    /// keep reporting `Running` forever.
    pub fn poll(&mut self) -> ProcessState {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_status)) => {
                    self.child = None;
                    self.state = ProcessState::Crashed;
                }
                Ok(None) => self.state = ProcessState::Running,
                Err(_) => {
                    self.child = None;
                    self.state = ProcessState::Crashed;
                }
            }
        }
        self.state
    }

    /// Terminate the process and reap it.
    pub fn stop(&mut self) -> anyhow::Result<()> {
        if let Some(mut child) = self.child.take() {
            child.kill().ok();
            child.wait().ok();
        }
        self.state = ProcessState::Stopped;
        Ok(())
    }

    /// Stop then start, counting the restart.
    pub fn restart(&mut self) -> anyhow::Result<()> {
        self.stop()?;
        self.restarts += 1;
        self.start()
    }

    /// Replace the argv, taking effect on the next start.
    pub fn set_args(&mut self, args: Vec<String>) {
        self.args = args;
    }

    /// Swap the binary in place, for testing a rebuilt client.
    pub fn set_program(&mut self, program: impl Into<PathBuf>) {
        self.program = program.into();
    }

    /// Last `n` lines of the log.
    pub fn log_tail(&self, n: usize) -> Vec<String> {
        tail(&self.log_path, n)
    }
}

impl Drop for Process {
    /// A supervised process must not outlive its supervisor, or a crashed
    /// daemon leaves a dozen clients holding ports.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.kill().ok();
            child.wait().ok();
        }
    }
}

/// How much of the end of a log is read at a time when looking for `n` lines.
const TAIL_CHUNK: u64 = 16 * 1024;

/// Read the last `n` lines of a file, tolerating a missing one.
///
/// Seeks from the end and grows the window rather than reading the file, which
/// it used to do. A client that has been up an hour writes a log measured in
/// hundreds of megabytes, and the dashboard tails one every second while a node
/// detail screen is open.
pub fn tail(path: &Path, n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return Vec::new();
    };

    let mut window = 0u64;
    let mut buf = Vec::new();
    while window < len {
        window = (window + TAIL_CHUNK).min(len);
        if file.seek(SeekFrom::Start(len - window)).is_err() {
            return Vec::new();
        }
        buf = vec![0; window as usize];
        if file.read_exact(&mut buf).is_err() {
            return Vec::new();
        }
        // One more newline than asked for, because the window almost certainly
        // starts mid-line and that fragment is not a line anyone wants to read.
        // Having n whole ones after it is what makes the fragment droppable.
        if buf.iter().filter(|b| **b == b'\n').count() > n {
            break;
        }
    }

    // Lossy because a window boundary can split a multibyte character, and only
    // the fragment at the front can be affected, which is dropped anyway.
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .skip(lines.len().saturating_sub(n))
        .map(|s| s.to_string())
        .collect()
}

/// Create the log file for a process up front, so a tail before first start
/// shows an empty file rather than an error.
pub fn touch_log(path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    File::options().create(true).append(true).open(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_log(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dn-proc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(format!("{tag}.log"))
    }

    #[test]
    fn a_process_runs_and_is_reaped_when_it_exits() {
        let log = tmp_log("echo");
        std::fs::remove_file(&log).ok();
        let mut p = Process::new("test/echo", "/bin/echo", vec!["hello".into()], &log);

        assert_eq!(p.state(), ProcessState::Stopped);
        p.start().unwrap();
        assert!(p.pid().is_some());

        // `echo` exits immediately, so polling must notice rather than
        // reporting Running forever.
        let mut state = p.poll();
        for _ in 0..100 {
            if state != ProcessState::Running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            state = p.poll();
        }
        assert_eq!(state, ProcessState::Crashed, "exit should be observed");
        assert_eq!(p.log_tail(10), ["hello"]);
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn stopping_a_long_running_process_works() {
        let log = tmp_log("sleep");
        std::fs::remove_file(&log).ok();
        let mut p = Process::new("test/sleep", "/bin/sleep", vec!["30".into()], &log);
        p.start().unwrap();
        assert_eq!(p.poll(), ProcessState::Running);
        p.stop().unwrap();
        assert_eq!(p.state(), ProcessState::Stopped);
        assert!(p.pid().is_none());
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn restart_counts_and_keeps_the_same_command() {
        let log = tmp_log("restart");
        std::fs::remove_file(&log).ok();
        let mut p = Process::new("test/sleep", "/bin/sleep", vec!["30".into()], &log);
        p.start().unwrap();
        let first = p.pid();
        p.restart().unwrap();
        assert_eq!(p.restarts(), 1);
        assert_ne!(p.pid(), first, "restart should be a new process");
        p.stop().unwrap();
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn starting_twice_is_refused_rather_than_leaking_the_first() {
        let log = tmp_log("double");
        std::fs::remove_file(&log).ok();
        let mut p = Process::new("test/sleep", "/bin/sleep", vec!["30".into()], &log);
        p.start().unwrap();
        assert!(
            p.start().is_err(),
            "a second start would orphan the first process"
        );
        p.stop().unwrap();
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn a_missing_binary_fails_at_spawn_with_the_command_in_the_message() {
        let log = tmp_log("missing");
        let mut p = Process::new("test/nope", "/definitely/not/here", vec![], &log);
        let err = p.start().unwrap_err().to_string();
        assert!(err.contains("/definitely/not/here"), "{err}");
    }

    #[test]
    fn tailing_a_missing_log_is_empty_not_an_error() {
        assert!(tail(Path::new("/definitely/not/here.log"), 10).is_empty());
    }

    /// The dashboard tails a live log every second, so this reads from the end
    /// in chunks. The seam between chunks is where that goes wrong: a window
    /// that lands mid-line must not hand back half a line as if it were one.
    #[test]
    fn tailing_reads_whole_lines_from_the_end_of_a_long_log() {
        let log = tmp_log("tail");
        std::fs::remove_file(&log).ok();
        let body: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&log, &body).unwrap();
        assert!(
            body.len() as u64 > TAIL_CHUNK,
            "the test needs several chunks"
        );

        let got = tail(&log, 3);
        assert_eq!(got, ["line 19997", "line 19998", "line 19999"]);
        assert_eq!(tail(&log, 1), ["line 19999"]);
        assert!(tail(&log, 0).is_empty());

        // Asking for more than the file holds is the whole file, not a panic.
        assert_eq!(tail(&log, 50_000).len(), 20_000);
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn tailing_a_log_with_no_trailing_newline_keeps_the_last_line() {
        let log = tmp_log("partial");
        std::fs::write(&log, "first\nsecond").unwrap();
        assert_eq!(tail(&log, 2), ["first", "second"]);
        std::fs::remove_file(&log).ok();
    }

    #[test]
    fn command_line_round_trips_for_display() {
        let p = Process::new(
            "x",
            "/bin/geth",
            vec!["--datadir=/tmp/x".into()],
            "/tmp/x.log",
        );
        assert_eq!(p.command_line(), "/bin/geth --datadir=/tmp/x");
    }
}
