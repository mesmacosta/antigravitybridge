use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Generate a cryptographically random one-time pairing secret.
/// This is displayed as a QR code; the iPhone must present it during registration.
pub fn generate_pairing_secret() -> String {
    let mut bytes = [0u8; 32];
    // Use OS-provided CSPRNG (Fix #5: replaces weak RandomState-based RNG)
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    URL_SAFE_NO_PAD.encode(bytes)
}

use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// Helper to locate the `cloudflared` binary, especially useful when running as
/// a macOS .app bundle which drops user $PATH configurations (like homebrew).
fn find_cloudflared_binary() -> Option<String> {
    let paths = [
        "cloudflared",
        "/opt/homebrew/bin/cloudflared",
        "/usr/local/bin/cloudflared",
        "/opt/cloudflared/bin/cloudflared",
    ];
    for path in paths {
        if std::process::Command::new(path)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(path.to_string());
        }
    }
    None
}

/// Start an ephemeral tunnel. Spawns cloudflared in the background.
///
/// This function waits for **two** signals from cloudflared before returning:
/// 1. The tunnel URL (printed early in startup)
/// 2. "Registered tunnel connection" (actual QUIC connection to Cloudflare edge)
pub async fn start_ephemeral_tunnel(
    dev_port: u16,
) -> Result<(String, u16), Box<dyn std::error::Error + Send + Sync>> {
    // Attempt to find and use cloudflared if installed
    let cloudflared_path = find_cloudflared_binary();

    if let Some(bin_path) = cloudflared_path {
        tracing::info!("☁️  cloudflared detected at {} — attempting Quick Tunnel...", bin_path);

        let mut child = Command::new(&bin_path)
            .arg("tunnel")
            .arg("--url")
            .arg(format!("http://127.0.0.1:{}", dev_port))
            // Don't pipe stdout — cloudflared writes little to it, and a full
            // buffer would block the process.
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;

        // cloudflared outputs to stderr
        let stderr = child
            .stderr
            .take()
            .ok_or("Failed to capture cloudflared stderr")?;

        // Two signals: the tunnel URL and the registration confirmation
        let (url_tx, url_rx) = tokio::sync::oneshot::channel::<String>();
        let (reg_tx, reg_rx) = tokio::sync::oneshot::channel::<()>();
        let mut url_tx = Some(url_tx);
        let mut reg_tx = Some(reg_tx);

        // Continuously drain stderr in the background so the pipe never fills.
        // Also forward cloudflared log lines for debugging.
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                tracing::debug!(target: "cloudflared", "{}", line);

                // Signal 1: Extract the tunnel URL (printed before connection is established)
                if url_tx.is_some()
                    && line.contains("https://")
                    && line.contains("trycloudflare.com")
                    && let Some(start) = line.find("https://")
                {
                    let url = line[start..]
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    if url.ends_with(".trycloudflare.com") {
                        let _ = url_tx.take().unwrap().send(url);
                    }
                }

                // Signal 2: Tunnel actually connected to Cloudflare edge
                if reg_tx.is_some() && line.contains("Registered tunnel connection") {
                    tracing::info!("☁️  Tunnel connection registered with Cloudflare edge");
                    let _ = reg_tx.take().unwrap().send(());
                }

                // Detect and log errors / retries from cloudflared
                if line.contains("ERR") || line.contains("error") || line.contains("failed") {
                    tracing::warn!(target: "cloudflared", "⚠️  {}", line);
                }
            }
            tracing::warn!("cloudflared stderr stream ended");
        });

        // Keep the child process alive in the background
        tokio::spawn(async move {
            let status = child.wait().await;
            tracing::warn!("cloudflared process exited: {:?}", status);
        });

        // Wait for the tunnel URL (with timeout)
        let url = match tokio::time::timeout(std::time::Duration::from_secs(15), url_rx).await {
            Ok(Ok(url)) => {
                tracing::info!("☁️  Quick Tunnel URL received: {}", url);
                url
            }
            Ok(Err(_)) => {
                tracing::warn!("⚠️  cloudflared stderr closed before providing a tunnel URL");
                return fallback_local(dev_port);
            }
            Err(_) => {
                tracing::warn!("⚠️  Timed out waiting for cloudflared tunnel URL (15s)");
                return fallback_local(dev_port);
            }
        };

        // Wait for the tunnel to actually register with Cloudflare's edge.
        // The URL is printed ~500ms before the QUIC connection is established.
        match tokio::time::timeout(std::time::Duration::from_secs(15), reg_rx).await {
            Ok(Ok(())) => {
                tracing::info!("☁️  Tunnel fully registered — ready for traffic");
            }
            Ok(Err(_)) => {
                tracing::warn!("⚠️  cloudflared exited before registering tunnel connection");
                return fallback_local(dev_port);
            }
            Err(_) => {
                tracing::warn!(
                    "⚠️  Timed out waiting for tunnel registration (15s). \
                     Proceeding anyway — tunnel may still come up."
                );
            }
        }

        return Ok((url, dev_port));
    }

    fallback_local(dev_port)
}

