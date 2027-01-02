use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use msm_core::{CoreError, CoreResult, ManagedProcessPort, ProcessLaunchSpec};
use msm_win32::JobObject;

use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const MAX_CAPTURED_LINES: usize = 4096;
const MAX_CAPTURED_BYTES: usize = 8 * 1024 * 1024;
const MAX_SINGLE_LINE_BYTES: usize = 64 * 1024;
const DEFAULT_COLLECT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct OutputBuffer {
    lines: VecDeque<ProcessOutputLine>,
    total_bytes: usize,
}

impl OutputBuffer {
    fn push(&mut self, line: ProcessOutputLine) {
        let added = line.text.len();
        self.total_bytes = self.total_bytes.saturating_add(added);
        self.lines.push_back(line);
        while self.lines.len() > MAX_CAPTURED_LINES
            || (self.total_bytes > MAX_CAPTURED_BYTES && self.lines.len() > 1)
        {
            if let Some(removed) = self.lines.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.text.len());
            }
        }
    }

    fn drain_all(&mut self) -> Vec<ProcessOutputLine> {
        self.total_bytes = 0;
        self.lines.drain(..).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStreamKind {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutputLine {
    pub stream: OutputStreamKind,
    pub text: String,
}

pub struct ManagedProcess {
    pid: u32,
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    _job: Option<JobObject>,
    lines: Arc<Mutex<OutputBuffer>>,
    readers: Mutex<Vec<JoinHandle<()>>>,
}

impl ManagedProcess {
    pub fn drain_output_lines(&self) -> Vec<ProcessOutputLine> {
        let Ok(mut guard) = self.lines.lock() else {
            return Vec::new();
        };
        guard.drain_all()
    }

    pub fn join_output_readers_timeout(&self, timeout: Duration) -> bool {
        let mut handles = match self.readers.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => return true,
        };
        let deadline = Instant::now() + timeout;
        while !handles.is_empty() && Instant::now() < deadline {
            handles.retain(|h| !h.is_finished());
            if !handles.is_empty() {
                thread::sleep(Duration::from_millis(20));
            }
        }
        handles.retain(|h| !h.is_finished());
        if handles.is_empty() {
            true
        } else {
            if let Ok(mut guard) = self.readers.lock() {
                guard.extend(handles);
            }
            false
        }
    }

    pub fn wait_with_collected_output(&self) -> CoreResult<(i32, String)> {
        self.wait_with_collected_output_timeout(DEFAULT_COLLECT_TIMEOUT)
    }

    fn wait_for_exit_with_timeout<F>(
        &self,
        timeout: Duration,
        poll_interval: Duration,
        mut on_poll: F,
    ) -> CoreResult<i32>
    where
        F: FnMut(),
    {
        let deadline = Instant::now() + timeout;
        let code = loop {
            on_poll();
            if let Some(status) = self.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = self.kill();
                let confirm_end = Instant::now() + Duration::from_secs(2);
                while Instant::now() < confirm_end {
                    if matches!(self.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                return Err(CoreError::process(format!(
                    "Timed out waiting for child process to exit (exceeded {}s); process was force-terminated",
                    timeout.as_secs()
                )));
            }
            thread::sleep(poll_interval);
        };
        if !self.join_output_readers_timeout(Duration::from_secs(3)) {
            crate::AppLogger::warn(
                "process",
                format!(
                    "Timed out waiting for child PID {} output reader threads to finish; skipping blocking wait",
                    self.pid
                ),
            );
        }
        Ok(code)
    }

    pub fn wait_with_line_callback_timeout<F>(
        &self,
        timeout: Duration,
        mut on_line: F,
    ) -> CoreResult<(i32, String)>
    where
        F: FnMut(&str),
    {
        let mut collected: VecDeque<String> = VecDeque::with_capacity(128);
        let mut drain_into = || {
            for line in self.drain_output_lines() {
                on_line(&line.text);
                if collected.len() >= 128 {
                    collected.pop_front();
                }
                collected.push_back(line.text);
            }
        };
        let code =
            self.wait_for_exit_with_timeout(timeout, Duration::from_millis(50), &mut drain_into)?;
        drain_into();
        let combined = collected.into_iter().collect::<Vec<_>>().join("\n");
        Ok((code, combined))
    }

    pub fn wait_with_collected_output_timeout(
        &self,
        timeout: Duration,
    ) -> CoreResult<(i32, String)> {
        let code = self.wait_for_exit_with_timeout(timeout, Duration::from_millis(25), || {})?;
        let combined = self
            .drain_output_lines()
            .into_iter()
            .map(|l| l.text)
            .collect::<Vec<_>>()
            .join("\n");
        Ok((code, combined))
    }
}

impl ManagedProcessPort for ManagedProcess {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn write_stdin_line(&self, line: &str) -> CoreResult<()> {
        if line.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
            return Err(CoreError::validation(
                "Child process command cannot contain newline or null characters",
            ));
        }
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| CoreError::process("Child process stdin lock is poisoned"))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(CoreError::process("Child process stdin is closed"));
        };
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| CoreError::process(format!("Failed to write child process command: {e}")))
    }

    fn try_wait(&self) -> CoreResult<Option<i32>> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| CoreError::process("Child process lock is poisoned"))?;
        let status = child
            .try_wait()
            .map_err(|e| CoreError::process(format!("Failed to poll child process status: {e}")))?;
        Ok(status.map(|s| s.code().unwrap_or(-1)))
    }

    fn kill(&self) -> CoreResult<()> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| CoreError::process("Child process lock is poisoned"))?;
        child
            .kill()
            .map_err(|e| CoreError::process(format!("Failed to terminate child process: {e}")))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessRunner;

