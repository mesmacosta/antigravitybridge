use async_trait::async_trait;

/// Trait abstracting all IDE manipulation operations.
/// Implemented by `CdpController` (primary) and `EnigoFallbackController` (degraded).
/// This allows swapping the underlying engine without touching command dispatch logic.
#[async_trait]
pub trait IdeController: Send + Sync + std::fmt::Debug {
    /// Insert a text prompt into the IDE agent's input field.
    async fn insert_prompt(
        &self,
        prompt: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Insert an image (Base64 JPEG/PNG) into the IDE agent's input field simulating a paste.
    async fn insert_image(
        &self,
        base64_data: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Trigger the Submit / Send button in the agent panel.
    async fn trigger_submit(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Click a named action button (e.g. "accept", "reject", "stop").
    async fn click_action(
        &self,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Read the current chat/agent panel DOM content as HTML text.
    async fn get_snapshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;

    /// Capture a full screenshot of the IDE window and return it as a Base64-encoded JPEG string.
    async fn take_screenshot(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;

    /// Toggle continuous screen streaming via CDP.
    async fn set_screencast(
        &self,
        active: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Evaluate arbitrary JavaScript in the IDE's browser context and return the result as a string.
    /// Used by the narrator for Gemini Nano summarization via Chrome's Prompt API.
    async fn evaluate_js(
        &self,
        js: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;

    /// Check if the controller is currently connected and operational.
    async fn is_connected(&self) -> bool;

    /// Dispatch a mouse event at relative viewport coordinates (0.0–1.0).
    /// `action` is one of: "click", "move", "down", "up".
    async fn dispatch_mouse(
        &self,
        rel_x: f64,
        rel_y: f64,
        action: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Initialize event streaming (e.g., catching UI mutation events) back over mpsc channels.
    /// `token_tx` carries DOM mutation / chat token updates.
    /// `screencast_tx` carries raw base64 JPEG screencast frames (kept separate to avoid starvation).
    /// `generation` is the current streaming generation — tasks stop if it changes.
    /// `state` is shared app state for reading the current generation.
    async fn init_streaming(
        &self,
        token_tx: tokio::sync::mpsc::Sender<String>,
        screencast_tx: tokio::sync::mpsc::Sender<String>,
        generation: u64,
        state: crate::SharedState,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}
