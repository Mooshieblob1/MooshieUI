use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::interrogator::{CategoryThresholds, InterrogationResult};

const WORKER_SCRIPT_NAME: &str = "interrogator_worker.py";
const WORKER_SCRIPT: &str = include_str!("interrogator_worker.py");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PythonTaggerStatus {
    pub python_available: bool,
    pub python_path: Option<String>,
    pub has_torch: bool,
    pub has_timm: bool,
    pub has_safetensors: bool,
    pub has_gpu: bool,
    pub missing_packages: Vec<String>,
}

/// Resolve the Python executable inside MooshieUI's managed ComfyUI venv.
pub fn resolve_venv_python(venv_path: &str) -> Option<PathBuf> {
    let trimmed = venv_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = Path::new(trimmed);
    #[cfg(target_os = "windows")]
    let candidate = base.join("Scripts").join("python.exe");
    #[cfg(not(target_os = "windows"))]
    let candidate = base.join("bin").join("python");

    if candidate.exists() {
        Some(candidate)
    } else {
        None
    }
}

/// Probe the managed Python venv for torch, torchvision, timm, safetensors,
/// Pillow, numpy, and GPU availability.
pub async fn check_python_status(venv_path: &str) -> PythonTaggerStatus {
    let Some(py_path) = resolve_venv_python(venv_path) else {
        return PythonTaggerStatus {
            python_available: false,
            python_path: None,
            has_torch: false,
            has_timm: false,
            has_safetensors: false,
            has_gpu: false,
            missing_packages: vec![
                "torch".into(),
                "torchvision".into(),
                "timm".into(),
                "safetensors".into(),
            ],
        };
    };

    let py_str = py_path.to_string_lossy().to_string();
    let probe = r#"import json
out = {"torch": False, "torchvision": False, "timm": False, "safetensors": False, "PIL": False, "numpy": False, "gpu": False}
for mod in ("torch", "torchvision", "timm", "safetensors", "PIL", "numpy"):
    try:
        m = __import__(mod)
        out[mod] = True
        if mod == "torch":
            out["gpu"] = bool(m.cuda.is_available() or (getattr(getattr(m, "backends", None), "mps", None) and m.backends.mps.is_available()))
    except Exception:
        pass
print(json.dumps(out))"#;

    let output = crate::comfyui::process::tokio_command_no_window(&py_path)
        .args(["-c", probe])
        .output()
        .await;

    let Ok(out) = output else {
        return PythonTaggerStatus {
            python_available: false,
            python_path: Some(py_str),
            has_torch: false,
            has_timm: false,
            has_safetensors: false,
            has_gpu: false,
            missing_packages: vec!["torch".into(), "timm".into(), "safetensors".into()],
        };
    };

    if !out.status.success() {
        return PythonTaggerStatus {
            python_available: true,
            python_path: Some(py_str),
            has_torch: false,
            has_timm: false,
            has_safetensors: false,
            has_gpu: false,
            missing_packages: vec!["timm".into()],
        };
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_default();
    let has_torch = v["torch"].as_bool().unwrap_or(false);
    let has_torchvision = v["torchvision"].as_bool().unwrap_or(false);
    let has_timm = v["timm"].as_bool().unwrap_or(false);
    let has_safetensors = v["safetensors"].as_bool().unwrap_or(false);
    let has_pil = v["PIL"].as_bool().unwrap_or(false);
    let has_numpy = v["numpy"].as_bool().unwrap_or(false);
    let has_gpu = v["gpu"].as_bool().unwrap_or(false);

    let mut missing = Vec::new();
    if !has_torch {
        missing.push("torch".to_string());
    }
    if !has_torchvision {
        missing.push("torchvision".to_string());
    }
    if !has_timm {
        missing.push("timm".to_string());
    }
    if !has_safetensors {
        missing.push("safetensors".to_string());
    }
    if !has_pil {
        missing.push("pillow".to_string());
    }
    if !has_numpy {
        missing.push("numpy".to_string());
    }

    PythonTaggerStatus {
        python_available: true,
        python_path: Some(py_str),
        has_torch,
        has_timm,
        has_safetensors,
        has_gpu,
        missing_packages: missing,
    }
}

struct RunningWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    python_path: PathBuf,
}

impl Drop for RunningWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Manages a persistent Python worker process for PyTorch/`timm` taggers.
#[derive(Default)]
pub struct PythonTaggerWorker {
    worker: Option<RunningWorker>,
}

impl PythonTaggerWorker {
    fn ensure_script_file(root_dir: &Path) -> Result<PathBuf, AppError> {
        std::fs::create_dir_all(root_dir)?;
        let path = root_dir.join(WORKER_SCRIPT_NAME);
        let needs_write = match std::fs::read_to_string(&path) {
            Ok(existing) => existing != WORKER_SCRIPT,
            Err(_) => true,
        };
        if needs_write {
            std::fs::write(&path, WORKER_SCRIPT)?;
        }
        Ok(path)
    }

