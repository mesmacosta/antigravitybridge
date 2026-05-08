use super::controller::IdeController;
use async_trait::async_trait;
use chromiumoxide::{Browser, Page};
use futures::StreamExt;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Primary IDE controller using Chrome DevTools Protocol via chromiumoxide.
/// Connects to an already-running Antigravity/VS Code instance at the given debug port.
pub struct CdpController {
    /// Keep the browser handle alive — dropping it kills the CDP transport.
    _browser: Browser,
    page: Page,
    /// Last known viewport dimensions from screencast metadata (width, height).
    viewport_size: Arc<RwLock<(f64, f64)>>,
}

impl std::fmt::Debug for CdpController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdpController")
            .field("connected", &true)
            .finish()
    }
}

impl CdpController {
    /// Connect to a specific CDP page target within a debug port.
    ///
    /// If `target_id` is `Some`, connect to that exact page.
    /// If `None`, pick the first workbench page found (startup behavior).
    pub async fn connect_to_target(
        debug_port: u16,
        target_id: Option<&str>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Log available targets for debugging
        Self::log_available_targets(debug_port).await;

        // Connect at browser level — this is what chromiumoxide expects
        let browser_ws_url = Self::discover_browser_ws_url(debug_port).await?;
        tracing::info!("CDP connecting to browser: {}", browser_ws_url);

        let (browser, mut handler) = Browser::connect(&browser_ws_url).await?;

        // Spawn the CDP event handler loop in background.
        // This processes Target.targetCreated events that populate pages().
        tokio::spawn(async move {
            while let Some(event) = handler.next().await {
                let _ = event;
            }
        });

        // Retry pages() — the handler needs time to discover targets after connect.
        let mut page = None;
        for attempt in 1..=20 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;

            if let Ok(pages) = browser.pages().await {
                tracing::debug!(
                    "CDP pages() attempt {}: found {} pages",
                    attempt,
                    pages.len()
                );

                for p in pages {
                    if let Ok(Some(url)) = p.url().await {
                        let url_str: &str = url.as_ref();
                        if !url_str.contains("workbench.html")
                            || url_str.contains("workbench-jetski")
                        {
                            continue;
                        }

                        // If caller requested a specific target, match by ID
                        if let Some(tid) = target_id {
                            let page_tid: &str = p.target_id().as_ref();
                            if page_tid != tid {
                                continue;
                            }
                            tracing::info!(
                                "CDP matched target {} -> {}",
                                tid,
                                url_str
                            );
                        }

                        tracing::info!("CDP found workbench page: {}", url_str);
                        page = Some(p);
                        break;
                    }
                }
                if page.is_some() {
                    break;
                }
            }
        }

        let page = page.ok_or(
            "Could not find the main Antigravity workbench page after 20 retries (3s). \
             Is the IDE window open?",
        )?;

        tracing::info!("CDP connected to IDE page successfully");

