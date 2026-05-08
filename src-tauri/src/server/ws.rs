use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};

use crate::SharedState;
use crate::server::auth;

/// Incoming message types from the mobile device.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum MobileCommand {
    /// Submit a prompt to the IDE agent.
    #[serde(rename = "submit_prompt")]
    SubmitPrompt {
        text: String,
        timestamp: String,
        signature: String,
    },
    /// Click trigger (e.g. Accept, Stop Generation).
    #[serde(rename = "click_action")]
    ClickAction {
        action: String,
        timestamp: String,
        signature: String,
    },
    /// Switch to a different IDE instance (identified by CDP target ID).
    #[serde(rename = "switch_instance")]
    SwitchInstance {
        target_id: String,
        timestamp: String,
        signature: String,
    },
    /// Request current IDE state snapshot.
    #[serde(rename = "get_snapshot")]
    GetSnapshot {
        timestamp: String,
        signature: String,
    },
    /// Request full IDE screenshot.
    #[serde(rename = "take_screenshot")]
    TakeScreenshot {
        timestamp: String,
        signature: String,
    },
    /// Toggle screencast streaming
    #[serde(rename = "set_screencast_state")]
    SetScreencastState {
        active: bool,
        timestamp: String,
        signature: String,
    },
    /// Remote touch input on screencast image
    #[serde(rename = "touch_input")]
    TouchInput {
        x: String,
        y: String,
        action: String,
        timestamp: String,
        signature: String,
    },
    /// Log state for debugging
    #[serde(rename = "debug_log_state")]
    DebugLogState {
        snapshot_text: String,
        evaluation: String,
        timestamp: String,
        signature: String,
    },
    /// Insert an image from mobile
    #[serde(rename = "insert_image")]
    InsertImage {
        base64: String,
        timestamp: String,
        signature: String,
    },
    /// Initial authentication command
    #[serde(rename = "authenticate")]
    Authenticate {
        timestamp: String,
        signature: String,
    },
    /// Request deep summary (Vision)
    #[serde(rename = "summarize_deep")]
    SummarizeDeep {
        tokens: String,
        screenshot: String,
        timestamp: String,
        signature: String,
    },
}

impl MobileCommand {
    pub fn signature(&self) -> &str {
        match self {
            MobileCommand::SubmitPrompt { signature, .. } => signature,
            MobileCommand::ClickAction { signature, .. } => signature,
            MobileCommand::SwitchInstance { signature, .. } => signature,
            MobileCommand::GetSnapshot { signature, .. } => signature,
            MobileCommand::TakeScreenshot { signature, .. } => signature,
            MobileCommand::SetScreencastState { signature, .. } => signature,
            MobileCommand::TouchInput { signature, .. } => signature,
            MobileCommand::DebugLogState { signature, .. } => signature,
            MobileCommand::InsertImage { signature, .. } => signature,
            MobileCommand::Authenticate { signature, .. } => signature,
            MobileCommand::SummarizeDeep { signature, .. } => signature,
        }
    }
}

/// Outgoing message types back to the mobile device.
#[derive(Debug, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum ServerEvent {
    /// Streamed AI token update.
    #[serde(rename = "token_update")]
    TokenUpdate { content: String },
    /// Full chat snapshot.
    #[serde(rename = "snapshot")]
    Snapshot { html: String },
    /// Image screenshot.
    #[serde(rename = "screenshot")]
    Screenshot { base64: String },
    /// Screencast video frame inside streaming
    #[serde(rename = "screencast_frame")]
    ScreencastFrame { base64: String },
    /// List of available IDE instances.
    #[serde(rename = "instances")]
    Instances {
        list: Vec<crate::server::state::IdeInstance>,
        active_id: Option<String>,
    },
    /// Response to deep summary request.
    #[serde(rename = "summarize_deep_response")]
    SummarizeDeepResponse {
        summary: String,
        short_summary: String,
        source: String,
        companion_state: Option<String>,
    },
    /// Error message.
    #[serde(rename = "error")]
    Error { message: String },
    /// Acknowledgement.
    #[serde(rename = "ack")]
    Ack { command: String },
}