    fn ensure_spawned(&mut self, python_path: &Path, root_dir: &Path) -> Result<(), AppError> {
        if let Some(w) = &mut self.worker {
            if w.python_path == python_path && matches!(w.child.try_wait(), Ok(None)) {
                return Ok(());
            }
            self.worker = None;
        }

        let script_path = Self::ensure_script_file(root_dir)?;
        let py_str = python_path.to_string_lossy();
        let mut cmd = crate::comfyui::process::std_command_no_window(&py_str);
        cmd.arg("-u")
            .arg(&script_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        let mut child = cmd.spawn().map_err(|e| {
            AppError::InterrogatorError(format!(
                "Failed to spawn Python tagger worker ({}): {}",
                py_str, e
            ))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            AppError::InterrogatorError("Failed to capture Python worker stdin".into())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            AppError::InterrogatorError("Failed to capture Python worker stdout".into())
        })?;

        self.worker = Some(RunningWorker {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            python_path: python_path.to_path_buf(),
        });
        Ok(())
    }

    fn send_and_read(
        &mut self,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, AppError> {
        let w = self
            .worker
            .as_mut()
            .ok_or_else(|| AppError::InterrogatorError("Python worker not running".into()))?;
        let line = serde_json::to_string(request).map_err(|e| {
            AppError::InterrogatorError(format!("Failed to serialize worker request: {}", e))
        })?;
        writeln!(w.stdin, "{}", line).map_err(|e| {
            AppError::InterrogatorError(format!("Failed to write to Python worker: {}", e))
        })?;
        w.stdin.flush().map_err(|e| {
            AppError::InterrogatorError(format!("Failed to flush Python worker stdin: {}", e))
        })?;

        let mut resp_line = String::new();
        let n = w.stdout.read_line(&mut resp_line).map_err(|e| {
            AppError::InterrogatorError(format!("Failed to read from Python worker: {}", e))
        })?;
        if n == 0 {
            return Err(AppError::InterrogatorError(
                "Python tagger worker exited unexpectedly (check logs or install 'timm')".into(),
            ));
        }

        let parsed: serde_json::Value = serde_json::from_str(resp_line.trim()).map_err(|e| {
            AppError::InterrogatorError(format!(
                "Invalid JSON response from Python tagger worker: {}",
                e
            ))
        })?;
        Ok(parsed)
    }

    /// Run inference via the managed venv Python worker. Retries once if a
    /// previously-cached worker exited on idle timeout between calls.
    pub fn infer(
        &mut self,
        venv_path: &str,
        root_dir: &Path,
        family_key: &str,
        model_dir: &Path,
        image_bytes: &[u8],
        thresholds: CategoryThresholds,
    ) -> Result<InterrogationResult, AppError> {
        let python_path = resolve_venv_python(venv_path).ok_or_else(|| {
            AppError::InterrogatorError(
                "ComfyUI Python environment not found. Complete ComfyUI setup first or pick an ONNX tagger model.".into(),
            )
        })?;

        use base64::Engine;
        let image_b64 = base64::engine::general_purpose::STANDARD.encode(image_bytes);
        let request = serde_json::json!({
            "cmd": "infer",
            "family": family_key,
            "model_dir": model_dir.to_string_lossy(),
            "image_b64": image_b64,
            "thresholds": thresholds,
        });

        let resp = {
            self.ensure_spawned(&python_path, root_dir)?;
            match self.send_and_read(&request) {
                Ok(v) => v,
                Err(_) => {
                    // Retry once in case worker just exited cleanly on idle timer.
                    self.worker = None;
                    self.ensure_spawned(&python_path, root_dir)?;
                    self.send_and_read(&request)?
                }
            }
        };

        if !resp["ok"].as_bool().unwrap_or(false) {
            let err_msg = resp["error"]
                .as_str()
                .unwrap_or("Unknown Python worker error");
            if err_msg.contains("No module named 'timm'")
                || err_msg.contains("No module named \"timm\"")
            {
                return Err(AppError::InterrogatorError(
                    "Missing 'timm' Python package in ComfyUI venv. Click Install timm in the model picker to install it.".into(),
                ));
            }
            return Err(AppError::InterrogatorError(err_msg.to_string()));
        }

        let parsed: InterrogationResult =
            serde_json::from_value(resp["result"].clone()).map_err(|e| {
                AppError::InterrogatorError(format!(
                    "Invalid tagger result payload from worker: {}",
                    e
                ))
            })?;
        Ok(parsed)
    }

    /// Gracefully ask the worker to unload VRAM and shut down.
    pub fn unload(&mut self) {
        if self.worker.is_some() {
            let _ = self.send_and_read(&serde_json::json!({ "cmd": "unload" }));
            self.worker = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_script_is_embedded_and_non_empty() {
        assert!(WORKER_SCRIPT.contains("def _handle_infer"));
        assert!(WORKER_SCRIPT.contains("torch.sigmoid"));
    }

    #[test]
    fn empty_venv_path_resolves_to_none() {
        assert!(resolve_venv_python("").is_none());
        assert!(resolve_venv_python("   ").is_none());
        assert!(resolve_venv_python("/nonexistent/mooshieui/venv-xyz").is_none());
    }

    #[test]
    fn ensure_script_file_writes_expected_worker() {
        let dir = std::env::temp_dir().join(format!("mooshieui-pyworker-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let written = PythonTaggerWorker::ensure_script_file(&dir).unwrap();
        assert_eq!(written.file_name().unwrap(), WORKER_SCRIPT_NAME);
        assert_eq!(std::fs::read_to_string(&written).unwrap(), WORKER_SCRIPT);
        std::fs::remove_dir_all(&dir).ok();
    }
}