        Ok(Self {
            _browser: browser,
            page,
            viewport_size: Arc::new(RwLock::new((1920.0, 1080.0))), // initial guess, updated by screencast
        })
    }

    /// Get the browser-level WebSocket debugger URL from /json/version.
    async fn discover_browser_ws_url(
        port: u16,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let url = format!("http://127.0.0.1:{}/json/version", port);
        let resp: serde_json::Value = reqwest::get(&url).await?.json().await?;
        let ws_url = resp["webSocketDebuggerUrl"]
            .as_str()
            .ok_or("webSocketDebuggerUrl not found in /json/version response")?
            .to_string();
        Ok(ws_url)
    }

    /// Log all available CDP targets for diagnostics.
    async fn log_available_targets(port: u16) {
        let url = format!("http://127.0.0.1:{}/json", port);
        match reqwest::get(&url).await {
            Ok(resp) => match resp.json::<Vec<serde_json::Value>>().await {
                Ok(targets) => {
                    tracing::debug!("CDP targets on port {}:", port);
                    for t in &targets {
                        tracing::debug!(
                            "  - type={} title={:?} url={:?}",
                            t["type"].as_str().unwrap_or("?"),
                            t["title"].as_str().unwrap_or("?"),
                            t["url"].as_str().unwrap_or("?"),
                        );
                    }
                }
                Err(e) => tracing::warn!("Failed to parse /json targets: {}", e),
            },
            Err(e) => tracing::warn!("Failed to query /json: {}", e),
        }
    }

    /// Inject a MutationObserver into the IDE DOM to push token updates
    /// over the CDP connection instead of polling.
    pub async fn inject_mutation_observer(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let script = r#"
            (function() {
                if (window.__antigravityObserver) return;

                // Antigravity uses .jetski-scrollable-element for the chat area
                const chatContainer = document.querySelector('.jetski-scrollable-element');
                if (!chatContainer) {
                    console.warn('[Antigravity Bridge] Chat container not found');
                    return;
                }

                window.__antigravityObserver = new MutationObserver((mutations) => {
                    const updates = mutations
                        .filter(m => {
                            if (m.type !== 'childList' && m.type !== 'characterData') return false;
                            // Ensure the mutation actually belongs to the chat container
                            return m.target === chatContainer || (m.target.closest && m.target.closest('.jetski-scrollable-element'));
                        })
                        .map(m => ({
                            type: m.type,
                            text: m.target.textContent?.substring(0, 500) || ''
                        }));

                    if (updates.length > 0) {
                        console.debug('__ANTIGRAVITY_TOKEN__:' + JSON.stringify(updates));
                    }
                });

                // SEC-9: Bind specifically to document.body instead of the volatile chatContainer.
                // If the IDE's internal React engine completely destroys and rehydrates the chat tree,
                // our observer will safely survive on the organic document body and continue streaming!
                window.__antigravityObserver.observe(document.body, {
                    childList: true,
                    subtree: true,
                    characterData: true
                });

                console.log('[Antigravity Bridge] MutationObserver vertically injected to document root');
            })();
        "#;
        self.page.evaluate(script).await?;
        Ok(())
    }
}

#[async_trait]
impl IdeController for CdpController {
    async fn insert_prompt(
        &self,
        prompt: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Step 1: Focus the correct (visible) Lexical editor and clear it.
        // There are TWO editors in the DOM; we must target the visible one.
        let insert_script = format!(
            r#"
            (function() {{
                const editors = document.querySelectorAll('[data-lexical-editor="true"]');
                const visible = Array.from(editors).find(e => e.offsetParent !== null)
                    || editors[editors.length - 1];
                if (!visible) throw new Error('No Lexical editor found');
                visible.focus();

                // Clear existing content within this editor only
                const sel = window.getSelection();
                const range = document.createRange();
                range.selectNodeContents(visible);
                sel.removeAllRanges();
                sel.addRange(range);
                document.execCommand('delete', false, null);

                // Insert the payload natively via DOM to avoid CDP Input.insertText serde crash
                document.execCommand('insertText', false, {});
                
                return 'focused and inserted';
            }})()
            "#,
            serde_json::to_string(prompt)?
        );
        self.page.evaluate(insert_script).await?;

        tracing::debug!(
            "CDP: Inserted prompt via document.execCommand ({} chars)",
            prompt.len()
        );
        Ok(())
    }

    async fn insert_image(
        &self,
        base64_data: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // SEC: Validate that this is actually a data URL before interpolating into JS.
        // A malformed string containing " or \ could break the JS string literal.
        if !base64_data.starts_with("data:image/") {
            return Err("Invalid image data: must be a data:image/* URL".into());
        }
        // Reject any characters that could break the JS string interpolation.
        // Valid base64 data URLs only contain: A-Z a-z 0-9 + / = : ; , -
        if base64_data.contains('"') || base64_data.contains('\\') || base64_data.contains('\'') {
            return Err("Invalid image data: contains disallowed characters".into());
        }

        // Construct a JS function that converts the Base64 dataURL to a File,
        // and dispatches a 'paste' ClipboardEvent on the Lexical editor.
        let upload_script = format!(
            r#"
            (async function() {{
                try {{
                    const dataUrl = "{}";
                    const res = await fetch(dataUrl);
                    const blob = await res.blob();
                    const file = new File([blob], "mobile_photo.jpg", {{ type: blob.type }});

                    const dt = new DataTransfer();
                    dt.items.add(file);

                    const editor = document.querySelector('[data-lexical-editor="true"]');
                    if (!editor) return 'failed: no editor found to paste into';

                    editor.focus();

                    const pasteEvent = new ClipboardEvent("paste", {{
                        clipboardData: dt,
                        bubbles: true,
                        cancelable: true
                    }});

                    editor.dispatchEvent(pasteEvent);
                    return 'ok:pasted';
                }} catch (e) {{
                    return 'error:' + e.message;
                }}
            }})()"#,
            base64_data
        );

        let result = self.page.evaluate(upload_script).await?;
        let status = result.into_value::<String>().unwrap_or_default();
        tracing::info!("CDP: Insert image result: {}", status);

        if status.starts_with("failed") || status.starts_with("error") {
            return Err(status.into());
        }

        Ok(())
    }

