# Antigravity Bridge

Welcome to the **Antigravity Bridge** repository! This project forms the critical orchestration layer between the Antigravity IDE and the Brigy mobile companion app.

## The Bridge Components

The architecture relies on two key personas coordinating through the Antigravity IDE:

<div align="center">
  <img src="docs/images/architecture.png" alt="Antigravity Bridge Architecture" width="800"/>
</div>

### 🤖 Brigy (Mobile App Companion)
<img src="docs/images/brigy.png" alt="Brigy" width="150" align="right"/>

Brigy is the Progressive Web App (PWA) running on your iPhone. It provides:
- Real-time screencast visibility into your IDE
- Mission Control narration of what the agent is doing
- A chat interface and voice dictation for giving commands
- Cryptographically secure remote control

<br clear="both"/>

### 🧠 Brany (Server Reasoning Engine)
<img src="docs/images/brany.png" alt="Brany" width="150" align="right"/>

Brany (The Bridge Brain) is the Rust-based server that runs on your Mac. It:
- Automates the IDE via the Chrome DevTools Protocol (CDP)
- Provides a secure, zero-trust WebSocket relay via Cloudflare Tunnels
- Acts as the deep reasoning engine, reading screenshots to understand context

<br clear="both"/>

---

## Documentation

For a deep dive into how these components interact securely over the network, check out the comprehensive architecture guide:

- 🚀 **[Quickstart Guide](QUICKSTART.md)**: Get up and running in ~10 minutes — covers common friction points and solutions.
- 📖 **[Architecture Document](ARCHITECTURE.md)**: Network topology, deep thinking protocol, WebSocket event loop, and security model.
- ⚙️ **[Setup and Testing Guide](SETUP_AND_TESTING_GUIDE.md)**: Comprehensive reference for compiling, setting up Cloudflare tunnels, and pairing devices.
- 🧠 **[Brain Backends Guide](BRAIN_BACKENDS_GUIDE.md)**: Information on how the Bridge Brain delegates reasoning to local models (Ollama) or self-referential Antigravity instances.
