mod ide;
mod ide_launcher;
mod network;
mod server;

use std::sync::Arc;
use tokio::sync::RwLock;
use tracing_subscriber::EnvFilter;

use server::state::AppState;

pub type SharedState = Arc<RwLock<AppState>>;

/// User-facing bridge configuration loaded from `~/.antigravity/bridge/config.json`.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct BridgeConfig {
    /// Custom tunnel hostname (e.g. "bridge.yourdomain.com").
    /// When set, the bridge starts a Named Cloudflare Tunnel for this hostname.
    /// When absent, falls back to an auto-generated ephemeral Quick Tunnel.
    #[serde(default)]
    pub tunnel_hostname: Option<String>,
}

/// Load bridge config from `~/.antigravity/bridge/config.json`.
/// Returns the default config if the file is missing or malformed.
fn load_bridge_config() -> BridgeConfig {
    let path = dirs::home_dir()
        .unwrap_or_default()
        .join(".antigravity/bridge/config.json");
    match std::fs::read_to_string(&path) {
        Ok(contents) => match serde_json::from_str::<BridgeConfig>(&contents) {
            Ok(config) => {
                tracing::info!("📄 Loaded bridge config from {:?}: {:?}", path, config);
                config
            }
            Err(e) => {
                tracing::warn!("⚠️  Failed to parse {:?}: {}. Using defaults.", path, e);
                BridgeConfig::default()
            }
        },
        Err(_) => {
            tracing::debug!("No config.json found at {:?} — using defaults", path);
            BridgeConfig::default()
        }
    }
}

use serde::Serialize;
use tauri::{
    Emitter, Manager,
    tray::{MouseButton, MouseButtonState, TrayIconEvent},
};
use tauri_plugin_positioner::{Position, WindowExt as PosWindowExt};

/// Status payload emitted to the WebView for rendering.
#[derive(Clone, Serialize)]
struct BridgeStatus {
    ide_running: bool,
    ide_debug_mode: bool,
    windows: Vec<WindowInfo>,
    mobile_connected: bool,
    paired_at: Option<String>,
    tunnel_url: Option<String>,
}

#[derive(Clone, Serialize)]
struct WindowInfo {
    title: String,
    target_id: String,
}

/// Tauri command: get current bridge status.
#[tauri::command]
async fn get_status(state: tauri::State<'_, SharedState>) -> Result<BridgeStatus, String> {
    let st = state.read().await;
    Ok(BridgeStatus {
        ide_running: ide_launcher::is_ide_running(),
        ide_debug_mode: ide_launcher::is_debug_mode_active(),
        windows: st
            .ide_instances
            .iter()
            .map(|i| WindowInfo {
                title: i.title.clone(),
                target_id: i.target_id.clone(),
            })
            .collect(),
        mobile_connected: st.device_paired,
        paired_at: None, // Will be populated from persistence
        tunnel_url: st.tunnel_url.clone(), // Set dynamically from state
    })
}

/// Tauri command: re-scan for IDE instances.
#[tauri::command]
async fn rescan_instances(state: tauri::State<'_, SharedState>) -> Result<usize, String> {
    let discovered = network::scanner::scan_debug_ports().await;
    let count = discovered.len();
    {
        let mut st = state.write().await;
        st.ide_instances = discovered;
    }
    Ok(count)
}

/// Tauri command: unpair the mobile device and generate a fresh pairing secret.
#[tauri::command]
async fn unpair_device(state: tauri::State<'_, SharedState>) -> Result<(), String> {
    let mut st = state.write().await;
    st.authorized_public_key = None;
    st.authorized_verifying_key = None;
    st.device_paired = false;
    // Generate a fresh pairing secret so the QR code is immediately available
    let new_secret = network::tunnel::generate_pairing_secret();
    st.pairing_secret = Some(new_secret);
    let _ = server::persistence::clear_pairing();
    Ok(())
}

/// Tauri command: get the pairing URL for QR code display.
/// Returns Some(url) if not paired and tunnel is available, None otherwise.
#[tauri::command]
async fn get_pairing_url(state: tauri::State<'_, SharedState>) -> Result<Option<String>, String> {
    let st = state.read().await;
    if st.device_paired {
        return Ok(None);
    }
    match (&st.tunnel_url, &st.pairing_secret) {
        (Some(tunnel_url), Some(secret)) => {
            Ok(Some(format!("{}#token={}", tunnel_url, secret)))
        }
        _ => Ok(None),
    }
}

