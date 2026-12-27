//! 無黑窗直接行程啟動、環境變數淨化、Job Object 綁定與背景輸出串流。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use msm_core::{CoreError, CoreResult, ManagedProcessPort, ProcessLaunchSpec, ProcessRunnerPort};
use msm_win32::JobObject;

use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const MAX_CAPTURED_LINES: usize = 4096;
const MAX_SINGLE_LINE_BYTES: usize = 64 * 1024;
const DEFAULT_COLLECT_TIMEOUT: Duration = Duration::from_secs(60);

/// 輸出資料流來源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStreamKind {
    Stdout,
    Stderr,
}

/// 單行子行程輸出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutputLine {
    pub stream: OutputStreamKind,
    pub text: String,
}

/// 受管子行程控制包裝（含 JobObject 與背景 stdout/stderr 串流）。
pub struct ManagedProcess {
    pid: u32,
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    _job: Option<JobObject>,
    lines: Arc<Mutex<VecDeque<ProcessOutputLine>>>,
    readers: Mutex<Vec<JoinHandle<()>>>,
}

impl ManagedProcess {
    /// 取出目前累積的所有輸出行並清空緩衝區。
    pub fn drain_output_lines(&self) -> Vec<ProcessOutputLine> {
        let Ok(mut guard) = self.lines.lock() else {
            return Vec::new();
        };
        guard.drain(..).collect()
    }

    /// 等待背景輸出讀取執行緒完成（通常於行程結束後呼叫）。
    pub fn join_output_readers(&self) {
        let handles = match self.readers.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => return,
        };
        for handle in handles {
            let _ = handle.join();
        }
    }

    /// 有限時間等待背景輸出讀取執行緒結束；逾時時回傳 false，避免管線未關閉造成永久卡死。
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

    /// 方便快速取得結束代碼與合併文字輸出（供短行程偵測與工具呼叫，預設 60 秒逾時並終止）。
    pub fn wait_with_collected_output(&self) -> CoreResult<(i32, String)> {
        self.wait_with_collected_output_timeout(DEFAULT_COLLECT_TIMEOUT)
    }

    /// 以指定逾時輪詢等待子行程結束，並即時將每行輸出交給回呼（適合安裝器進度估算）。
    pub fn wait_with_line_callback_timeout<F>(
        &self,
        timeout: Duration,
        mut on_line: F,
    ) -> CoreResult<(i32, String)>
    where
        F: FnMut(&str),
    {
        let deadline = Instant::now() + timeout;
        let mut collected: VecDeque<String> = VecDeque::with_capacity(128);
        let code = loop {
            for line in self.drain_output_lines() {
                on_line(&line.text);
                if collected.len() >= 128 {
                    collected.pop_front();
                }
                collected.push_back(line.text);
            }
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
                    "等待子行程結束逾時（超過 {} 秒），已強制終止",
                    timeout.as_secs()
                )));
            }
            thread::sleep(Duration::from_millis(50));
        };
        if !self.join_output_readers_timeout(Duration::from_secs(3)) {
            crate::AppLogger::warn(
                "process",
                format!(
                    "等待子行程 PID {} 輸出讀取執行緒結束逾時，略過阻塞等待",
                    self.pid
                ),
            );
        }
        for line in self.drain_output_lines() {
            on_line(&line.text);
            if collected.len() >= 128 {
                collected.pop_front();
            }
            collected.push_back(line.text);
        }
        let combined = collected.into_iter().collect::<Vec<_>>().join("\n");
        Ok((code, combined))
    }

    /// 以指定逾時輪詢等待子行程結束；逾時則強制終止並回傳錯誤，避免卡死執行緒。
    pub fn wait_with_collected_output_timeout(
        &self,
        timeout: Duration,
    ) -> CoreResult<(i32, String)> {
        let deadline = Instant::now() + timeout;
        let code = loop {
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
                    "等待子行程結束逾時（超過 {} 秒），已強制終止",
                    timeout.as_secs()
                )));
            }
            thread::sleep(Duration::from_millis(25));
        };
        if !self.join_output_readers_timeout(Duration::from_secs(3)) {
            crate::AppLogger::warn(
                "process",
                format!(
                    "等待子行程 PID {} 輸出讀取執行緒結束逾時，略過阻塞等待",
                    self.pid
                ),
            );
        }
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
            return Err(CoreError::validation("子行程指令不可包含換行或空字元"));
        }
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| CoreError::process("子行程標準輸入鎖異常"))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(CoreError::process("子行程標準輸入已關閉"));
        };
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| CoreError::process(format!("寫入子行程指令失敗：{e}")))
    }

    fn try_wait(&self) -> CoreResult<Option<i32>> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| CoreError::process("子行程鎖異常"))?;
        let status = child
            .try_wait()
            .map_err(|e| CoreError::process(format!("檢查子行程狀態失敗：{e}")))?;
        Ok(status.map(|s| s.code().unwrap_or(-1)))
    }

    fn wait(&self) -> CoreResult<i32> {
        loop {
            if let Some(code) = self.try_wait()? {
                return Ok(code);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn kill(&self) -> CoreResult<()> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| CoreError::process("子行程鎖異常"))?;
        child
            .kill()
            .map_err(|e| CoreError::process(format!("終止子行程失敗：{e}")))
    }
}