/// Handler for WebSocket upgrade requests.
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<SharedState>,
) -> impl IntoResponse {
    // Fix #6: Reject the WS upgrade entirely if no device is paired.
    // This prevents unauthenticated clients from receiving instance lists.
    let is_paired = {
        let st = state.read().await;
        st.device_paired
    };
    if !is_paired {
        // Return 403 instead of upgrading
        return axum::http::Response::builder()
            .status(axum::http::StatusCode::FORBIDDEN)
            .body(axum::body::Body::from("No device paired"))
            .unwrap()
            .into_response();
    }
    // Increase WS limits to support image upload payloads (base64 images can be 100-300KB).
    // Axum's default is 64KB which would silently drop the connection.
    ws.max_message_size(4 * 1024 * 1024) // 4 MB
        .max_frame_size(4 * 1024 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, state))
        .into_response()
}

/// Core WebSocket handler: split into TX/RX, verify every command.
async fn handle_socket(socket: WebSocket, state: SharedState) {
    let (mut sender, mut receiver) = socket.split();

    // Separate channels: tokens (DOM mutations) and screencast frames
    let (token_tx, mut token_rx) = tokio::sync::mpsc::channel::<String>(100);
    let (screencast_tx, mut screencast_rx) = tokio::sync::mpsc::channel::<String>(2); // minimal buffer — drop old frames via backpressure
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<ServerEvent>(100);

    // DECOUPLE SENDING: Spawn a dedicated task to handle all outgoing WebSocket traffic.
    // This ensures that if the network is slow and `sender.send()` blocks, it won't 
    // freeze the main loop from receiving and validating new commands.
    let sender_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(content) = token_rx.recv() => {
                    let event = ServerEvent::TokenUpdate { content };
                    if let Ok(json) = serde_json::to_string(&event) {
                        if sender.send(Message::Text(json.into())).await.is_err() { break; }
                    }
                }
                Some(base64) = screencast_rx.recv() => {
                    let event = ServerEvent::ScreencastFrame { base64 };
                    if let Ok(json) = serde_json::to_string(&event) {
                        if sender.send(Message::Text(json.into())).await.is_err() { break; }
                    }
                }
                Some(event) = out_rx.recv() => {
                    if let Ok(json) = serde_json::to_string(&event) {
                        if sender.send(Message::Text(json.into())).await.is_err() { break; }
                    }
                }
                else => { break; }
            }
        }
    });

    let mut is_authenticated = false;

    // Main read loop
    while let Some(msg_opt) = receiver.next().await {
        let Ok(Message::Text(text)) = msg_opt else {
            continue;
        };

        let cmd: MobileCommand = match serde_json::from_str(&text) {
            Ok(c) => c,
            Err(e) => {
                // SEC-10: Don't leak internal type names from serde errors
                tracing::warn!("Invalid WS command: {}", e);
                let err = ServerEvent::Error {
                    message: "Invalid command format.".into(),
                };
                let _ = out_tx.try_send(err);
                continue;
            }
        };

        // Verify cryptographic signature and prevent replay attacks.
        let signature = cmd.signature().to_string();
        let is_verified = {
            let mut st = state.write().await;

            // 1. Check Replay Cache
            let mut is_replay = false;
            for (sig, _) in st.used_signatures.iter() {
                if sig == &signature {
                    is_replay = true;
                    break;
                }
            }

            if is_replay {
                tracing::warn!("Replay attack detected! Signature already used.");
                false
            } else {
                // 2. Clean up old signatures (> 30 seconds)
                let now_millis = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                while let Some((_, ts)) = st.used_signatures.front() {
                    if now_millis > *ts && (now_millis - ts) > 30_000 {
                        st.used_signatures.pop_front();
                    } else {
                        break;
                    }
                }

                // 3. Cryptographic Verification
                let valid = match &st.authorized_verifying_key {
                    Some(vk) => verify_command(&cmd, vk),
                    None => {
                        tracing::warn!("No device paired or verifying key missing — rejecting command");
                        false
                    }
                };

                if valid {
                    st.used_signatures.push_back((signature, now_millis));
                }
                valid
            }
        };

        if !is_verified {
            let err = ServerEvent::Error {
                message: "Signature verification failed. Command rejected.".into(),
            };
            let _ = out_tx.try_send(err);
            continue;
        }

        // Handle authentication command separately to unlock stream
        if let MobileCommand::Authenticate { .. } = cmd {
            tracing::info!("🔐 WebSocket client authenticated successfully");
            is_authenticated = true;
            
            // Now that client is authenticated, send instances list
            {
                let st = state.read().await;
                let event = ServerEvent::Instances {
                    list: st.ide_instances.clone(),
                    active_id: st.active_target_id.clone(),
                };
                let _ = out_tx.try_send(event);
            }

            // And initialize streaming
            {
                let (ctrl, cur_gen) = {
                    let st = state.read().await;
                    (st.active_controller.clone(), st.streaming_generation)
                };
                if let Some(ctrl) = ctrl {
                    if let Err(e) = ctrl
                        .init_streaming(token_tx.clone(), screencast_tx.clone(), cur_gen, state.clone())
                        .await
                    {
                        tracing::warn!("Failed to init streaming after auth: {:?}", e);
                    } else {
                        tracing::info!("📡 Initialized streaming post-authentication");
                    }
                }
            }
            continue;
        }

        if !is_authenticated {
            let err = ServerEvent::Error {
                message: "Client not authenticated. Send Authenticate command first.".into(),
            };
            let _ = out_tx.try_send(err);
            continue;
        }

        // Dispatch verified command concurrently so we never block the main WS receive loop!
        let out_tx_clone = out_tx.clone();
        let state_clone = state.clone();
        let token_tx_clone = token_tx.clone();
        let screencast_tx_clone = screencast_tx.clone();
        
        tokio::spawn(async move {
            let response = dispatch_command(cmd, &state_clone, token_tx_clone, screencast_tx_clone).await;
            let _ = out_tx_clone.try_send(response);
        });
    }

    // Cleanup: abort sender task when receiver loop breaks
    sender_task.abort();

    // Cleanup: stop screencast on disconnect so Chromium doesn't burn CPU
    {
        let ctrl = {
            let st = state.read().await;
            st.active_controller.clone()
        };
        if let Some(ctrl) = ctrl
            && let Err(e) = ctrl.set_screencast(false).await
        {
            tracing::debug!(
                "Failed to stop screencast on WS close (may already be stopped): {:?}",
                e
            );
        }
    }

    tracing::info!("WebSocket connection closed, screencast stopped");
}