/// Tauri command: hard exit the application from the tray.
#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

/// Tauri command: open the debug log file.
#[tauri::command]
fn open_logs() {
    let log_path = dirs::home_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(".antigravity/bridge")
        .join("app.log");
        
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(log_path).spawn();
    
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(log_path).spawn();
    
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/c", "start", "", log_path.to_str().unwrap_or("")]).spawn();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_shell::init())
        .invoke_handler(tauri::generate_handler![
            get_status,
            rescan_instances,
            unpair_device,
            get_pairing_url,
            quit_app,
            open_logs,
        ])
        .setup(|app| {
            // Hide from Dock — menu bar only
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            // Use the tray icon defined in tauri.conf.json to avoid duplicates
            if let Some(tray) = app.tray_by_id("main") {
                tray.on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = PosWindowExt::move_window(&win, Position::TopRight);
                            if win.is_visible().unwrap_or(false) {
                                let _ = win.hide();
                            } else {
                                let _ = win.show();
                                let _ = win.set_focus();
                                
                                // Instantly hydrate UI with fresh state
                                let app_clone = app.clone();
                                let state_clone = app.state::<SharedState>().inner().clone();
                                tauri::async_runtime::spawn(async move {
                                    emit_status(&app_clone, &state_clone).await;
                                });
                            }
                        }
                    }
                });
            }

            // Hide popover when it loses focus (feels native)
            if let Some(win) = app.get_webview_window("main") {
                let win_clone = win.clone();
                win.on_window_event(move |event| {
                    if let tauri::WindowEvent::Focused(false) = event {
                        let _ = win_clone.hide();
                    }
                });
            } else {
                tracing::warn!("Failed to get 'main' webview window during setup. Check asset routing (e.g. index.html).");
            }


            // ── Start Bridge Backend in Background ──
            let state: SharedState = Arc::new(RwLock::new(AppState::default()));
            app.manage(state.clone());

            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = start_bridge(state, app_handle).await {
                    tracing::error!("Bridge startup failed: {:?}", e);
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Antigravity Bridge");
}