/// Start a named tunnel. Spawns cloudflared in the background using the configured setup.
/// Expects cloudflared to be configured correctly with ~/.cloudflared/config.yml.
pub async fn start_named_tunnel(
    hostname: &str,
    dev_port: u16,
) -> Result<(String, u16), Box<dyn std::error::Error + Send + Sync>> {
    let cloudflared_path = find_cloudflared_binary();

    if let Some(bin_path) = cloudflared_path {
        tracing::info!("☁️  cloudflared detected at {} — attempting Named Tunnel for {}...", bin_path, hostname);

        // We run `cloudflared tunnel run` (which looks for config.yml by default)
        let mut child = Command::new(&bin_path)
            .arg("tunnel")
            .arg("run")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;

        let stderr = child.stderr.take().ok_or("Failed to capture cloudflared stderr")?;
        let (reg_tx, reg_rx) = tokio::sync::oneshot::channel::<()>();
        let mut reg_tx = Some(reg_tx);

        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                tracing::debug!(target: "cloudflared", "{}", line);

                // Signal: Tunnel actually connected to Cloudflare edge
                if reg_tx.is_some() && line.contains("Registered tunnel connection") {
                    tracing::info!("☁️  Named tunnel connection registered with Cloudflare edge");
                    let _ = reg_tx.take().unwrap().send(());
                }

                if line.contains("ERR") || line.contains("error") || line.contains("failed") {
                    tracing::warn!(target: "cloudflared", "⚠️  {}", line);
                }
            }
            tracing::warn!("cloudflared stderr stream ended");
        });

        tokio::spawn(async move {
            let status = child.wait().await;
            tracing::warn!("cloudflared process exited: {:?}", status);
        });

        match tokio::time::timeout(std::time::Duration::from_secs(15), reg_rx).await {
            Ok(Ok(())) => {
                tracing::info!("☁️  Named tunnel fully registered — ready for traffic");
            }
            Ok(Err(_)) => {
                tracing::warn!("⚠️  cloudflared exited before registering tunnel connection");
                return fallback_local(dev_port);
            }
            Err(_) => {
                tracing::warn!(
                    "⚠️  Timed out waiting for tunnel registration (15s). \
                     Proceeding anyway — tunnel may still come up."
                );
            }
        }

        let url = format!("https://{}", hostname);
        return Ok((url, dev_port));
    }

    fallback_local(dev_port)
}

fn fallback_local(
    dev_port: u16,
) -> Result<(String, u16), Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("http://localhost:{}", dev_port);
    tracing::warn!(
        "🏠 Running in local network mode. Mobile features requiring HTTPS \
         (e.g. Voice Dictation) will not function unless accessed directly via localhost."
    );
    Ok((url, dev_port))
}