impl ProcessRunner {
    pub fn new() -> Self {
        Self
    }

    pub fn run_in_new_console_timeout(
        &self,
        program: &Path,
        args: &[String],
        timeout: Duration,
    ) -> CoreResult<i32> {
        let mut child = Command::new(program)
            .args(args)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map_err(|e| {
                CoreError::process(format!(
                    "Failed to launch {} in a new console window: {e}",
                    program.display()
                ))
            })?;
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.code().unwrap_or(-1)),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(CoreError::process(format!(
                            "Timed out waiting for {} to exit (exceeded {}s); process was force-terminated",
                            program.display(),
                            timeout.as_secs()
                        )));
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    return Err(CoreError::process(format!(
                        "Failed to check exit status of {}: {e}",
                        program.display()
                    )));
                }
            }
        }
    }

    pub fn spawn_managed(&self, spec: &ProcessLaunchSpec) -> CoreResult<ManagedProcess> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if !spec.working_dir.as_os_str().is_empty() {
            cmd.current_dir(&spec.working_dir);
        }

        for (key, value) in &spec.env_overrides {
            match value {
                Some(v) => {
                    cmd.env(key, v);
                }
                None => {
                    cmd.env_remove(key);
                }
            }
        }

        if spec.no_window {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            CoreError::process(format!(
                "Failed to spawn process {}: {e}",
                spec.program.display()
            ))
        })?;
        let pid = child.id();

        let job = match JobObject::new_kill_on_close() {
            Ok(j) => {
                if let Err(err) = j.assign_pid(pid) {
                    crate::AppLogger::warn(
                        "process",
                        format!("Failed to assign child PID {pid} to Job Object: {err}"),
                    );
                }
                Some(j)
            }
            Err(err) => {
                crate::AppLogger::warn(
                    "process",
                    format!(
                        "Failed to create Job Object (child PID {pid} will not auto-terminate with host process): {err}"
                    ),
                );
                None
            }
        };

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let lines = Arc::new(Mutex::new(OutputBuffer::default()));
        let mut readers = Vec::new();

        if let Some(out) = stdout {
            let buf_lines = Arc::clone(&lines);
            readers.push(spawn_stream_reader(
                out,
                OutputStreamKind::Stdout,
                buf_lines,
            ));
        }
        if let Some(err) = stderr {
            let buf_lines = Arc::clone(&lines);
            readers.push(spawn_stream_reader(
                err,
                OutputStreamKind::Stderr,
                buf_lines,
            ));
        }

        Ok(ManagedProcess {
            pid,
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            _job: job,
            lines,
            readers: Mutex::new(readers),
        })
    }
}

fn spawn_stream_reader<R: std::io::Read + Send + 'static>(
    stream: R,
    kind: OutputStreamKind,
    target: Arc<Mutex<OutputBuffer>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut raw = Vec::with_capacity(256);
        loop {
            raw.clear();
            let Ok(n) = (&mut reader)
                .take(MAX_SINGLE_LINE_BYTES as u64)
                .read_until(b'\n', &mut raw)
            else {
                break;
            };
            if n == 0 {
                break;
            }
            while matches!(raw.last(), Some(b'\n' | b'\r')) {
                raw.pop();
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            if let Ok(mut guard) = target.lock() {
                guard.push(ProcessOutputLine { stream: kind, text });
            }
        }
    })
}
