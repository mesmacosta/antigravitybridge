use serde::{Deserialize, Serialize};

/// Represents a discovered Antigravity IDE instance (a single window/page target).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdeInstance {
    pub port: u16,
    /// CDP target ID — unique identifier for a page within a single debug port.
    pub target_id: String,
    pub ws_debugger_url: String,
    pub title: String,
}

/// The global application state shared across all handlers.
/// Note: `Default` works here because all fields are `Option` or `Vec`, which default
/// to `None` and `[]`. If a non-optional field is added, implement `Default` manually.
#[derive(Debug)]
#[derive(Default)]
pub struct AppState {
    /// ECDSA public key (Base64-encoded, P-256) registered during pairing.
    /// Only the device holding the matching private key can issue commands.
    pub authorized_public_key: Option<String>,

    /// Cached ECDSA VerifyingKey for fast signature verification
    pub authorized_verifying_key: Option<p256::ecdsa::VerifyingKey>,

    /// Cache of recently verified signatures (signature, timestamp_millis) to prevent replay attacks.
    pub used_signatures: std::collections::VecDeque<(String, u64)>,

    /// One-time pairing secret displayed as QR code. Consumed on first registration.
    pub pairing_secret: Option<String>,

    /// Whether a device has been successfully paired.
    pub device_paired: bool,

    /// Currently active IDE debug port.
    pub active_ide_port: Option<u16>,

    /// The target ID of the currently connected active IDE instance.
    pub active_target_id: Option<String>,

    /// The active IDE controller abstraction (e.g. CdpController).
    pub active_controller: Option<std::sync::Arc<dyn crate::ide::controller::IdeController>>,

    /// Whether screencasting is actively requested by the frontend.
    pub is_screencasting: bool,

    /// Monotonic counter incremented on every controller switch.
    /// Spawned streaming tasks compare this to detect staleness and stop.
    pub streaming_generation: u64,

    /// All discovered IDE instances on the local machine.
    pub ide_instances: Vec<IdeInstance>,

    /// The active publicly accessible Cloudflared tunnel URL.
    pub tunnel_url: Option<String>,

    /// The brain configuration (loaded once at startup from env vars).
    pub brain_config: crate::server::brain_config::BrainConfig,

    /// CDP controller for the brain window (separate from the active IDE).
    /// Only populated when `brain_config.backend == Antigravity`.
    pub brain_controller: Option<std::sync::Arc<dyn crate::ide::controller::IdeController>>,
}

