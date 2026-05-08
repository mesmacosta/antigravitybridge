use crate::server::state::IdeInstance;

/// Scan localhost for active Chromium DevTools debug endpoints.
/// Checks ports 9000–9010 (user-configured) and 9222 (Electron/Chromium default).
///
/// Multiple IDE windows may share the same Electron process (and thus the same port).
/// We enumerate individual CDP page targets from `/json/list` so each workbench page
/// becomes its own `IdeInstance`.
pub async fn scan_debug_ports() -> Vec<IdeInstance> {
    let mut instances = Vec::new();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(500))
        .build()
        .unwrap_or_default();

    // Scan common Chromium DevTools debug ports:
    // 9000–9010 (user-configured range) and 9222 (Electron/Chromium default)
    let ports: Vec<u16> = (9000..=9010).chain([9222]).collect();

    for port in ports {
        let list_url = format!("http://127.0.0.1:{}/json/list", port);
        let Ok(resp) = client.get(&list_url).send().await else {
            continue;
        };
        let Ok(list_json) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        let Some(pages) = list_json.as_array() else {
            continue;
        };

        for page in pages {
            // Only care about "page" targets (skip workers, service-workers, etc.)
            if page["type"].as_str() != Some("page") {
                continue;
            }

            // Filter to workbench pages only — skip internal pages like "Launchpad", "Manager"
            let url = page["url"].as_str().unwrap_or("");
            if !url.contains("workbench.html") || url.contains("workbench-jetski") {
                continue;
            }

            let target_id = page["id"].as_str().unwrap_or("").to_string();
            let ws_url = page["webSocketDebuggerUrl"]
                .as_str()
                .unwrap_or("")
                .to_string();

            if target_id.is_empty() || ws_url.is_empty() {
                continue;
            }

            // Extract human-readable title. VS Code titles look like:
            //   "antigravity — Implementation Plan"
            // Take the first part (project/folder name).
            let raw_title = page["title"].as_str().unwrap_or("Unknown IDE");
            let title = raw_title
                .split(" — ")
                .next()
                .unwrap_or(raw_title)
                .to_string();

            tracing::info!(
                "🔍 Found IDE window on port {}: {} (target {})",
                port,
                title,
                target_id
            );
            instances.push(IdeInstance {
                port,
                target_id,
                ws_debugger_url: ws_url,
                title,
            });
        }
    }

    if instances.is_empty() {
        tracing::warn!(
            "⚠️  No Antigravity instances found. Launch with: \
             antigravity --remote-debugging-port=9222"
        );
    }

    instances
}
