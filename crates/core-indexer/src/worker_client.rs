use crate::IndexerError;
use memex_types::{
    WORKER_FRAME_PREFIX, WorkerRequest, WorkerRequestEnvelope, WorkerResponse,
    WorkerResponseEnvelope,
};

const MAX_SPURIOUS_LINES: usize = 256;

/// Parses a single stdout line from `memex-worker`. Returns `None` for spurious
/// C/C++ runtime notices (e.g. ONNX Runtime / DirectML) lacking the frame prefix.
pub fn parse_framed_response(
    line: &str,
) -> Option<Result<WorkerResponseEnvelope, serde_json::Error>> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let payload = trimmed.strip_prefix(WORKER_FRAME_PREFIX)?;
    Some(serde_json::from_str::<WorkerResponseEnvelope>(payload))
}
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
    next_req_id: u64,
    peak_private_mb: f64,
    pub calls_count: usize,
}

impl WorkerClient {
    pub fn new(config: WorkerConfig) -> Self {
        Self {
            config,
            running: None,
            next_req_id: 1,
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
    /// Returns `true` when model paths changed.
    pub fn update_config(&mut self, config: WorkerConfig) -> bool {
        let changed = self.config.text_model != config.text_model
            || self.config.tokenizer != config.tokenizer
            || self.config.vision_model != config.vision_model
            || self.config.models_dir != config.models_dir;
        self.config = config;
        if changed {
            self.shutdown();
        }
        changed
    }

    fn abort_worker(&mut self) {
        if let Some(mut w) = self.running.take() {
            let mem = read_child_private_mb(&w.child);
            if mem > self.peak_private_mb {
                self.peak_private_mb = mem;
            }
            let _ = w.child.kill();
            let _ = w.child.wait();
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
        let force_cpu = std::env::var("FOVEA_FORCE_CPU")
            .map(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false);
        if force_cpu {
            cmd.arg("--force-cpu").env("FOVEA_FORCE_CPU", "1");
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
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.wrapping_add(1).max(1);

        let envelope = WorkerRequestEnvelope {
            req_id,
            payload: req.clone(),
        };
        let line = serde_json::to_string(&envelope)
            .map_err(|e| IndexerError::Worker(format!("serialize request failed: {e}")))?;

        let write_res = {
            let w = self.ensure_running()?;
            writeln!(w.stdin, "{line}")
                .and_then(|()| w.stdin.flush())
                .map_err(|e| IndexerError::Worker(format!("stdin IPC failed: {e}")))
        };
        if let Err(err) = write_res {
            self.abort_worker();
            return Err(err);
        }

        let mut resp_line = String::new();
        let mut env_opt: Option<WorkerResponseEnvelope> = None;
        for _ in 0..MAX_SPURIOUS_LINES {
            resp_line.clear();
            let read_res = match self.running.as_mut() {
                Some(w) => w.stdout.read_line(&mut resp_line),
                None => {
                    return Err(IndexerError::Worker("worker handle missing".into()));
                }
            };
            let n = match read_res {
                Ok(n) => n,
                Err(e) => {
                    self.abort_worker();
                    return Err(IndexerError::Worker(format!("read stdout failed: {e}")));
                }
            };
            if n == 0 {
                self.abort_worker();
                return Err(IndexerError::Worker("worker exited unexpectedly".into()));
            }

            if let Some(parsed) = parse_framed_response(&resp_line) {
                match parsed {
                    Ok(env) => {
                        env_opt = Some(env);
                        break;
                    }
                    Err(e) => {
                        self.abort_worker();
                        return Err(IndexerError::Worker(format!("invalid worker JSON: {e}")));
                    }
                }
            }
        }

        let Some(env) = env_opt else {
            self.abort_worker();
            return Err(IndexerError::Worker(
                "worker exceeded spurious stdout limit without framed reply".into(),
            ));
        };

        if let Some(w) = self.running.as_mut() {
            let mem = read_child_private_mb(&w.child);
            w.last_activity = Instant::now();
            if mem > self.peak_private_mb {
                self.peak_private_mb = mem;
            }
        }

        if env.req_id != req_id {
            self.abort_worker();
            return Err(IndexerError::Worker(format!(
                "worker protocol desync: expected req_id {req_id}, got {}",
                env.req_id
            )));
        }

        if let WorkerResponse::Error { message } = &env.payload {
            return Err(IndexerError::Worker(message.clone()));
        }
        Ok(env.payload)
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
            let env = WorkerRequestEnvelope {
                req_id: 0,
                payload: WorkerRequest::Shutdown,
            };
            if let Ok(line) = serde_json::to_string(&env) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framed_parser_skips_spurious_stdout_and_decodes_envelope() {
        assert!(parse_framed_response("[DirectML] warning: fallback node\n").is_none());
        let env = WorkerResponseEnvelope {
            req_id: 7,
            payload: WorkerResponse::Ack,
        };
        let wire = format!(
            "{WORKER_FRAME_PREFIX}{}\n",
            serde_json::to_string(&env).unwrap()
        );
        let parsed = parse_framed_response(&wire).unwrap().unwrap();
        assert_eq!(parsed.req_id, 7);
        assert!(matches!(parsed.payload, WorkerResponse::Ack));

        let broken = format!("{WORKER_FRAME_PREFIX}{{not-json\n");
        assert!(parse_framed_response(&broken).unwrap().is_err());
    }
}