/// Extract signature fields from any command variant and verify.
fn verify_command(cmd: &MobileCommand, verifying_key: &p256::ecdsa::VerifyingKey) -> bool {
    let (payload, timestamp, signature) = match cmd {
        MobileCommand::SubmitPrompt {
            text,
            timestamp,
            signature,
        } => (
            text.as_bytes().to_vec(),
            timestamp.as_str(),
            signature.as_str(),
        ),
        MobileCommand::ClickAction {
            action,
            timestamp,
            signature,
        } => (
            action.as_bytes().to_vec(),
            timestamp.as_str(),
            signature.as_str(),
        ),
        MobileCommand::SwitchInstance {
            target_id,
            timestamp,
            signature,
        } => (
            target_id.as_bytes().to_vec(),
            timestamp.as_str(),
            signature.as_str(),
        ),
        MobileCommand::GetSnapshot {
            timestamp,
            signature,
        } => (
            b"get_snapshot".to_vec(),
            timestamp.as_str(),
            signature.as_str(),
        ),
        MobileCommand::TakeScreenshot {
            timestamp,
            signature,
        } => (
            b"take_screenshot".to_vec(),
            timestamp.as_str(),
            signature.as_str(),
        ),
        MobileCommand::SetScreencastState {
            active,
            timestamp,
            signature,
        } => {
            let mut payload = b"set_screencast_".to_vec();
            payload.extend(active.to_string().as_bytes());
            (payload, timestamp.as_str(), signature.as_str())
        }
        MobileCommand::TouchInput {
            x,
            y,
            action,
            timestamp,
            signature,
        } => {
            let payload = format!("touch_{}_{}_{}", action, x, y).into_bytes();
            (payload, timestamp.as_str(), signature.as_str())
        }
        MobileCommand::InsertImage {
            base64,
            timestamp,
            signature,
        } => {
            // Due to size, we just sign the command name and length
            let payload = format!("image_{}", base64.len()).into_bytes();
            (payload, timestamp.as_str(), signature.as_str())
        }
        MobileCommand::DebugLogState {
            timestamp,
            signature,
            ..
        } => {
            (b"debug_log".to_vec(), timestamp.as_str(), signature.as_str())
        }
        MobileCommand::Authenticate {
            timestamp,
            signature,
        } => {
            (b"authenticate".to_vec(), timestamp.as_str(), signature.as_str())
        }
        MobileCommand::SummarizeDeep {
            timestamp,
            signature,
            ..
        } => {
            (b"summarize_deep".to_vec(), timestamp.as_str(), signature.as_str())
        }
    };

    auth::verify_device_signature(verifying_key, &payload, timestamp, signature)
}

