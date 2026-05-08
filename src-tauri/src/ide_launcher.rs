use std::process::Command;
use std::time::Duration;

const IDE_APP_PATH: &str = "/Applications/Antigravity.app";
const MAIN_PORT: u16 = 9001;
const BRAIN_PORT: u16 = 9000;

/// Check if Antigravity IDE is already running (any mode).
#[cfg(target_os = "macos")]
pub fn is_ide_running() -> bool {
    Command::new("pgrep")
        .args(["-f", "Antigravity.app/Contents/MacOS/Electron"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
pub fn is_ide_running() -> bool {
    false // Requires manual launch on other OS
}

/// Check if the running IDE has --remote-debugging-port enabled.
#[cfg(target_os = "macos")]
pub fn is_debug_mode_active() -> bool {
    Command::new("pgrep")
        .args(["-f", "Antigravity.*--remote-debugging-port"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
pub fn is_debug_mode_active() -> bool {
    false
}

#[cfg(target_os = "macos")]
fn is_specific_debug_mode_active(port: u16) -> bool {
    Command::new("pgrep")
        .args(["-f", &format!("Antigravity.*--remote-debugging-port={}", port)])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
fn is_specific_debug_mode_active(_port: u16) -> bool {
    false
}

/// Ensure the Antigravity IDE is running with --remote-debugging-port=9001 (main) and 9000 (brain).
/// If it's not running at all, launch it.
/// If it's running without debug mode, quit and relaunch with the flag.
pub async fn ensure_ide_debug_mode() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let main_active = is_specific_debug_mode_active(MAIN_PORT);
    let brain_active = is_specific_debug_mode_active(BRAIN_PORT);

    if main_active && brain_active {
        tracing::info!("✅ Both Antigravity IDE instances already running in debug mode (ports {}, {})", MAIN_PORT, BRAIN_PORT);
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        if is_ide_running() && !main_active && !brain_active && !is_debug_mode_active() {
            tracing::info!("⚠️  Antigravity IDE running but NOT in debug mode. Restarting...");
            // Gracefully quit via AppleScript
            let _ = Command::new("osascript")
                .args(["-e", "tell application \"Antigravity\" to quit"])
                .output();
            // Wait for it to fully exit
            tokio::time::sleep(Duration::from_secs(3)).await;
        } else if !main_active || !brain_active {
            tracing::info!("🚀 Missing Antigravity IDE instances. Launching...");
        }

        if !main_active {
            tracing::info!("🚀 Launching main Antigravity IDE on port {}...", MAIN_PORT);
            Command::new("open")
                .args([IDE_APP_PATH, "--args", &format!("--remote-debugging-port={}", MAIN_PORT)])
                .spawn()?;

            // Wait for CDP to become available on the main debug port
            wait_for_cdp(MAIN_PORT, Duration::from_secs(20)).await?;
            tracing::info!("✅ Main IDE launched and CDP available on port {}", MAIN_PORT);
        }

        if !brain_active {
            tracing::info!("🚀 Launching brain Antigravity IDE on port {}...", BRAIN_PORT);
            let home_dir = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("~"));
            let brain_dir = home_dir.join(".antigravity/brain");
            let profile_dir = home_dir.join(".antigravity/bridge-profile");

            Command::new("open")
                .args([
                    "-n",
                    IDE_APP_PATH,
                    "--args",
                    &brain_dir.to_string_lossy(),
                    &format!("--remote-debugging-port={}", BRAIN_PORT),
                    &format!("--user-data-dir={}", profile_dir.to_string_lossy()),
                ])
                .spawn()?;

            // Wait for CDP to become available on the brain debug port
            wait_for_cdp(BRAIN_PORT, Duration::from_secs(20)).await?;
            tracing::info!("✅ Brain IDE launched and CDP available on port {}", BRAIN_PORT);
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        tracing::warn!("Auto-launch of IDE is only supported on macOS.");
        tracing::warn!("Please manually launch Antigravity with:");
        tracing::warn!("  --remote-debugging-port={}", MAIN_PORT);
        tracing::warn!("  --remote-debugging-port={}", BRAIN_PORT);
    }

    Ok(())
}

/// Poll the CDP endpoint until it responds or the timeout expires.
async fn wait_for_cdp(port: u16, timeout: Duration) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap_or_default();

    let url = format!("http://127.0.0.1:{}/json/version", port);
    let start = std::time::Instant::now();

    loop {
        if start.elapsed() > timeout {
            return Err(format!(
                "Timed out waiting for CDP on port {} after {}s",
                port,
                timeout.as_secs()
            )
            .into());
        }

        if client.get(&url).send().await.is_ok() {
            return Ok(());
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