    async fn trigger_submit(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Antigravity's submit button has text "Submit" and is disabled when
        // the editor is empty. We find it by text content.
        let click_script = r#"
            (function() {
                // Find Submit button by text content
                let submitBtn = Array.from(document.querySelectorAll('button'))
                    .find(b => b.textContent.trim() === 'Submit');

                if (submitBtn && !submitBtn.disabled) {
                    submitBtn.click();
                    return 'ok:clicked';
                }

                // Fallback: simulate Enter key in the editor
                const editor = document.querySelector('[data-lexical-editor="true"]');
                if (editor) {
                    editor.dispatchEvent(new KeyboardEvent('keydown', {
                        key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true, composed: true
                    }));
                    return 'ok:enter';
                }

                return 'failed:no submit button or editor found';
            })()
        "#;
        let result = self.page.evaluate(click_script).await?;
        let status = result.into_value::<String>().unwrap_or_default();
        tracing::debug!("CDP: Submit result: {}", status);
        Ok(())
    }

    async fn click_action(
        &self,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Use JavaScript-based text matching instead of invalid CSS pseudo-selectors.
        // querySelector doesn't support :has-text(), so we use Array.from(...).find().
        let script = format!(
            r#"
            (function() {{
                const action = {};
                // Try aria-label and data-testid first (reliable)
                let btn = document.querySelector(
                    `[role="button"][aria-label*="${{action}}" i], button[aria-label*="${{action}}" i], [data-testid*="${{action.toLowerCase()}}" i]`
                );
                // Fallback: search by visible text content, classes, or title
                if (!btn) {{
                    const elements = Array.from(document.querySelectorAll('button, a, [role="button"], [class*="btn" i], [class*="button" i], [class*="cursor-pointer" i]'));
                    
                    // CRITICAL: Filter out invisible elements to prevent clicking hidden screen boundaries or artifacts
                    // Apply a height cap to defend against layout elements wrapping entire chat nodes.
                    let visibleElements = elements.filter(b => b.offsetWidth > 0 && b.offsetHeight > 0 && b.offsetHeight < 150);
                    
                    // Reverse document order to prioritize the *newest* buttons at the bottom of the chat stream
                    visibleElements.reverse();

                    // Prioritize explicit button types over generic tailwind divs (stable sort preserves our reversed time order)
                    visibleElements.sort((a, b) => {{
                        const score = (el) => (el.tagName === 'BUTTON' ? 2 : 0) + (el.getAttribute('role') === 'button' ? 1 : 0);
                        return score(b) - score(a);
                    }});

                    btn = visibleElements.find(b => {{

                        const txt = b.textContent.trim().toLowerCase();
                        // Deep text search: look specifically at the element's DIRECT text to avoid wrapper bleed.
                        const directText = Array.from(b.childNodes)
                            .filter(n => n.nodeType === 3)
                            .map(n => n.textContent)
                            .join('').trim().toLowerCase();

                        const attr = (b.getAttribute('title') || b.getAttribute('aria-label') || b.getAttribute('data-tooltip-id') || '').toLowerCase();
                        const className = (b.className || '').toLowerCase();
                        
                        const lower = action.toLowerCase();
                        if (txt === lower || directText === lower) return true;

                        // Antigravity fallback semantics if icon-only or unique text labels
                        if (lower === 'accept' && (className.includes('approve') || attr.includes('approve') || className.includes('accept') || attr.includes('accept') || txt === 'accept all' || directText.includes('accept'))) return true;
                        if (lower === 'reject' && (className.includes('cancel') || attr.includes('cancel') || className.includes('reject') || attr.includes('reject') || txt === 'reject all' || directText.includes('reject'))) return true;
                        if (lower === 'stop' && (className.includes('stop') || attr.includes('stop') || className.includes('halt') || attr.includes('cancel'))) return true;
                        if (lower === 'swap_model' && (className.includes('model') || attr.includes('model') || className.includes('swap'))) return true;
                        if (lower === 'retry' && (className.includes('retry') || attr.includes('retry') || className.includes('refresh') || className.includes('reload'))) return true;
                        
                        return false;
                    }});
                }}
                if (btn) {{
                    btn.click();
                    if (action === 'swap_model') {{
                        setTimeout(() => {{
                            const options = Array.from(document.querySelectorAll('[role="menuitemradio"], [role="option"]'));
                            if (options.length > 0) {{
                                const currentIndex = options.findIndex(o => o.getAttribute('aria-checked') === 'true' || o.getAttribute('aria-selected') === 'true');
                                const nextIndex = (currentIndex + 1) % options.length;
                                options[nextIndex].click();
                            }}
                        }}, 100);
                    }}
                }} else {{
                    console.warn('Action button not found: ' + action);
                    return 'not_found';
                }}
            }})()
            "#,
            serde_json::to_string(action)?
        );
        self.page.evaluate(script).await?;
        tracing::debug!("CDP: Clicked action '{}'", action);
        Ok(())
    }

