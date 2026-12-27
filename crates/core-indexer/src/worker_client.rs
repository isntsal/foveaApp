use crate::IndexerError;
use memex_types::{WorkerRequest, WorkerResponse};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrDevice {
    Cpu,
    DirectMl,
}

impl OcrDevice {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::DirectMl => "dml",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub worker_exe: PathBuf,
    pub models_dir: PathBuf,
    pub pdfium_dll: PathBuf,
    pub idle_timeout_secs: u64,
    pub ocr_device: OcrDevice,
    pub text_model: Option<PathBuf>,
    pub tokenizer: Option<PathBuf>,
    pub vision_model: Option<PathBuf>,
}

struct RunningWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    last_activity: Instant,
}

#[cfg(windows)]
fn read_child_private_mb(child: &Child) -> f64 {
    use core::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };

    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        GetProcessMemoryInfo(
            child.as_raw_handle(),
            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            pmc.cb,
        )
    };
    if ok == 0 {
        0.0
    } else {
        pmc.PrivateUsage as f64 / 1_048_576.0
    }
}

#[cfg(not(windows))]
fn read_child_private_mb(_child: &Child) -> f64 {
    0.0
}

/// Manages the disposable `memex-worker.exe` subprocess so parent processes
/// retain 0 MB of ONNX Runtime / DirectML / PDFium memory when idle.
pub struct WorkerClient {
    config: WorkerConfig,
    running: Option<RunningWorker>,
    peak_private_mb: f64,
    pub calls_count: usize,
}

impl WorkerClient {
    pub fn new(config: WorkerConfig) -> Self {
        Self {
            config,
            running: None,
            peak_private_mb: 0.0,
            calls_count: 0,
        }
    }

    pub fn peak_private_mb(&self) -> f64 {
        self.peak_private_mb
    }

    pub fn is_running(&mut self) -> bool {
        match &mut self.running {
            Some(w) => w.child.try_wait().ok().flatten().is_none(),
            None => false,
        }
    }

    /// Replace worker configuration (e.g. immediately after first-run model download)
    /// and restart on next call so updated model paths take effect without restarting Fovea.
    pub fn update_config(&mut self, config: WorkerConfig) {
        let changed = self.config.text_model != config.text_model
            || self.config.tokenizer != config.tokenizer
            || self.config.vision_model != config.vision_model
            || self.config.models_dir != config.models_dir;
        self.config = config;
        if changed {
            self.shutdown();
        }
    }

    fn ensure_running(&mut self) -> Result<&mut RunningWorker, IndexerError> {
        let alive = match &mut self.running {
            Some(w) => w.child.try_wait().ok().flatten().is_none(),
            None => false,
        };
        if alive {
            return Ok(self.running.as_mut().unwrap());
        }

        let mut cmd = Command::new(&self.config.worker_exe);
        cmd.arg("--models-dir")
            .arg(&self.config.models_dir)
            .arg("--pdfium-dll")
            .arg(&self.config.pdfium_dll)
            .arg("--idle-timeout-secs")
            .arg(self.config.idle_timeout_secs.to_string())
            .arg("--ocr-device")
            .arg(self.config.ocr_device.as_arg());
        if let Some(tm) = &self.config.text_model {
            cmd.arg("--text-model").arg(tm);
        }
        if let Some(tk) = &self.config.tokenizer {
            cmd.arg("--tokenizer").arg(tk);
        }
        if let Some(vm) = &self.config.vision_model {
            cmd.arg("--vision-model").arg(vm);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                IndexerError::Worker(format!(
                    "failed to spawn {}: {e}",
                    self.config.worker_exe.display()
                ))
            })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| IndexerError::Worker("missing worker stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| IndexerError::Worker("missing worker stdout".into()))?;
        self.running = Some(RunningWorker {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            last_activity: Instant::now(),
        });
        Ok(self.running.as_mut().unwrap())
    }

    pub fn send(&mut self, req: &WorkerRequest) -> Result<WorkerResponse, IndexerError> {
        self.calls_count += 1;
        let line = serde_json::to_string(req)
            .map_err(|e| IndexerError::Worker(format!("serialize request failed: {e}")))?;

        let w = self.ensure_running()?;
        writeln!(w.stdin, "{line}")
            .map_err(|e| IndexerError::Worker(format!("write stdin failed: {e}")))?;
        w.stdin
            .flush()
            .map_err(|e| IndexerError::Worker(format!("flush stdin failed: {e}")))?;

        let mut resp_line = String::new();
        let n = w
            .stdout
            .read_line(&mut resp_line)
            .map_err(|e| IndexerError::Worker(format!("read stdout failed: {e}")))?;
        if n == 0 {
            self.running = None;
            return Err(IndexerError::Worker("worker exited unexpectedly".into()));
        }

        let mem = read_child_private_mb(&w.child);
        w.last_activity = Instant::now();
        if mem > self.peak_private_mb {
            self.peak_private_mb = mem;
        }

        let resp: WorkerResponse = serde_json::from_str(resp_line.trim())
            .map_err(|e| IndexerError::Worker(format!("invalid worker JSON: {e}")))?;
        if let WorkerResponse::Error { message } = &resp {
            return Err(IndexerError::Worker(message.clone()));
        }
        Ok(resp)
    }

    pub fn shutdown_if_idle(&mut self, ttl: Duration) {
        let should_stop = self
            .running
            .as_ref()
            .is_some_and(|w| w.last_activity.elapsed() >= ttl);
        if should_stop {
            self.shutdown();
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(mut w) = self.running.take() {
            let mem = read_child_private_mb(&w.child);
            if mem > self.peak_private_mb {
                self.peak_private_mb = mem;
            }
            if let Ok(line) = serde_json::to_string(&WorkerRequest::Shutdown) {
                let _ = writeln!(w.stdin, "{line}");
                let _ = w.stdin.flush();
            }
            let _ = w.child.wait();
        }
    }
}

impl Drop for WorkerClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}
