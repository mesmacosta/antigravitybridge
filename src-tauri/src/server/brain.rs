use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::Mutex;

use super::brain_config::{BrainBackend, BrainConfig};

/// Truncate a string to `max_chars` characters, appending "..." if truncated.
fn truncate_short(s: &str, max_chars: usize) -> String {
    let mut short = s.chars().take(max_chars).collect::<String>();
    if s.chars().count() > max_chars {
        short.push_str("...");
    }
    short
}

/// Try to parse a brain response JSON from raw text.
///
/// Attempts three strategies in order:
/// 1. Parse the entire text as JSON
/// 2. Extract a `{...}` substring and parse that (handles markdown wrapping)
/// 3. Use the raw text as-is for the summary
///
/// Returns `(summary, short_summary, state)` or `None` if the text is empty.
fn parse_brain_json(raw: &str) -> Option<(String, String, Option<String>)> {
    if raw.is_empty() {
        return None;
    }

    // Strategy 1: direct JSON parse
    if let Some(result) = extract_from_parsed(&serde_json::from_str::<serde_json::Value>(raw).ok()?, raw) {
        return Some(result);
    }

    // Strategy 2: extract embedded JSON object
    if let Some(json_start) = raw.find('{')
        && let Some(json_end) = raw.rfind('}')
    {
        let json_slice = &raw[json_start..=json_end];
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(json_slice)
            && let Some(result) = extract_from_parsed(&parsed, raw) {
                return Some(result);
            }
    }

    // Strategy 3: use raw text as summary
    Some((raw.to_string(), truncate_short(raw, 17), None))
}

/// Extract summary fields from a parsed JSON value.
fn extract_from_parsed(parsed: &serde_json::Value, fallback_summary: &str) -> Option<(String, String, Option<String>)> {
    let summary = parsed["summary"]
        .as_str()
        .unwrap_or(fallback_summary)
        .to_string();
    // Only consider this a valid parse if we got a real summary field
    if parsed.get("summary").is_none() && !parsed.is_object() {
        return None;
    }
    let short_summary = parsed["short_summary"]
        .as_str()
        .map(|s| s.to_string())
        .unwrap_or_else(|| truncate_short(&summary, 17));
    let state = parsed["state"].as_str().map(|s| s.to_string());
    Some((summary, short_summary, state))
}

/// The Bridge Brain — the reasoning engine of the Antigravity Bridge.
///
/// Buffers streaming tokens and generates summaries on demand via either:
/// - **Ollama** (local LLM, default) — fast heuristic + text inference
/// - **Antigravity** (brain window) — delegates to another Antigravity instance via CDP
pub struct Brain {
    /// Rolling buffer of recent tokens (max 4000 chars)
    token_buffer: VecDeque<String>,
    buffer_size: usize,
    max_buffer_chars: usize,
}

impl Brain {
    pub fn new() -> Self {
        Self {
            token_buffer: VecDeque::new(),
            buffer_size: 0,
            max_buffer_chars: 4000,
        }
    }

    /// Append new tokens to the rolling buffer.
    pub fn feed(&mut self, text: &str) {
        self.token_buffer.push_back(text.to_string());
        self.buffer_size += text.len();

        // Trim oldest tokens if over limit
        while self.buffer_size > self.max_buffer_chars {
            if let Some(old) = self.token_buffer.pop_front() {
                self.buffer_size -= old.len();
            }
        }
    }

    /// Get the current buffer as a single string.
    pub fn get_context(&self) -> String {
        self.token_buffer.iter().cloned().collect::<Vec<_>>().join("")
    }

    /// Deep thinking: Generate a rich summary using the configured brain backend.
    /// Returns (summary_text, optional_companion_state).
    ///
    /// Dispatches to either Ollama or Antigravity based on `BrainConfig`.
    pub async fn think_deep(
        &self,
        config: &BrainConfig,
        _screenshot_base64: &str,
        active_controller: Option<&Arc<dyn crate::ide::controller::IdeController>>,
        brain_controller: Option<&Arc<dyn crate::ide::controller::IdeController>>,
    ) -> Result<(String, String, Option<String>), Box<dyn std::error::Error + Send + Sync>> {
        match config.backend {
            BrainBackend::Ollama => self.think_deep_via_ollama(config).await,
            BrainBackend::Antigravity => {
                self.think_deep_via_antigravity(config, active_controller, brain_controller)
                    .await
            }
        }
    }

