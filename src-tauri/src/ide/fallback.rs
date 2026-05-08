use super::controller::IdeController;
use async_trait::async_trait;
use enigo::{Button, Coordinate, Enigo, Key, Keyboard, Mouse, Settings};

/// Fallback controller using OS-level input emulation via enigo.
/// Used when CDP debug port is unreachable (firewalled, container, etc.).
///
/// ⚠️ Limitations:
///   - One-way only: cannot READ IDE state (no get_snapshot)
///   - Requires the IDE window to be focused / in foreground
///   - Fragile with resolution / layout changes
#[allow(dead_code)]
#[derive(Debug)]
pub struct EnigoFallbackController {
    // Proportional coordinates for the chat input relative to window
    input_x_ratio: f64,
    input_y_ratio: f64,
}

#[allow(dead_code)]
impl EnigoFallbackController {
    pub fn new() -> Self {
        Self {
            // Default proportional position: center-bottom where chat input typically is
            input_x_ratio: 0.5,
            input_y_ratio: 0.92,
        }
    }

    /// Try to bring the Antigravity window to the foreground using AppleScript on macOS.
    async fn focus_ide_window(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("osascript")
                .args(["-e", r#"tell application "Antigravity" to activate"#])
                .output()?;
            // Brief pause to let the window come forward
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }

        #[cfg(not(target_os = "macos"))]
        {
            tracing::warn!(
                "Window focus not implemented for this OS — IDE must be manually focused"
            );
        }

        Ok(())
    }
}

/// Query the primary screen resolution at runtime.
/// On macOS, uses AppleScript. Falls back to 1920x1080 on other platforms or on error.
fn get_screen_resolution() -> (i32, i32) {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("osascript")
            .args(["-e", "tell application \"Finder\" to get bounds of window of desktop"])
            .output();

        if let Ok(out) = output {
            let text = String::from_utf8_lossy(&out.stdout);
            let parts: Vec<&str> = text.trim().split(", ").collect();
            if parts.len() == 4 {
                let w = parts[2].parse::<i32>().unwrap_or(1920);
                let h = parts[3].parse::<i32>().unwrap_or(1080);
                return (w, h);
            }
        }
    }

    (1920, 1080)
}

#[async_trait]
impl IdeController for EnigoFallbackController {
    async fn insert_prompt(
        &self,
        prompt: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.focus_ide_window().await?;

        let x_ratio = self.input_x_ratio;
        let y_ratio = self.input_y_ratio;
        let prompt_owned = prompt.to_string();

        // Enigo is not Send, so all input operations must run in a blocking thread
        tokio::task::spawn_blocking(
            move || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let mut enigo = Enigo::new(&Settings::default())
                    .map_err(|e| format!("Failed to init enigo: {:?}", e))?;

                // Query actual screen resolution at runtime
                let (screen_w, screen_h) = get_screen_resolution();
                let target_x = (screen_w as f64 * x_ratio) as i32;
                let target_y = (screen_h as f64 * y_ratio) as i32;

                enigo
                    .move_mouse(target_x, target_y, Coordinate::Abs)
                    .map_err(|e| format!("Mouse move failed: {:?}", e))?;
                std::thread::sleep(std::time::Duration::from_millis(50));

                enigo
                    .button(Button::Left, enigo::Direction::Click)
                    .map_err(|e| format!("Mouse click failed: {:?}", e))?;
                std::thread::sleep(std::time::Duration::from_millis(100));

                enigo
                    .text(&prompt_owned)
                    .map_err(|e| format!("Text input failed: {:?}", e))?;

                Ok(())
            },
        )
        .await??;

        tracing::debug!("Enigo: Typed prompt ({} chars)", prompt.len());
        Ok(())
    }

    async fn insert_image(
        &self,
        _base64_data: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Err("Inserting images via OS fallback is not supported — requires CDP connection.".into())
    }

    async fn trigger_submit(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        tokio::task::spawn_blocking(
            move || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let mut enigo = Enigo::new(&Settings::default())
                    .map_err(|e| format!("Failed to init enigo: {:?}", e))?;
                enigo
                    .key(Key::Return, enigo::Direction::Click)
                    .map_err(|e| format!("Enter key failed: {:?}", e))?;
                Ok(())
            },
        )
        .await??;

        tracing::debug!("Enigo: Enter key pressed");
        Ok(())
    }

    async fn click_action(
        &self,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        tracing::warn!(
            "Enigo fallback cannot reliably click UI buttons (action: '{}') — \
             coordinate-based clicking is too fragile. Use CDP mode for action buttons.",
            action
        );
        Err("Action button clicking not supported in fallback mode".into())
    }

    async fn get_snapshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        // OS-level emulation cannot read the DOM
        Err("Snapshot not available in fallback mode — CDP connection required".into())
    }

    async fn take_screenshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        Err("Screenshot not available in fallback mode — CDP connection required".into())
    }

    async fn set_screencast(
        &self,
        _active: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Err("Screencast streaming not available in fallback mode — CDP connection required".into())
    }

    async fn is_connected(&self) -> bool {
        // Fallback is always "connected" since it uses the OS layer
        true
    }

    async fn evaluate_js(
        &self,
        _js: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        Err("JS evaluation not available in fallback mode — CDP connection required".into())
    }

    async fn dispatch_mouse(
        &self,
        _rel_x: f64,
        _rel_y: f64,
        _action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Err("Mouse dispatch not available in fallback mode — CDP connection required".into())
    }

    async fn init_streaming(
        &self,
        _token_tx: tokio::sync::mpsc::Sender<String>,
        _screencast_tx: tokio::sync::mpsc::Sender<String>,
        _generation: u64,
        _state: crate::SharedState,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Fallback cannot stream token updates from the DOM
        tracing::warn!("Token streaming not available in fallback mode");
        Ok(())
    }
}