    async fn get_snapshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        // SEC-8: Sanitize snapshot to avoid leaking sensitive content.
        // Try multiple selectors for the Antigravity chat area.
        let script = r#"
            (function() {
                // Try multiple selectors in order of specificity
                const selectors = [
                    '.jetski-scrollable-element',
                    '.antigravity-agent-side-panel',
                    '[class*="agent-convo"]',
                    '[class*="bg-ide-chat"]',
                    '[class*="chat"]',
                ];

                let chat = null;
                for (const sel of selectors) {
                    chat = document.querySelector(sel);
                    if (chat) break;
                }

                if (!chat) {
                    // Last resort: grab the largest scrollable container
                    const candidates = document.querySelectorAll('[class*="overflow-auto"]');
                    for (const c of candidates) {
                        if (c.children.length > 2 && (!chat || c.scrollHeight > chat.scrollHeight)) {
                            chat = c;
                        }
                    }
                }

                if (!chat) return '<div style="padding:10px;color:#ff4757;">No chat found</div>';

                // Extract only meaningful text and images, skip UI fluff
                const ignoreTexts = [
                    'content_copy', 'thumb_up', 'thumb_down', 'account_circle', 'mic', 'send', 
                    'Add content', 'Model names'
                ];
                
                const blocks = Array.from(chat.querySelectorAll('p, pre, code, span, img, div'));
                const cleanNodes = [];
                const seenText = new Set();
                
                for (const el of blocks) {
                    if (el.closest('[data-lexical-editor], button, select, [class*="dropdown"], [class*="model-selector"]')) {
                        continue; // Skip the input editor and model selectors
                    }

                    if (el.tagName === 'IMG') {
                        cleanNodes.push({ type: 'img', src: el.src, alt: el.alt || '' });
                        continue;
                    }
                    
                    // Take elements that directly contain text and no block-level children
                    const isLeafText = Array.from(el.childNodes).some(n => n.nodeType === 3 && n.textContent.trim().length > 0) &&
                                       !el.querySelector('div, p, ul, table');
                    
                    if (isLeafText) {
                        const text = el.textContent.trim();
                        
                        // Filter out empty text, material icons, and exact duplicates
                        // Also filter out obvious model names or UI text artifacts
                        if (text.length > 0 && !ignoreTexts.includes(text) && !seenText.has(text) &&
                            !text.toLowerCase().includes('gemini 3.') && !text.toLowerCase().includes('claude 3.') &&
                            !text.startsWith('NewGenerate with')) {
                            
                            seenText.add(text);
                            cleanNodes.push({ type: 'text', text: text, tag: el.tagName });
                        }
                    }
                }
                
                // Just take the last 15 elements to make it short, clean, and auto-scrolled
                const recentNodes = cleanNodes.slice(-15);
                
                let outHtml = '<div style="display:flex;flex-direction:column;gap:8px;font-family:sans-serif;">';
                for (const n of recentNodes) {
                    if (n.type === 'img') {
                        outHtml += '<img src="' + n.src + '" alt="' + n.alt + '" style="max-width:100%;border-radius:8px;border:1px solid #333;" />';
                    } else if (n.tag === 'PRE' || n.tag === 'CODE') {
                        outHtml += '<pre style="background:#1a1a28;padding:8px;border-radius:6px;overflow-x:auto;"><code>' + n.text.replace(/</g, "&lt;").replace(/>/g, "&gt;") + '</code></pre>';
                    } else {
                        outHtml += '<div style="line-height:1.4;">' + n.text.replace(/</g, "&lt;").replace(/>/g, "&gt;") + '</div>';
                    }
                }
                outHtml += '</div>';
                
                return outHtml;
            })()
        "#;
        let result = self.page.evaluate(script).await?;
        let html = result
            .into_value::<String>()
            .unwrap_or_else(|_| "<div>Snapshot extraction failed</div>".into());
        Ok(html)
    }

    async fn take_screenshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        use chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat;
        use chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotParams;

        let params = CaptureScreenshotParams::builder()
            .format(CaptureScreenshotFormat::Jpeg)
            .quality(50) // High compression to save bandwidth on WebSocket
            .build();

        let screenshot = self.page.execute(params).await?;
        Ok(screenshot.data.clone().into())
    }

    async fn set_screencast(
        &self,
        active: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use chromiumoxide::cdp::browser_protocol::page::StartScreencastFormat;
        use chromiumoxide::cdp::browser_protocol::page::StartScreencastParams;
        use chromiumoxide::cdp::browser_protocol::page::StopScreencastParams;

        if active {
            tracing::info!("📺 CDP: Starting screencast (JPEG Q30, 800x800, every frame)");
            let params = StartScreencastParams::builder()
                .format(StartScreencastFormat::Jpeg)
                .quality(30) // Very low quality for realtime WS streaming
                .max_width(800) // Constrain width
                .max_height(800) // Constrain height
                .every_nth_frame(1) // Every composited frame
                .build();
            self.page.execute(params).await?;
            tracing::info!("📺 CDP: StartScreencast command acknowledged by Chromium");
        } else {
            tracing::info!("📺 CDP: Stopping screencast");
            let params = StopScreencastParams {};
            self.page.execute(params).await?;
        }

        Ok(())
    }

    async fn is_connected(&self) -> bool {
        self.page.evaluate("1 + 1").await.is_ok()
    }

    async fn evaluate_js(
        &self,
        js: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let result = self.page.evaluate(js).await?;
        let value = result
            .into_value::<String>()
            .unwrap_or_else(|_| "null".to_string());
        Ok(value)
    }

    async fn dispatch_mouse(
        &self,
        rel_x: f64,
        rel_y: f64,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use chromiumoxide::cdp::browser_protocol::input::{
            DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
        };

        let (vw, vh) = *self.viewport_size.read().await;
        let x = rel_x * vw;
        let y = rel_y * vh;

        tracing::debug!(
            "🖱️ dispatch_mouse: action={}, rel=({:.3},{:.3}), viewport=({:.0},{:.0}), abs=({:.1},{:.1})",
            action,
            rel_x,
            rel_y,
            vw,
            vh,
            x,
            y
        );

        match action {
            "click" => {
                // Press + release at the same position
                let press = DispatchMouseEventParams::builder()
                    .r#type(DispatchMouseEventType::MousePressed)
                    .x(x)
                    .y(y)
                    .button(MouseButton::Left)
                    .click_count(1)
                    .build()
                    .unwrap();
                self.page.execute(press).await?;

                let release = DispatchMouseEventParams::builder()
                    .r#type(DispatchMouseEventType::MouseReleased)
                    .x(x)
                    .y(y)
                    .button(MouseButton::Left)
                    .click_count(1)
                    .build()
                    .unwrap();
                self.page.execute(release).await?;
            }
            "move" => {
                let params = DispatchMouseEventParams::builder()
                    .r#type(DispatchMouseEventType::MouseMoved)
                    .x(x)
                    .y(y)
                    .build()
                    .unwrap();
                self.page.execute(params).await?;
            }
            "down" => {
                let params = DispatchMouseEventParams::builder()
                    .r#type(DispatchMouseEventType::MousePressed)
                    .x(x)
                    .y(y)
                    .button(MouseButton::Left)
                    .click_count(1)
                    .build()
                    .unwrap();
                self.page.execute(params).await?;
            }
            "up" => {
                let params = DispatchMouseEventParams::builder()
                    .r#type(DispatchMouseEventType::MouseReleased)
                    .x(x)
                    .y(y)
                    .button(MouseButton::Left)
                    .click_count(1)
                    .build()
                    .unwrap();
                self.page.execute(params).await?;
            }
            other => {
                return Err(format!("Unknown mouse action: {}", other).into());
            }
        }

        Ok(())
    }

    async fn init_streaming(
        &self,
        token_tx: tokio::sync::mpsc::Sender<String>,
        screencast_tx: tokio::sync::mpsc::Sender<String>,
        generation: u64,
        state: crate::SharedState,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Force Chromium to emit a fresh screencast keyframe immediately for the new connection
        let _ = self.set_screencast(false).await;
        self.set_screencast(true).await?;

        self.inject_mutation_observer().await?;

        // chromiumoxide::cdp::js_protocol::runtime::EventConsoleApiCalled
        // Let's listen to the console.debug events.
        let mut console_events = self
            .page
            .event_listener::<chromiumoxide::cdp::js_protocol::runtime::EventConsoleApiCalled>()
            .await
            .map_err(|e| format!("Failed to get console listener: {:?}", e))?;

        let state_for_tokens = state.clone();
        let gen_for_tokens = generation;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = token_tx.closed() => {
                        tracing::debug!("Token stream receiver dropped via select, stopping listener");
                        break;
                    }
                    opt = console_events.next() => {
                        let Some(event) = opt else { break };
                        // Check if this task is still current
                        if state_for_tokens.read().await.streaming_generation != gen_for_tokens {
                            tracing::debug!("Token listener task (gen {}) is stale, stopping", gen_for_tokens);
                            break;
                        }
                        if event.r#type == chromiumoxide::cdp::js_protocol::runtime::ConsoleApiCalledType::Debug
                            && let Some(arg) = event.args.first()
                            && let Some(value) = &arg.value
                            && let Some(s) = value.as_str()
                            && s.starts_with("__ANTIGRAVITY_TOKEN__:")
                        {
                            let content = s.replace("__ANTIGRAVITY_TOKEN__:", "");
                            if token_tx.send(content).await.is_err() {
                                tracing::debug!("Token stream receiver dropped during send, stopping listener");
                                break;
                            }
                        }
                    }
                }
            }
        });

        use chromiumoxide::cdp::browser_protocol::page::EventScreencastFrame;

        // Listen for Screencast frames on a dedicated channel
        let mut screencast_events = self
            .page
            .event_listener::<EventScreencastFrame>()
            .await
            .map_err(|e| format!("Failed to get screencast listener: {:?}", e))?;

        let page_clone = self.page.clone();
        let viewport_for_task = self.viewport_size.clone();

        tokio::spawn(async move {
            tracing::info!("📺 Screencast event listener task started (gen {}), waiting for frames...", generation);
            loop {
                tokio::select! {
                    _ = screencast_tx.closed() => {
                        tracing::info!("Screencast receiver dropped via select, stopping screencast listener");
                        use chromiumoxide::cdp::browser_protocol::page::StopScreencastParams;
                        let _ = page_clone.execute(StopScreencastParams {}).await;
                        break;
                    }
                    opt = screencast_events.next() => {
                        let Some(event) = opt else { break };
                        // Check if this task is still the current generation
                        if state.read().await.streaming_generation != generation {
                            tracing::info!("📺 Screencast listener (gen {}) is stale, stopping", generation);
                            // Stop the screencast at the CDP level
                            use chromiumoxide::cdp::browser_protocol::page::StopScreencastParams;
                            let _ = page_clone.execute(StopScreencastParams {}).await;
                            break;
                        }
        
                        // Update viewport dimensions from frame metadata for coordinate mapping
                        {
                            let mut vp = viewport_for_task.write().await;
                            *vp = (event.metadata.device_width, event.metadata.device_height);
                        }
                        tracing::debug!(
                            "📺 Screencast frame received: session_id={}, data_len={}",
                            event.session_id,
                            AsRef::<str>::as_ref(&event.data).len()
                        );
                        // Instantly acknowledge the frame so Chromium sends the next one
                        let ack = chromiumoxide::cdp::browser_protocol::page::ScreencastFrameAckParams::builder()
                            .session_id(event.session_id)
                            .build()
                            .unwrap(); // Cannot fail since session_id is provided
                        let _ = page_clone.execute(ack).await;
        
                        // Send the base64 frame through the dedicated screencast channel
                        let b64: String = event.data.clone().into();
                        match screencast_tx.try_send(b64) {
                            Ok(_) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                // Drop frame to maintain realtime latency
                                tracing::trace!("Screencast frame dropped (backpressure)");
                            }
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                tracing::info!("Screencast receiver dropped, stopping listener");
                                use chromiumoxide::cdp::browser_protocol::page::StopScreencastParams;
                                let _ = page_clone.execute(StopScreencastParams {}).await;
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok(())
    }
}