/// The core bridge startup logic — runs on a background tokio task.
async fn start_bridge(
    state: SharedState,
    app_handle: tauri::AppHandle,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // ── Logging ──
    let log_dir = dirs::home_dir().unwrap_or_default().join(".antigravity/bridge");
    std::fs::create_dir_all(&log_dir).ok();
    
    let file_appender = tracing_appender::rolling::never(&log_dir, "app.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);

    // Keep the guard alive for the entire process lifetime so log writes
    // are flushed correctly. Box::leak is preferred over std::mem::forget
    // because it preserves the guard's Drop implementation for process exit.
    Box::leak(Box::new(_guard));

    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    let _ = tracing_subscriber::registry()
        .with(
            EnvFilter::from_default_env()
                .add_directive("antigravity_bridge=debug".parse()?)
        )
        .with(tracing_subscriber::fmt::layer())
        .with(tracing_subscriber::fmt::layer().with_writer(non_blocking).with_ansi(false))
        .try_init();

    tracing::info!("🚀 Starting Antigravity Bridge...");

    // ── Step 1: Ensure IDE is running in debug mode ──
    if let Err(e) = ide_launcher::ensure_ide_debug_mode().await {
        tracing::warn!("IDE auto-launch failed: {:?}", e);
    }

    // ── Step 2: Scan for IDE instances ──
    let discovered = network::scanner::scan_debug_ports().await;
    {
        let mut st = state.write().await;
        st.ide_instances = discovered;
        
        // Auto-select the first instance that is NOT the brain window
        let brain_name = st.brain_config.brain_window_name.to_lowercase();
        let target = st.ide_instances.iter()
            .find(|i| !i.title.to_lowercase().contains(&brain_name))
            .or_else(|| st.ide_instances.first())
            .cloned();
            
        if let Some(instance) = target {
            st.active_ide_port = Some(instance.port);
            st.active_target_id = Some(instance.target_id.clone());
            tracing::info!("Auto-selected IDE instance on port {} (target: {})", instance.port, instance.title);
        }
    }

    // ── Step 3: Auto-connect CDP to active instance ──
    {
        let target_id = {
            let st = state.read().await;
            let brain_name = st.brain_config.brain_window_name.to_lowercase();
            st.ide_instances.iter()
                .find(|i| !i.title.to_lowercase().contains(&brain_name))
                .or_else(|| st.ide_instances.first())
                .map(|i| i.target_id.clone())
        };
        let port = state.read().await.active_ide_port;
        if let (Some(port), Some(target_id)) = (port, target_id) {
            match ide::cdp::CdpController::connect_to_target(port, Some(&target_id)).await {
                Ok(ctrl) => {
                    let mut st = state.write().await;
                    st.active_controller = Some(Arc::new(ctrl));
                    tracing::info!("Auto-connected CDP controller to port {} (target: {})", port, target_id);
                }
                Err(e) => {
                    tracing::warn!("Auto-connect to port {} failed: {:?}", port, e);
                }
            }
        }
    }

    // ── Step 4: Initialize Bridge Brain ──
    {
        let config = state.read().await.brain_config.clone();
        tracing::info!("🧠 Brain backend: {:?}", config.backend);

        // Create work directory
        if let Err(e) = std::fs::create_dir_all(&config.work_dir) {
            tracing::warn!("Failed to create brain work directory: {:?}", e);
        }

        if config.backend == server::brain_config::BrainBackend::Antigravity {
            // Look for the brain window among discovered IDE instances
            let brain_instance = {
                let st = state.read().await;
                st.ide_instances.iter().find(|i| {
                    i.title.to_lowercase().contains(&config.brain_window_name.to_lowercase())
                }).cloned()
            };

            match brain_instance {
                Some(instance) => {
                    tracing::info!("🧠 Found brain window: '{}' on port {} (target: {})", 
                        instance.title, instance.port, instance.target_id);
                    
                    match ide::cdp::CdpController::connect_to_target(instance.port, Some(&instance.target_id)).await {
                        Ok(ctrl) => {
                            let mut st = state.write().await;
                            st.brain_controller = Some(Arc::new(ctrl));
                            tracing::info!("🧠 Bridge Brain controller connected to '{}'", config.brain_window_name);
                        }
                        Err(e) => {
                            tracing::error!("❌ Failed to connect Brain controller to '{}': {:?}", config.brain_window_name, e);
                        }
                    }
                }
                None => {
                    tracing::error!(
                        "❌ BRAIN_BACKEND=antigravity but no '{}' window found. \
                        Deep thinking will be unavailable. Open an Antigravity window \
                        named '{}' and restart.",
                        config.brain_window_name, config.brain_window_name
                    );
                }
            }
        }
    }

    // ── Step 5: Load persistence ──
    if let Some(saved) = server::persistence::load_pairing() {
        let vk_opt = {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(&saved.public_key)
                .ok()
                .and_then(|bytes| p256::ecdsa::VerifyingKey::from_sec1_bytes(&bytes).ok())
        };

        let mut st = state.write().await;
        st.authorized_public_key = Some(saved.public_key);
        st.authorized_verifying_key = vk_opt;
        st.device_paired = true;
        st.pairing_secret = None;
        tracing::info!("🔐 Loaded saved pairing from disk");
    }

    let needs_pairing = !state.read().await.device_paired;
    let mut pairing_secret_opt = None;

    if needs_pairing {
        let pairing_secret = network::tunnel::generate_pairing_secret();
        {
            let mut st = state.write().await;
            st.pairing_secret = Some(pairing_secret.clone());
        }
        pairing_secret_opt = Some(pairing_secret);
    }

    // ── Step 6: Start HTTP server ──
    let local_port: u16 = 8090;
    tracing::info!("🌐 Starting Axum server on port {}...", local_port);
    let bound = server::router::bind(local_port, state.clone()).await?;
    tokio::spawn(async move {
        if let Err(e) = bound.serve().await {
            tracing::error!("Axum server error: {}", e);
        }
    });

    // ── Step 7: Start Cloudflare Tunnel ──
    // Priority: AG_TUNNEL_HOSTNAME env var → config.json → cloudflared config.yml → ephemeral
    let bridge_config = load_bridge_config();
    let resolved_hostname = if let Ok(hostname) = std::env::var("AG_TUNNEL_HOSTNAME") {
        tracing::info!("☁️  Using tunnel hostname from AG_TUNNEL_HOSTNAME env var: {}", hostname);
        Some(hostname)
    } else if let Some(ref hostname) = bridge_config.tunnel_hostname {
        if !hostname.is_empty() {
            tracing::info!("☁️  Using tunnel hostname from config.json: {}", hostname);
            Some(hostname.clone())
        } else {
            None
        }
    } else {
        // Legacy: check cloudflared config.yml
        detect_tunnel_hostname()
    };

    let (base_url, _port) = if let Some(hostname) = resolved_hostname {
        network::tunnel::start_named_tunnel(&hostname, local_port).await?
    } else {
        network::tunnel::start_ephemeral_tunnel(local_port).await?
    };

    // Save tunnel URL to state so the UI and `/status` can read it persistently
    {
        let mut st = state.write().await;
        st.tunnel_url = Some(base_url.clone());
    }

    if let Some(secret) = pairing_secret_opt {
        let pairing_url = format!("{}#token={}", base_url, secret);
        tracing::info!("📱 Pairing URL: {}", pairing_url);
        network::tunnel::display_qr_code(&pairing_url);
    } else {
        tracing::info!("📱 Bridge authenticated. Open the PWA on your phone.");
    }

    // ── Step 8: Verify tunnel ──
    network::tunnel::verify_tunnel(local_port, &base_url).await;

    // ── Step 9: Emit initial status to popover ──
    emit_status(&app_handle, &state).await;

    // ── Step 10: Periodic status emitter (every 5s) ──
    let state_clone = state.clone();
    let app_clone = app_handle.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
            
            // Auto-recovery: if we have no active controller (or missing brain controller), try to connect
            let (has_active, has_brain, backend) = {
                let st = state_clone.read().await;
                (
                    st.active_controller.is_some(),
                    st.brain_controller.is_some(),
                    st.brain_config.backend.clone(),
                )
            };
            
            if !has_active || (backend == server::brain_config::BrainBackend::Antigravity && !has_brain) {
                let discovered = network::scanner::scan_debug_ports().await;
                if !discovered.is_empty() {
                    let mut st = state_clone.write().await;
                    st.ide_instances = discovered;
                    
                    let brain_name = st.brain_config.brain_window_name.to_lowercase();
                    
                    if !has_active {
                        let target = st.ide_instances.iter()
                            .find(|i| !i.title.to_lowercase().contains(&brain_name))
                            .or_else(|| st.ide_instances.first())
                            .cloned();
                            
                        if let Some(instance) = target {
                            st.active_ide_port = Some(instance.port);
                            st.active_target_id = Some(instance.target_id.clone());
                            if let Ok(ctrl) = ide::cdp::CdpController::connect_to_target(instance.port, Some(&instance.target_id)).await {
                                st.active_controller = Some(std::sync::Arc::new(ctrl));
                                tracing::info!("🔄 Auto-recovered connection to active IDE target {}", instance.target_id);
                            }
                        }
                    }
                    
                    if backend == server::brain_config::BrainBackend::Antigravity && !has_brain
                        && let Some(brain_instance) = st.ide_instances.iter().find(|i| i.title.to_lowercase().contains(&brain_name)).cloned()
                            && let Ok(ctrl) = ide::cdp::CdpController::connect_to_target(brain_instance.port, Some(&brain_instance.target_id)).await {
                                st.brain_controller = Some(std::sync::Arc::new(ctrl));
                                tracing::info!("🧠 Auto-recovered connection to Bridge Brain target {}", brain_instance.target_id);
                            }
                }
            }

            emit_status(&app_clone, &state_clone).await;
        }
    });

    tracing::info!("✅ Antigravity Bridge fully operational");
    Ok(())
}

/// Emit current bridge status to the Tauri WebView.
async fn emit_status(app: &tauri::AppHandle, state: &SharedState) {
    let st = state.read().await;
    let status = BridgeStatus {
        ide_running: ide_launcher::is_ide_running(),
        ide_debug_mode: ide_launcher::is_debug_mode_active(),
        windows: st
            .ide_instances
            .iter()
            .map(|w| WindowInfo {
                title: w.title.clone(),
                target_id: w.target_id.clone(),
            })
            .collect(),
        mobile_connected: st.device_paired,
        paired_at: None,
        tunnel_url: st.tunnel_url.clone(),
    };
    let _ = app.emit("bridge-status", status);
}

/// Try to detect the tunnel hostname from ~/.cloudflared/config.yml.
fn detect_tunnel_hostname() -> Option<String> {
    let config_path = dirs::home_dir()?.join(".cloudflared/config.yml");
    let contents = std::fs::read_to_string(config_path).ok()?;
    // Simple YAML parsing — look for "hostname:" line
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("- hostname:") || trimmed.starts_with("hostname:") {
            let hostname = trimmed
                .split(':')
                .nth(1)?
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !hostname.is_empty() {
                return Some(hostname.to_string());
            }
        }
    }
    None
}
