use crate::InferenceError;
use ort::environment::Environment;
use ort::ep;
#[cfg(target_os = "windows")]
use ort::ep::ExecutionProvider;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use std::path::Path;

/// Returns the single process-global ONNX Runtime environment shared with `oar-ocr`.
pub fn shared_ort_env() -> Result<Environment, InferenceError> {
    Ok(oar_ocr::core::inference::initialize_ort_environment()?)
}

pub fn is_directml_available() -> bool {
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
pub fn build_directml_session(
    path: &Path,
    intra_threads: usize,
) -> Result<Session, InferenceError> {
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
