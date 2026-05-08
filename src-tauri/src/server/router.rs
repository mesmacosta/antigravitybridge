use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, HeaderValue, Method},
    response::{Html, IntoResponse},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::SharedState;
use crate::server::auth;
use crate::server::ws;

/// Global registration attempt counter for rate limiting (SEC-3)
static REGISTER_ATTEMPTS: AtomicU32 = AtomicU32::new(0);
const MAX_REGISTER_ATTEMPTS: u32 = 10;

/// Build a CORS layer restricted to known origins.
///
/// Defaults: `http://localhost:8090`, `http://127.0.0.1:8090`
/// If `~/.antigravity/bridge/config.json` has a `tunnel_hostname`, that origin is added automatically.
/// Additional origins can be added via the `AG_CORS_ORIGINS` environment variable
/// (comma-separated list of URLs, e.g. `AG_CORS_ORIGINS=https://example.com,https://other.com`).
fn build_cors_layer() -> CorsLayer {
    let mut origins: Vec<HeaderValue> = vec![
        "http://localhost:8090".parse().unwrap(),
        "http://127.0.0.1:8090".parse().unwrap(),
    ];

    // Dynamically add the configured tunnel hostname
    let bridge_config = crate::load_bridge_config();
    if let Some(ref hostname) = bridge_config.tunnel_hostname {
        if !hostname.is_empty() {
            let origin = format!("https://{}", hostname);
            if let Ok(val) = origin.parse::<HeaderValue>() {
                tracing::info!("🔒 CORS: adding tunnel origin {}", origin);
                origins.push(val);
            }
        }
    }

    if let Ok(extra) = std::env::var("AG_CORS_ORIGINS") {
        for origin in extra.split(',') {
            let trimmed = origin.trim();
            if let Ok(val) = trimmed.parse::<HeaderValue>() {
                origins.push(val);
            } else {
                tracing::warn!("Ignoring invalid CORS origin: {}", trimmed);
            }
        }
    }

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers(tower_http::cors::Any)
        .allow_credentials(false)
}

// ── Request / Response types ──────────────────────────────────────

#[derive(Deserialize)]
pub struct DeviceRegistration {
    /// Base64url-encoded ECDSA P-256 public key (uncompressed SEC1).
    pub public_key: String,
    /// The one-time pairing token displayed as QR code.
    pub pairing_token: String,
}

#[derive(Serialize)]
pub struct RegistrationResponse {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct StatusResponse {
    pub version: String,
    pub device_paired: bool,
    pub active_port: Option<u16>,
    pub instance_count: usize,
}

/// A server that has bound its TCP listener but is not yet serving requests.
/// This allows the caller to ensure the port is ready before starting a tunnel.
pub struct BoundServer {
    listener: tokio::net::TcpListener,
    app: Router,
}

impl BoundServer {
    /// Start accepting and handling HTTP requests. This blocks until shutdown.
    pub async fn serve(self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        axum::serve(self.listener, self.app).await?;
        Ok(())
    }
}

/// Bind the HTTP server to the given port and return a [`BoundServer`].
/// The port is immediately ready for connections, but requests are not
/// processed until [`BoundServer::serve`] is called.
pub async fn bind(
    port: u16,
    state: SharedState,
) -> Result<BoundServer, Box<dyn std::error::Error + Send + Sync>> {
    let app = Router::new()
        // PWA frontend — served as inline HTML
        .route("/", get(serve_pwa))
        // Apple Touch Icon
        .route("/icon-180.png", get(serve_icon))
        // Health / status endpoint
        .route("/status", get(status_handler))
        // One-time device registration
        .route("/register_device", post(register_device))
        // WebSocket endpoint for real-time command relay
        .route("/ws", get(ws::ws_handler))
        // Mission Control: serve pre-recorded audio clips
        .route("/audio/{filename}", get(serve_audio))
        .layer(build_cors_layer())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr: SocketAddr = format!("127.0.0.1:{}", port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("✅ Server listening on {}", addr);

    // Warm up Ollama model in background (only when using Ollama backend)
    {
        let brain_config = crate::server::brain_config::BrainConfig::from_env();
        if brain_config.backend == crate::server::brain_config::BrainBackend::Ollama {
            let model = brain_config.ollama_model.clone();
            tokio::spawn(async move {
                tracing::info!("🔥 Warming up Ollama model: {}", model);
                let client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .unwrap_or_default();
                match client
                    .post("http://127.0.0.1:11434/api/generate")
                    .json(&serde_json::json!({
                        "model": model,
                        "prompt": "hi",
                        "stream": false,
                        "keep_alive": "30m",
                        "options": { "num_predict": 1 }
                    }))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        tracing::info!("🔥 Model warm-up complete — ready for fast inference");
                    }
                    Ok(resp) => {
                        tracing::warn!("🔥 Model warm-up got HTTP {}", resp.status());
                    }
                    Err(e) => {
                        let err = format!("{}", e);
                        if err.contains("Connection refused") {
                            tracing::info!("🔥 Ollama not running — warm-up skipped (will auto-start on first request)");
                        } else {
                            tracing::warn!("🔥 Model warm-up failed: {}", e);
                        }
                    }
                }
            });
        } else {
            tracing::info!("🧠 Brain backend is Antigravity — Ollama warm-up skipped");
        }
    }

    Ok(BoundServer { listener, app })
}

// ── Handlers ──────────────────────────────────────────────────────