/// Verify that the tunnel is working by hitting both the local and tunnel endpoints.
/// This lets us diagnose 1033 errors without needing a phone.
pub async fn verify_tunnel(local_port: u16, tunnel_url: &str) {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();

    // 1. Check local server
    let local_url = format!("http://127.0.0.1:{}/status", local_port);
    match client.get(&local_url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            tracing::info!("✅ Local server check: {} {}", status, body);
            
            if body.contains("\"device_paired\":true") {
                tracing::info!("   ℹ️  Config: A device is currently paired.");
                tracing::info!("   ℹ️  To reset it, run with `--clean-keys` or delete `~/.antigravity/pairing.json`");
            }
        }
        Err(e) => {
            tracing::error!("❌ Local server check FAILED: {:?}", e);
        }
    }

    // 2. Check tunnel (retry with increasing delays — DNS propagation can take a while)
    let tunnel_status_url = format!("{}/status", tunnel_url);
    let delays_secs = [3, 5, 8, 10, 15]; // 5 attempts, increasing delay

    for (i, delay) in delays_secs.iter().enumerate() {
        let attempt = i + 1;
        tracing::info!(
            "🔍 Tunnel check attempt {}/{} (waiting {}s before check)...",
            attempt,
            delays_secs.len(),
            delay
        );
        tokio::time::sleep(std::time::Duration::from_secs(*delay)).await;

        match client.get(&tunnel_status_url).send().await {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if status.is_success() {
                    tracing::info!(
                        "✅ Tunnel check PASSED (attempt {}): {} {}",
                        attempt,
                        status,
                        body
                    );
                    return;
                } else {
                    // Got an HTTP response but not 200 — possibly a Cloudflare error page
                    tracing::warn!(
                        "⚠️  Tunnel check (attempt {}/{}): HTTP {} — body: {}",
                        attempt,
                        delays_secs.len(),
                        status,
                        &body[..body.len().min(200)]
                    );
                }
            }
            Err(e) => {
                tracing::warn!(
                    "⚠️  Tunnel check (attempt {}/{}) connection error: {:?}",
                    attempt,
                    delays_secs.len(),
                    e
                );
            }
        }
    }
    tracing::error!(
        "❌ Tunnel verification FAILED after {} attempts. The tunnel URL may not be routable yet. \
         Try opening {} manually in a browser.",
        delays_secs.len(),
        tunnel_url
    );
}

/// Render the pairing URL as a compact QR code using Unicode half-block characters.
/// Each terminal character encodes two vertical QR modules, keeping the output small.
pub fn display_qr_code(url: &str) {
    use qrcode::{Color, QrCode};

    match QrCode::new(url.as_bytes()) {
        Ok(code) => {
            let colors = code.to_colors();
            let width = code.width();
            let height = colors.len() / width;

            // Add a 1-module quiet zone on each side
            let total_w = width + 2;
            let total_h = height + 2;

            // Helper: get module color (Light = white background, Dark = black foreground)
            // Quiet-zone cells count as Light.
            let module = |r: usize, c: usize| -> bool {
                if r == 0 || r > height || c == 0 || c > width {
                    false // quiet zone → light
                } else {
                    colors[(r - 1) * width + (c - 1)] == Color::Dark
                }
            };

            println!();
            // Process two rows at a time using half-block characters
            let mut r = 0;
            while r < total_h {
                let mut line = String::new();
                for c in 0..total_w {
                    let top = module(r, c);
                    let bot = if r + 1 < total_h {
                        module(r + 1, c)
                    } else {
                        false
                    };

                    // Terminal default: light background assumed — use inverted colors
                    // Dark=█ pixels on a light background
                    line.push(match (top, bot) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    });
                }
                println!("  {}", line);
                r += 2;
            }

            println!("  📱 Scan with your iPhone camera to pair\n");
        }
        Err(e) => {
            tracing::error!("Failed to generate QR code: {}", e);
            println!("\n  📱 Open this URL on your iPhone:\n  {}\n", url);
        }
    }
}