/// 統一的無黑窗行程執行器（不經 cmd.exe）。
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessRunner;

impl ProcessRunner {
    pub fn new() -> Self {
        Self
    }

    /// 在獨立可見的終端機視窗執行子行程（不重導向 stdio，讓 CLI 進度條與狀態直接顯示），
    /// 並於指定逾時內等待結束；逾時則強制終止並回傳錯誤。
    ///
    /// 刻意不綁定 `KILL_ON_JOB_CLOSE`，避免管理員關閉時意外中斷 OS 套件安裝交易。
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
                CoreError::process(format!("於終端機視窗啟動 {} 失敗：{e}", program.display()))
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
                            "等待 {} 結束逾時（超過 {} 秒），已強制終止",
                            program.display(),
                            timeout.as_secs()
                        )));
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    return Err(CoreError::process(format!(
                        "檢查 {} 執行狀態失敗：{e}",
                        program.display()
                    )));
                }
            }
        }
    }

    /// 依規格啟動受管子行程並回傳具名 ManagedProcess。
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
            CoreError::process(format!("啟動行程 {} 失敗：{e}", spec.program.display()))
        })?;
        let pid = child.id();

        let job = match JobObject::new_kill_on_close() {
            Ok(j) => {
                if let Err(err) = j.assign_pid(pid) {
                    crate::AppLogger::warn(
                        "process",
                        format!("無法將子行程 PID {pid} 指派至 Job Object：{err}"),
                    );
                }
                Some(j)
            }
            Err(err) => {
                crate::AppLogger::warn(
                    "process",
                    format!(
                        "建立 Job Object 失敗（子行程 PID {pid} 將無法隨主程式自動回收）：{err}"
                    ),
                );
                None
            }
        };

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let lines = Arc::new(Mutex::new(VecDeque::new()));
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

impl ProcessRunnerPort for ProcessRunner {
    fn spawn(&self, spec: &ProcessLaunchSpec) -> CoreResult<Box<dyn ManagedProcessPort>> {
        let managed = self.spawn_managed(spec)?;
        Ok(Box::new(managed))
    }
}

fn spawn_stream_reader<R: std::io::Read + Send + 'static>(
    stream: R,
    kind: OutputStreamKind,
    target: Arc<Mutex<VecDeque<ProcessOutputLine>>>,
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
                if guard.len() >= MAX_CAPTURED_LINES {
                    guard.pop_front();
                }
                guard.push_back(ProcessOutputLine { stream: kind, text });
            }
        }
    })
}