async fn serve_pwa() -> impl IntoResponse {
    // SEC-11: Add Content-Security-Policy header
    (
        [
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' wss: ws:",
            ),
            (
                axum::http::header::CACHE_CONTROL,
                "no-store, no-cache, must-revalidate, proxy-revalidate",
            ),
        ],
        Html(load_frontend_html()),
    )
}

/// Load frontend HTML from disk (dev) or fallback to embedded (release).
/// This allows editing frontend/index.html without rebuilding the Rust binary.
fn load_frontend_html() -> String {
    // Try to find the file relative to the executable, then relative to CWD
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("../../../frontend/index.html"))),
        Some(std::path::PathBuf::from("frontend/index.html")),
        Some(std::path::PathBuf::from("../frontend/index.html")),
    ];

    for candidate in candidates.iter().flatten() {
        if let Ok(content) = std::fs::read_to_string(candidate) {
            tracing::debug!("📄 Serving frontend from disk: {}", candidate.display());
            return content;
        }
    }

    // Fallback: use the version embedded at compile time
    tracing::debug!("📄 Serving embedded frontend (no disk file found)");
    include_str!("../../../frontend/index.html").to_string()
}

async fn serve_icon() -> impl IntoResponse {
    let icon_bytes: &'static [u8] = include_bytes!("../../../frontend/icon-180.png");
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/png"),
            // Fix #13: Cache the icon for 1 day to avoid re-downloading on every page load
            (
                axum::http::header::CACHE_CONTROL,
                "public, max-age=86400, immutable",
            ),
        ],
        icon_bytes,
    )
}

async fn status_handler(State(state): State<SharedState>) -> Json<StatusResponse> {
    let st = state.read().await;
    // SEC-2: Only expose minimal information — hide internal ports from unauthenticated callers
    Json(StatusResponse {
        version: env!("CARGO_PKG_VERSION").to_string(),
        device_paired: st.device_paired,
        active_port: None, // stripped for security
        instance_count: 0, // stripped for security
    })
}

async fn register_device(
    State(state): State<SharedState>,
    Json(payload): Json<DeviceRegistration>,
) -> impl IntoResponse {
    // SEC-3: Rate limit registration attempts
    let attempts = REGISTER_ATTEMPTS.fetch_add(1, Ordering::Relaxed);
    if attempts >= MAX_REGISTER_ATTEMPTS {
        tracing::warn!(
            "Registration endpoint disabled after {} failed attempts",
            attempts
        );
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(RegistrationResponse {
                status: "rejected".into(),
                error: Some("Too many registration attempts. Restart the bridge.".into()),
            }),
        );
    }

    let mut st = state.write().await;

    // Reject if already paired
    if st.device_paired {
        return (
            StatusCode::CONFLICT,
            Json(RegistrationResponse {
                status: "rejected".into(),
                error: Some("A device is already paired. Restart the bridge to re-pair.".into()),
            }),
        );
    }

    // Validate one-time pairing token
    let secret_valid = match &st.pairing_secret {
        Some(secret) => auth::validate_pairing_token(secret, &payload.pairing_token),
        None => false,
    };

    if !secret_valid {
        return (
            StatusCode::UNAUTHORIZED,
            Json(RegistrationResponse {
                status: "rejected".into(),
                error: Some("Invalid pairing token.".into()),
            }),
        );
    }

    // SEC-6: Validate the public key is a valid base64url-encoded SEC1 P-256 key
    let vk = {
        use base64::Engine as _;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use p256::ecdsa::VerifyingKey;

        let pk_bytes = match URL_SAFE_NO_PAD.decode(&payload.public_key) {
            Ok(b) => b,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(RegistrationResponse {
                        status: "rejected".into(),
                        error: Some("Public key is not valid base64url.".into()),
                    }),
                );
            }
        };
        match VerifyingKey::from_sec1_bytes(&pk_bytes) {
            Ok(k) => k,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(RegistrationResponse {
                        status: "rejected".into(),
                        error: Some("Public key is not a valid P-256 SEC1 key.".into()),
                    }),
                );
            }
        }
    };

    // Store public key and mark as paired
    st.authorized_public_key = Some(payload.public_key.clone());
    st.authorized_verifying_key = Some(vk);
    st.device_paired = true;
    // Consume the pairing secret — it can never be reused
    st.pairing_secret = None;

    if let Err(e) = crate::server::persistence::save_pairing(&crate::server::persistence::SavedPairing {
        public_key: payload.public_key.clone(),
        paired_at: chrono::Utc::now(),
    }) {
        tracing::warn!("Failed to persist pairing: {:?}", e);
    }

    tracing::info!("🔐 Device paired successfully. Public key registered.");

    (
        StatusCode::OK,
        Json(RegistrationResponse {
            status: "paired".into(),
            error: None,
        }),
    )
}

// ── Mission Control Handlers ──────────────────────────────────────


/// Auto-start Ollama if it's not running.
/// Spawns `ollama serve` as a background process — it will stay alive after the bridge exits.

async fn serve_audio(
    axum::extract::Path(filename): axum::extract::Path<String>,
) -> impl IntoResponse {
    // Sanitize filename to prevent path traversal
    let safe_name = filename
        .replace("..", "")
        .replace(['/', '\\'], "");

    // Look for the audio file in frontend/audio/
    let audio_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("audio")
        .join(&safe_name);

    match tokio::fs::read(&audio_path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "audio/mpeg"),
                (axum::http::header::CACHE_CONTROL, "public, max-age=604800, immutable"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Audio clip not found").into_response(),
    }
}
