use std::path::PathBuf;

/// Which backend the brain uses for deep reasoning / summarization.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainBackend {
    /// Use a local Ollama instance (gemma3:4b or user-specified model).
    Ollama,
    /// Default: use an Antigravity IDE window (identified by title) as the reasoning engine.
    /// Requires a window named `brain_window_name` to be open.
    Antigravity,
}

/// Configuration for the Bridge Brain, loaded once at startup from environment variables.
#[derive(Debug, Clone)]
pub struct BrainConfig {
    /// Which inference backend to use.
    pub backend: BrainBackend,
    /// Ollama model name (only used when backend == Ollama).
    /// Env: `OLLAMA_MODEL`, default: `gemma3:4b`
    pub ollama_model: String,
    /// The Antigravity window title to look for when backend == Antigravity.
    /// Env: `BRAIN_WINDOW`, default: `brain`
    pub brain_window_name: String,
    /// Directory where the brain writes screenshot inputs and reads outputs.
    /// Always: `~/.antigravity/bridge/brain/work`
    pub work_dir: PathBuf,
    /// Maximum seconds to wait for the brain window to produce output.
    /// Env: `BRAIN_TIMEOUT`, default: `60`
    pub output_timeout_secs: u64,
    /// Unique ID for the current execution session, used to group work directories.
    pub session_id: String,
}

impl BrainConfig {
    /// Load configuration from environment variables with sensible defaults.
    pub fn from_env() -> Self {
        let backend = match std::env::var("BRAIN_BACKEND")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "ollama" => BrainBackend::Ollama,
            _ => BrainBackend::Antigravity,
        };

        let ollama_model =
            std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| "gemma3:4b".to_string());

        let brain_window_name =
            std::env::var("BRAIN_WINDOW").unwrap_or_else(|_| "brain".to_string());

        let work_dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".antigravity/bridge/brain/work");

        let output_timeout_secs = std::env::var("BRAIN_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60);

        let session_id = format!("session_{}", chrono::Local::now().format("%Y%m%d_%H%M%S"));

        Self {
            backend,
            ollama_model,
            brain_window_name,
            work_dir,
            output_timeout_secs,
            session_id,
        }
    }

    /// Human-readable label for the active backend (used in logs and API responses).
    pub fn source_label(&self) -> &'static str {
        match self.backend {
            BrainBackend::Ollama => "brain_ollama",
            BrainBackend::Antigravity => "brain_antigravity",
        }
    }
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self::from_env()
    }
}
