use crate::InferenceError;
use ort::environment::Environment;
use ort::ep;
#[cfg(target_os = "windows")]
use ort::ep::ExecutionProvider;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static FORCE_CPU_OVERRIDE: AtomicBool = AtomicBool::new(false);

pub fn parse_force_cpu_value(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub fn set_force_cpu(force: bool) {
    FORCE_CPU_OVERRIDE.store(force, Ordering::SeqCst);
}

pub fn is_force_cpu() -> bool {
    FORCE_CPU_OVERRIDE.load(Ordering::SeqCst)
        || std::env::var("FOVEA_FORCE_CPU")
            .map(|v| parse_force_cpu_value(&v))
            .unwrap_or(false)
}

/// Returns the single process-global ONNX Runtime environment shared with `oar-ocr`.
pub fn shared_ort_env() -> Result<Environment, InferenceError> {
    Ok(oar_ocr::core::inference::initialize_ort_environment()?)
}

pub fn is_directml_available() -> bool {
    if is_force_cpu() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        ep::DirectML::is_available().unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// CPU-only session (AVX2) loaded exclusively from disk with arena allocator disabled.
pub fn build_cpu_session(path: &Path, intra_threads: usize) -> Result<Session, InferenceError> {
    let env = shared_ort_env()?;
    let session = Session::builder(&env)?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(intra_threads)?
        .with_inter_threads(1)?
        .with_memory_pattern(false)?
        .with_parallel_execution(false)?
        .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])?
        .commit_from_file(path)?;
    Ok(session)
}

/// DirectML session with silent fallback to CPU (no `.error_on_failure()`),
/// memory pattern disabled, parallel execution disabled, CPU arena disabled,
/// and loaded exclusively from disk via `.commit_from_file`.
/// When `FOVEA_FORCE_CPU=1` (or `set_force_cpu(true)`) is active, delegates
/// directly to `build_cpu_session` without registering DirectML.
pub fn build_directml_session(
    path: &Path,
    intra_threads: usize,
) -> Result<Session, InferenceError> {
    if is_force_cpu() {
        return build_cpu_session(path, intra_threads);
    }

    let env = shared_ort_env()?;
    let builder = Session::builder(&env)?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(intra_threads)?
        .with_inter_threads(1)?
        .with_memory_pattern(false)?
        .with_parallel_execution(false)?;

    #[cfg(target_os = "windows")]
    let mut builder = builder.with_execution_providers([
        ep::DirectML::default().build(),
        ep::CPU::default().with_arena_allocator(false).build(),
    ])?;

    #[cfg(not(target_os = "windows"))]
    let mut builder = builder
        .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])?;

    Ok(builder.commit_from_file(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_cpu_parsing_and_override_disable_directml() {
        for truthy in ["1", "true", "TRUE", " yes ", "on"] {
            assert!(
                parse_force_cpu_value(truthy),
                "expected truthy for {truthy}"
            );
        }
        for falsy in ["", "0", "false", "no", "off", "cpu"] {
            assert!(!parse_force_cpu_value(falsy), "expected falsy for {falsy}");
        }

        let prev = FORCE_CPU_OVERRIDE.load(Ordering::SeqCst);
        set_force_cpu(true);
        let active = is_force_cpu();
        let dml = is_directml_available();
        set_force_cpu(prev);

        assert!(active);
        assert!(!dml);
    }
}