    /// Ollama backend: text-only inference via local Ollama instance.
    /// Uses gemma3:4b by default (configurable via OLLAMA_MODEL env var).
    async fn think_deep_via_ollama(
        &self,
        config: &BrainConfig,
    ) -> Result<(String, String, Option<String>), Box<dyn std::error::Error + Send + Sync>> {
        use std::sync::LazyLock;

        // Reuse a single HTTP client across all calls (connection pooling)
        static OLLAMA_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .unwrap_or_default()
        });

        let model = &config.ollama_model;
        let context = self.get_context();

        // UTF-8-safe context slicing (prevents panic on multi-byte chars)
        let trimmed_context = if context.len() > 1500 {
            let mut boundary = context.len() - 1500;
            while !context.is_char_boundary(boundary) && boundary < context.len() {
                boundary += 1;
            }
            &context[boundary..]
        } else {
            &context
        };

        // Single prompt optimized for speed — no system/user separation
        let prompt = format!(
            "You are an AI coding companion observing a developer's IDE. \
Based on the activity log below, write 1-2 sentences about what the developer/agent is currently doing (for the 'summary' field). \
Also provide a 'short_summary' (max 20 characters) suitable for a tiny companion dialog. \
Be specific in the summary: mention file names, function names, or error messages. \
Then pick a state from: THINKING, CODING, EDITING, RESEARCHING, PLANNING, TESTS_RUNNING, TESTS_PASSED, \
TESTS_FAILED, BUILD_SUCCESS, BUILD_ERROR, TASK_COMPLETE, IDLE, AWAITING_USER, ERROR_DETECTED. \
(Note: Use TASK_COMPLETE when done, AWAITING_USER only when strictly blocked for approval).\n\n\
<activity_log>\n{}\n</activity_log>\n\n\
Reply ONLY with JSON: {{\"summary\":\"...\",\"short_summary\":\"...\",\"state\":\"...\"}}",
            trimmed_context
        );

        let payload = serde_json::json!({
            "model": model,
            "prompt": prompt,
            "stream": false,
            "keep_alive": "30m",
            "options": {
                "temperature": 0.1,
                "num_predict": 80
            }
        });

        // ── Debug: save request ──
        let debug_ts = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let debug_dir = dirs::home_dir()
            .unwrap_or_default()
            .join(".antigravity/bridge/debug/brain")
            .join(&config.session_id)
            .join(&debug_ts);
        let _ = tokio::fs::create_dir_all(&debug_dir).await;

        let debug_request = serde_json::json!({
            "model": &model,
            "prompt": &prompt,
            "options": { "temperature": 0.1, "num_predict": 80 },
        });
        let _ = tokio::fs::write(
            debug_dir.join("request.json"),
            serde_json::to_string_pretty(&debug_request).unwrap_or_default(),
        ).await;

        tracing::debug!(
            "🧠 Brain (Ollama) request: model={}, prompt={} chars, debug_dir={:?}",
            model,
            prompt.len(),
            debug_dir
        );

        let request_start = std::time::Instant::now();

        let response = OLLAMA_CLIENT
            .post("http://127.0.0.1:11434/api/generate")
            .json(&payload)
            .send()
            .await?;

        let latency_ms = request_start.elapsed().as_millis();

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            let _ = tokio::fs::write(
                debug_dir.join("error.txt"),
                format!("HTTP {}\n\n{}", status, body),
            ).await;
            tracing::warn!("🧠 Brain (Ollama) error: HTTP {} ({}ms)", status, latency_ms);
            return Err(format!("Ollama returned {} status", status).into());
        }

        let result: serde_json::Value = response.json().await?;

        // Save the full raw response
        let _ = tokio::fs::write(
            debug_dir.join("response.json"),
            serde_json::to_string_pretty(&result).unwrap_or_default(),
        ).await;

        // /api/generate uses "response" field (not "message.content")
        let raw_text = result["response"]
            .as_str()
            .unwrap_or("")
            .trim();

        // Extract timing from Ollama response
        let eval_count = result["eval_count"].as_u64().unwrap_or(0);
        let total_duration_ns = result["total_duration"].as_u64().unwrap_or(0);
        let total_duration_ms = total_duration_ns / 1_000_000;

        tracing::info!(
            "🧠 Brain (Ollama) response: {}ms latency, {}ms model time, {} tokens, raw=\"{}\"",
            latency_ms,
            total_duration_ms,
            eval_count,
            &raw_text[..raw_text.len().min(120)]
        );

        // Parse brain response (handles direct JSON, embedded JSON, and raw text)
        match parse_brain_json(raw_text) {
            Some((summary, short_summary, state)) => {
                let _ = tokio::fs::write(
                    debug_dir.join("parsed.json"),
                    serde_json::to_string_pretty(&serde_json::json!({
                        "summary": &summary,
                        "short_summary": &short_summary,
                        "state": &state,
                        "latency_ms": latency_ms,
                        "model_duration_ms": total_duration_ms,
                        "eval_tokens": eval_count,
                    })).unwrap_or_default(),
                ).await;
                Ok((summary, short_summary, state))
            }
            None => {
                let _ = tokio::fs::write(debug_dir.join("error.txt"), "Empty response from brain (Ollama)").await;
                Err("Empty response from brain (Ollama)".into())
            }
        }
    }

    /// Antigravity backend: delegate deep thinking to a brain Antigravity window.
    ///
    /// Flow:
    /// 1. Take a screenshot of the active IDE window via CDP
    /// 2. Write screenshot to `~/.antigravity/bridge/brain/work/{timestamp}/input.jpg`
    /// 3. Send the screenshot path + analysis prompt to the brain window
    /// 4. Poll for `output.txt` in the same directory (500ms intervals, configurable timeout)
    /// 5. Parse JSON from the output and return
    async fn think_deep_via_antigravity(
        &self,
        config: &BrainConfig,
        active_controller: Option<&Arc<dyn crate::ide::controller::IdeController>>,
        brain_controller: Option<&Arc<dyn crate::ide::controller::IdeController>>,
    ) -> Result<(String, String, Option<String>), Box<dyn std::error::Error + Send + Sync>> {
        let brain_ctrl = brain_controller
            .ok_or("Bridge Brain: no brain window controller available. Is the window open?")?;

        let active_ctrl = active_controller
            .ok_or("Bridge Brain: no active IDE controller available for screenshot capture.")?;

        // 1. Capture screenshot of the active IDE window
        let screenshot_base64 = active_ctrl.take_screenshot().await?;

        // 2. Create work directory with timestamp
        let timestamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let work_dir = config.work_dir.join(&config.session_id).join(&timestamp);
        tokio::fs::create_dir_all(&work_dir).await?;

        // 3. Write screenshot as input.jpg
        let screenshot_path = work_dir.join("input.jpg");
        {
            let bytes = tokio::task::spawn_blocking(move || {
                use base64::{Engine as _, engine::general_purpose};
                general_purpose::STANDARD.decode(&screenshot_base64)
            })
            .await
            .map_err(|e| format!("Spawn error: {}", e))?
            .map_err(|e| format!("Base64 error: {}", e))?;
            
            tokio::fs::write(&screenshot_path, bytes).await?;
        }

        tracing::info!(
            "🧠 Brain (Antigravity): screenshot saved to {:?}, sending to brain window",
            screenshot_path
        );

        // 4. Build the detailed analysis prompt
        let context = self.get_context();
        let trimmed_context = if context.len() > 2000 {
            let mut boundary = context.len() - 2000;
            while !context.is_char_boundary(boundary) && boundary < context.len() {
                boundary += 1;
            }
            &context[boundary..]
        } else {
            &context
        };

        let prompt = format!(
r#"You are the Bridge Brain — the reasoning engine of the Antigravity Bridge system.
You are analyzing a live screenshot of a developer's Antigravity IDE workspace.

The screenshot is located at: {}

Your task is to deeply analyze what is happening in the IDE and produce a precise,
actionable summary for the Brigy companion app.

## Analysis Instructions

1. **Identify the active panel**: Is the developer in the code editor, terminal,
   agent chat, file explorer, diff view, or settings?

2. **Determine the current activity**:
   - If in the agent chat: What is the AI agent doing? Is it generating code,
     explaining something, waiting for input, showing an error, or displaying results?
   - If in the terminal: What command is running? Are there errors, test results,
     or build output visible?
   - If in the editor: What language/file is being edited? Are there visible
     diagnostics (red squiggles, warnings)?
   - If in a diff view: Is the user reviewing changes? Accepting or rejecting?

3. **Extract key details**: File names, function names, error messages, test counts,
   build targets, or any other concrete identifiers visible on screen.

4. **Assess the developer's workflow state**: Based on the visual evidence, what
   phase of work is the developer in?

5. **Recent activity context** (from token stream):
<activity_log>
{}
</activity_log>

## Output Format

You MUST write your response to this file: {}

The file content must be ONLY a JSON object — no markdown, no explanation, no preamble:

{{
  "summary": "1-3 sentences describing exactly what is happening. Be specific: mention file names, function names, error messages, test counts, or any concrete details visible.",
  "short_summary": "A very short version of the summary (maximum 20 characters).",
  "state": "ONE of: THINKING, CODING, EDITING, RESEARCHING, PLANNING, TESTS_RUNNING, TESTS_PASSED, TESTS_FAILED, BUILD_SUCCESS, BUILD_ERROR, TASK_COMPLETE, IDLE, AWAITING_USER, ERROR_DETECTED"
}}

State selection guide:
- THINKING: Agent is generating a response, "Generating..." spinner visible
- CODING: New code is being written or generated in the editor
- EDITING: Existing code is being modified, refactored, or reformatted
- RESEARCHING: Web search, documentation lookup, or browsing activity
- PLANNING: Implementation plan, architecture discussion, step-by-step reasoning
- TESTS_RUNNING: Test suite is executing (visible in terminal)
- TESTS_PASSED: Test results show all passing (green checkmarks, "0 failures")
- TESTS_FAILED: Test results show failures (red X, "FAIL", error traces)
- BUILD_SUCCESS: Compilation/build completed successfully
- BUILD_ERROR: Compilation/build failed with errors
- TASK_COMPLETE: Agent has fully finished its task and is waiting for the next request.
- IDLE: No activity — IDE is open but nothing is happening
- AWAITING_USER: Agent is BLOCKED asking for user approval to run a command or make a change. Do NOT use this if the agent has simply finished its task.
- ERROR_DETECTED: Runtime error, crash, exception, or unrecoverable failure visible"#,
            screenshot_path.display(),
            trimmed_context,
            work_dir.join("output.txt").display(),
        );

        // 5. Send prompt to brain window
        brain_ctrl.insert_prompt(&prompt).await?;
        brain_ctrl.trigger_submit().await?;

        tracing::info!("🧠 Brain (Antigravity): prompt sent, polling for output.txt...");

        // 6. Poll for output.txt
        let output_path = work_dir.join("output.txt");
        let poll_interval = std::time::Duration::from_millis(500);
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_secs(config.output_timeout_secs);

        loop {
            if std::time::Instant::now() > deadline {
                tracing::warn!("🧠 Brain (Antigravity): timeout waiting for output.txt after {}s", config.output_timeout_secs);
                return Err(format!(
                    "Bridge Brain timed out after {}s waiting for output",
                    config.output_timeout_secs
                ).into());
            }

            if output_path.exists() {
                // Brief delay to let the file finish writing
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;

                let content = tokio::fs::read_to_string(&output_path).await?;
                let content = content.trim();

                if content.is_empty() {
                    tokio::time::sleep(poll_interval).await;
                    continue;
                }

                tracing::info!("🧠 Brain (Antigravity): output.txt received ({} bytes)", content.len());

                // Parse brain response (handles direct JSON, embedded JSON, and raw text)
                if let Some(result) = parse_brain_json(content) {
                    return Ok(result);
                }
                return Ok((content.to_string(), truncate_short(content, 17), None));
            }

            tokio::time::sleep(poll_interval).await;
        }
    }


}

/// Shared brain instance.
#[allow(dead_code)]
pub type SharedBrain = Arc<Mutex<Brain>>;

#[allow(dead_code)]
pub fn create_brain() -> SharedBrain {
    Arc::new(Mutex::new(Brain::new()))
}