/// Execute a verified mobile command.
async fn dispatch_command(
    cmd: MobileCommand,
    state: &SharedState,
    token_tx: tokio::sync::mpsc::Sender<String>,
    screencast_tx: tokio::sync::mpsc::Sender<String>,
) -> ServerEvent {
    match cmd {
        MobileCommand::Authenticate { .. } => {
            // Already handled in handle_socket loop, but we provide an Ack if dispatched
            ServerEvent::Ack {
                command: "authenticate".into(),
            }
        }
        MobileCommand::SummarizeDeep { tokens, screenshot, .. } => {
            use std::sync::atomic::{AtomicBool, Ordering};
            static IN_FLIGHT: AtomicBool = AtomicBool::new(false);

            // Only allow one brain request at a time to avoid queue buildup
            if IN_FLIGHT.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                tracing::debug!("🔄 Brain: skipping — another deep thinking cycle already in-flight");
                return ServerEvent::Error {
                    message: "Brain is busy".into()
                };
            }

            // Ensure flag is reset on return
            struct InFlightGuard;
            impl Drop for InFlightGuard {
                fn drop(&mut self) {
                    IN_FLIGHT.store(false, Ordering::SeqCst);
                }
            }
            let _guard = InFlightGuard;

            let mut brain = crate::server::brain::Brain::new();
            brain.feed(&tokens);

            // Read config and controllers from state
            let (config, active_ctrl, brain_ctrl) = {
                let st = state.read().await;
                (
                    st.brain_config.clone(),
                    st.active_controller.clone(),
                    st.brain_controller.clone(),
                )
            };

            let source_label = config.source_label().to_string();

            match brain.think_deep(
                &config,
                &screenshot,
                active_ctrl.as_ref(),
                brain_ctrl.as_ref(),
            ).await {
                Ok((summary, short_summary, companion_state)) => {
                    tracing::info!("📝 Brain summary ({}): {}", source_label, &summary[..summary.len().min(80)]);
                    ServerEvent::SummarizeDeepResponse {
                        summary,
                        short_summary,
                        source: source_label,
                        companion_state,
                    }
                }
                Err(e) => {
                    let err_str = format!("{}", e);
                    if err_str.contains("error sending request") || err_str.contains("Connection refused") {
                        tracing::warn!("🔴 Brain: Ollama is not running — auto-starting...");
                        ensure_ollama_running().await;
                    } else if err_str.contains("timed out") || err_str.contains("deadline has elapsed") {
                        tracing::warn!("🔴 Brain: Request timed out. Backend may be loading or overloaded.");
                    } else if err_str.contains("non-200") || err_str.contains("status") {
                        tracing::warn!("🔴 Brain: Backend error. {}", err_str);
                    } else {
                        tracing::warn!("🔴 Brain deep thinking failed: {}", e);
                    }
                    ServerEvent::Error {
                        message: "Brain deep thinking failed".into()
                    }
                }
            }
        }
        MobileCommand::SubmitPrompt { text, .. } => {
            let log_text: String = text.chars().take(80).collect();
            tracing::info!("📝 Submitting prompt: {}", log_text);
            // Fix #3: Clone the Arc out of the lock, then drop the guard before awaiting.
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl {
                if let Err(e) = ctrl.insert_prompt(&text).await {
                    tracing::error!("Insert prompt failed: {:?}", e);
                }
                if let Err(e) = ctrl.trigger_submit().await {
                    tracing::error!("Trigger submit failed: {:?}", e);
                }
            } else {
                tracing::warn!("No active controller — prompt not sent");
            }
            ServerEvent::Ack {
                command: "submit_prompt".into(),
            }
        }

        MobileCommand::ClickAction { action, .. } => {
            tracing::info!("🖱️  Click action: {}", action);
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl
                && let Err(e) = ctrl.click_action(&action).await
            {
                tracing::error!("Click action failed: {:?}", e);
            }
            ServerEvent::Ack {
                command: format!("click_{}", action),
            }
        }
        MobileCommand::SwitchInstance { target_id, .. } => {
            tracing::info!("🔄 Switching active IDE to target {}", target_id);
            use crate::ide::cdp::CdpController;

            // SEC-5: Validate target_id is in the discovered instances list
            let (target_instance, was_screencasting) = {
                let st = state.read().await;
                (
                    st.ide_instances.iter().find(|i| i.target_id == target_id).cloned(),
                    st.is_screencasting,
                )
            };
            let Some(instance) = target_instance else {
                tracing::warn!("Rejected SwitchInstance to unknown target {}", target_id);
                return ServerEvent::Error {
                    message: format!("Target {} is not a discovered IDE instance.", target_id),
                };
            };

            // Stop screencast on the OLD controller before dropping it.
            // This prevents ghost frames from the old page leaking through screencast_tx.
            {
                let st = state.read().await;
                if let Some(old_ctrl) = &st.active_controller {
                    let _ = old_ctrl.set_screencast(false).await;
                }
            }

            // Give chromiumoxide a moment to process the StopScreencast ack
            // so in-flight frames don't leak through
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;

            // Now drop the old controller
            {
                let mut st = state.write().await;
                st.active_controller = None;
            }

            match CdpController::connect_to_target(instance.port, Some(&target_id)).await {
                Ok(ctrl) => {
                    let arc_ctrl: std::sync::Arc<dyn crate::ide::controller::IdeController> =
                        std::sync::Arc::new(ctrl);

                    // Increment generation so old streaming tasks know to stop
                    let new_gen = {
                        let mut st = state.write().await;
                        st.streaming_generation += 1;
                        st.streaming_generation
                    };

                    // Initialize background streaming for DOM changes
                    if let Err(e) = arc_ctrl.init_streaming(token_tx, screencast_tx, new_gen, state.clone()).await {
                        tracing::warn!("Failed to initialize streaming for CDP: {:?}", e);
                    }

                    // Restore screencast state if it was active
                    if was_screencasting {
                        tracing::info!("📺 Restoring screencast for target {}", target_id);
                        if let Err(e) = arc_ctrl.set_screencast(true).await {
                            tracing::error!("Failed to resume screencast: {:?}", e);
                        }
                    }

                    let mut st = state.write().await;
                    st.active_ide_port = Some(instance.port);
                    st.active_target_id = Some(target_id.clone());
                    st.active_controller = Some(arc_ctrl);

                    tracing::info!("✅ Switched to IDE target {}", target_id);
                    ServerEvent::Ack {
                        command: format!("switch_to_{}", target_id),
                    }
                }
                Err(e) => {
                    tracing::error!("❌ Failed to connect to CDP target: {:?}", e);
                    ServerEvent::Error {
                        message: format!("Could not connect to target {}: {}", target_id, e),
                    }
                }
            }
        }
        MobileCommand::GetSnapshot { .. } => {
            tracing::info!("📸 Snapshot requested");
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            let html = if let Some(ctrl) = ctrl {
                match ctrl.get_snapshot().await {
                    Ok(s) => s,
                    Err(e) => format!("<div>Error capturing snapshot: {:?}</div>", e),
                }
            } else {
                "<div>No active controller connected. Please select an instance first.</div>".into()
            };

            ServerEvent::Snapshot { html }
        }
        MobileCommand::TakeScreenshot { .. } => {
            tracing::info!("🖼️  Screenshot requested");
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            let base64 = if let Some(ctrl) = ctrl {
                match ctrl.take_screenshot().await {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::error!("Screenshot failed: {:?}", e);
                        String::new()
                    }
                }
            } else {
                tracing::warn!("No active controller for screenshot");
                String::new()
            };

            if base64.is_empty() {
                ServerEvent::Error {
                    message: "Screenshot failed or no controller".into(),
                }
            } else {
                ServerEvent::Screenshot { base64 }
            }
        }
        MobileCommand::DebugLogState { snapshot_text, evaluation, .. } => {
            tracing::info!("🐛 Debug log requested: {}", evaluation);
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl {
                let now = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
                let debug_dir = dirs::home_dir().unwrap_or_default().join(".antigravity").join("bridge").join("debug").join("screencast").join(&now);
                if let Err(e) = tokio::fs::create_dir_all(&debug_dir).await {
                    tracing::error!("Failed to create debug log dir: {}", e);
                } else {
                    let _ = tokio::fs::write(debug_dir.join("snapshot.txt"), &snapshot_text).await;
                    let _ = tokio::fs::write(debug_dir.join("decision.json"), format!("{{\n  \"evaluation\": \"{}\"\n}}", evaluation)).await;
                    if let Ok(base64_str) = ctrl.take_screenshot().await {
                        // Offload CPU-heavy base64 decode to a blocking thread pool
                        let bytes_res = tokio::task::spawn_blocking(move || {
                            use base64::{Engine as _, engine::general_purpose};
                            general_purpose::STANDARD.decode(&base64_str)
                        }).await;
                        
                        if let Ok(Ok(bytes)) = bytes_res {
                            let _ = tokio::fs::write(debug_dir.join("screenshot.jpg"), bytes).await;
                        }
                    }
                    tracing::info!("📁 Debug state logged to {:?}", debug_dir);
                }
            }
            ServerEvent::Ack { command: "debug_log_state".into() }
        }
        MobileCommand::InsertImage { base64, .. } => {
            tracing::info!("🖼️ Inserting image ({} bytes)", base64.len());
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl {
                if let Err(e) = ctrl.insert_image(&base64).await {
                    tracing::error!("Failed to insert image: {:?}", e);
                    return ServerEvent::Error {
                        message: format!("Failed to insert image: {:?}", e),
                    };
                }
                ServerEvent::Ack {
                    command: "insert_image".to_string(),
                }
            } else {
                ServerEvent::Error {
                    message: "No active controller connected.".into(),
                }
            }
        }
        MobileCommand::SetScreencastState { active, .. } => {
            tracing::info!("📺 Screencast state toggle: {}", active);
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl {
                if let Err(e) = ctrl.set_screencast(active).await {
                    tracing::error!("Failed to toggle screencast: {:?}", e);
                    return ServerEvent::Error {
                        message: format!("Failed to toggle screencast: {:?}", e),
                    };
                }
                // Only persist state after successful CDP call
                {
                    let mut st = state.write().await;
                    st.is_screencasting = active;
                }
                ServerEvent::Ack {
                    command: format!("screencast_state_{}", active),
                }
            } else {
                ServerEvent::Error {
                    message: "No active controller connected.".into(),
                }
            }
        }
        MobileCommand::TouchInput { x, y, action, .. } => {
            tracing::debug!("🖱️ Touch input: action={}, x={}, y={}", action, x, y);
            let x_parsed = x.parse::<f64>().unwrap_or(0.0);
            let y_parsed = y.parse::<f64>().unwrap_or(0.0);
            let ctrl = {
                let st = state.read().await;
                st.active_controller.clone()
            };
            if let Some(ctrl) = ctrl {
                if let Err(e) = ctrl.dispatch_mouse(x_parsed, y_parsed, &action).await {
                    tracing::error!("Mouse dispatch failed: {:?}", e);
                    return ServerEvent::Error {
                        message: format!("Mouse dispatch failed: {:?}", e),
                    };
                }
                ServerEvent::Ack {
                    command: format!("touch_{}", action),
                }
            } else {
                ServerEvent::Error {
                    message: "No active controller connected.".into(),
                }
            }
        }
    }
}

/// Auto-start Ollama if it's not running.
/// Spawns `ollama serve` as a background process — it will stay alive after the bridge exits.
async fn ensure_ollama_running() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTING: AtomicBool = AtomicBool::new(false);

    // Prevent multiple concurrent start attempts
    if STARTING.swap(true, Ordering::SeqCst) {
        return;
    }

    // Check if Ollama API is reachable
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap_or_default();

    if client.get("http://127.0.0.1:11434/api/tags").send().await.is_ok() {
        tracing::info!("✅ Ollama is already running");
        STARTING.store(false, Ordering::SeqCst);
        return;
    }

    // Try to start Ollama
    match std::process::Command::new("ollama")
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(_) => {
            tracing::info!("🚀 Auto-started `ollama serve` — model will load on next Deep Path cycle (~15s)");
        }
        Err(e) => {
            tracing::error!("❌ Failed to start Ollama: {}. Install it with: brew install ollama", e);
        }
    }

    // Reset after a delay so we can retry if needed
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        STARTING.store(false, Ordering::SeqCst);
    });
}
