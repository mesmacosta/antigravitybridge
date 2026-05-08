# Antigravity Bridge — Architecture Document

The Antigravity Bridge is a two-component system that provides intelligent, AI-powered orchestration of the Antigravity IDE from an iPhone:

1. **🧠 Bridge Brain** — The Rust server codebase. Handles security, IDE control via Chrome DevTools Protocol, and AI-powered reasoning about IDE state through a configurable backend (local Ollama or Antigravity itself).
2. **🌐 Brigy** — The companion Progressive Web App (PWA) running on the iPhone. Provides real-time screencast, chat interface, Mission Control narration, and remote IDE control.

---

## System Overview

![Bridge Architecture](docs/images/architecture.png)

```mermaid
graph TB
    subgraph "Antigravity Bridge"
        subgraph "🧠 Bridge Brain - Rust"
            ROUTER["Axum Server :8090"]
            BRAIN["Brain Module<br/>think_deep()"]
            CONFIG["BrainConfig<br/>BRAIN_BACKEND"]
            WS_H["WebSocket Handler"]
            CDP_MAIN["CDP Controller<br/>(Active IDE)"]
            CDP_BRAIN["CDP Controller<br/>(brain window)"]
        end

        subgraph "🌐 Brigy - PWA"
            MC["Mission Control"]
            CHAT["Chat Interface"]
            SCREEN["Screencast"]
        end
    end

    subgraph "Antigravity IDE"
        IDE["Active Window<br/>(development)"]
        BRAIN_WIN["brain Window<br/>(reasoning)"]
    end

    BRAIN -->|"backend=ollama"| OLLAMA["Ollama<br/>gemma3:4b"]
    BRAIN -->|"backend=antigravity (default)"| CDP_BRAIN
    CDP_BRAIN --> BRAIN_WIN
    CDP_MAIN --> IDE
    MC --> ROUTER
    ROUTER --> BRAIN
```

### Component Roles

| Component | Role | Technology |
|-----------|------|-----------|
| **Bridge Brain** | Server-side logic: security, CDP automation, AI reasoning, WebSocket relay | Rust, Axum, chromiumoxide, Tauri 2.0 |
| **Brigy** | Client-side UI: screencast, chat, Mission Control, voice input | Single-file PWA (HTML/CSS/JS), Web Crypto API |
| **Cloudflare Tunnel** | Encrypted transport layer between iPhone and Mac | `cloudflared` |

---

## Network Topology

```mermaid
graph LR
    subgraph "iPhone"
        PWA["📱 Brigy PWA<br/>(Safari / Home Screen App)"]
        WC["🔐 Web Crypto API<br/>ECDSA P-256 Key"]
        IDB["💾 IndexedDB<br/>Hardware-bound Key Store"]
    end

    subgraph "Internet"
        CF["☁️ Cloudflare Tunnel<br/>HTTPS ↔ localhost:8090"]
    end

    subgraph "Mac (Local Machine)"
        subgraph "Antigravity Bridge.app"
            TRAY["⚡ Menu Bar Icon"]
            POPOVER["Status Popover<br/>(Tauri WebView)"]
            AXUM["Axum Server :8090"]
            WS_S["WebSocket Handler"]
            LAUNCHER["IDE Launcher"]
            PERSIST["Persistence Layer<br/>~/.antigravity/bridge/pairing.json"]
            TUNNEL["Tunnel Manager<br/>~/.cloudflared/config.yml"]
            BRAIN_M["Brain Module<br/>(think_deep, heuristic_summary)"]
        end

        subgraph "Antigravity IDE"
            AG["Electron Process<br/>--remote-debugging-port=9222"]
            CDP_EP["CDP Endpoint<br/>ws://127.0.0.1:9222"]
            BRAIN_W["brain Window<br/>(optional reasoning target)"]
        end
    end

    PWA -->|"HTTPS/WSS"| CF
    CF -->|"HTTP/WS"| AXUM
    AXUM --> WS_S
    WS_S -->|"CDP Protocol"| CDP_EP
    CDP_EP --> AG
    BRAIN_M -->|"CDP Protocol"| BRAIN_W
    LAUNCHER -->|"open --args<br/>--remote-debugging-port=9222"| AG
    TRAY -->|click| POPOVER
    PERSIST -.->|"load on boot"| AXUM
    TUNNEL -.->|"cloudflared tunnel run"| CF
```

---

## How It's Secure

The bridge uses a **zero-trust, hardware-bound** security model. No passwords or tokens are stored long-term — authentication is based on a cryptographic key pair that never leaves the paired device.

### Security Layers

```mermaid
graph TD
    L1["🔒 Layer 1: Transport Encryption<br/>All traffic tunneled through Cloudflare HTTPS/TLS<br/>No plaintext ever touches the internet"]
    L2["📸 Layer 2: Physical Proximity Pairing<br/>One-time QR code scanned in person<br/>Token is consumed after first use"]
    L3["🔑 Layer 3: Hardware-Bound Key<br/>ECDSA P-256 private key generated in iPhone Secure Enclave<br/>Non-exportable — cannot be copied or extracted"]
    L4["✍️ Layer 4: Per-Command Signatures<br/>Every single WebSocket message is signed<br/>Server verifies with the stored public key"]
    L5["⏱️ Layer 5: Replay Protection<br/>Each command includes a timestamp<br/>Messages older than 30 seconds are rejected"]
    L6["🚪 Layer 6: Connection Gate<br/>WebSocket upgrade rejected if no device is paired<br/>Rate-limited registration endpoint"]

    L1 --> L2 --> L3 --> L4 --> L5 --> L6

    style L1 fill:#1a365d,stroke:#3182ce,color:#fff
    style L2 fill:#22543d,stroke:#38a169,color:#fff
    style L3 fill:#553c9a,stroke:#805ad5,color:#fff
    style L4 fill:#744210,stroke:#d69e2e,color:#fff
    style L5 fill:#742a2a,stroke:#e53e3e,color:#fff
    style L6 fill:#1a202c,stroke:#a0aec0,color:#fff
```

### Why It's Safe

| Threat | Mitigation |
|--------|------------|
| **Network sniffing** | All traffic encrypted via Cloudflare TLS tunnel |
| **URL theft** (someone steals the QR code link) | One-time token consumed on first use — cannot be reused |
| **Device impersonation** | ECDSA P-256 private key is generated as **non-exportable** via Web Crypto API — it is hardware-bound to the specific iPhone |
| **Replay attacks** | Timestamps validated within ±30 second window |
| **Unauthenticated access** | WebSocket upgrade returns 403 if no device is paired |
| **Brute force** | Registration endpoint capped at 10 attempts before lockout |
| **Key extraction** | Private key stored in IndexedDB with `extractable: false` — even JavaScript cannot read the raw key bytes |
| **Server compromise** | Server only stores the *public* key — private key never leaves the phone |

### Key Pair Lifecycle

```mermaid
sequenceDiagram
    participant Phone as 📱 iPhone
    participant Server as 🧠 Bridge Brain
    participant Disk as 💾 ~/.antigravity/bridge/

    Note over Phone: First-time pairing
    Phone->>Phone: Generate ECDSA P-256 key pair<br/>(extractable: false)
    Phone->>Phone: Store private key in IndexedDB
    Phone->>Phone: Export public key → base64url
    Phone->>Server: POST /register_device<br/>{public_key, pairing_token}
    Server->>Server: Validate token + P-256 key format
    Server->>Disk: Save public_key + timestamp<br/>to pairing.json (30-day TTL)
    Server-->>Phone: 200 "paired"

    Note over Phone,Server: Subsequent connections (across restarts)
    Phone->>Server: Open WebSocket /ws
    Phone->>Phone: Load private key from IndexedDB
    Phone->>Server: Send signed command<br/>{payload, timestamp, signature}
    Server->>Disk: Load public_key from pairing.json
    Server->>Server: ECDSA.verify(public_key, message, signature)
    Server-->>Phone: Command executed
```

---

## 🧠 Bridge Brain Architecture

The Bridge Brain is the Rust codebase that powers all server-side logic. Its most important "thinking" capability is the **deep summarization** system, which analyzes IDE state and produces rich, context-aware summaries for Brigy's Mission Control.

### Brain Backend Selection

The brain uses a configurable backend for deep reasoning, set via the `BRAIN_BACKEND` environment variable:

```mermaid
graph TD
    REQ["POST /summarize_deep<br/>(from Brigy every 15s)"]
    GUARD["In-flight guard<br/>(AtomicBool)"]
    CONFIG["BrainConfig<br/>BRAIN_BACKEND env var"]

    REQ --> GUARD
    GUARD -->|"already in-flight"| R503["503 Service Unavailable"]
    GUARD -->|"available"| CONFIG

    CONFIG -->|"ollama"| OLLAMA_PATH["think_deep_via_ollama()"]
    CONFIG -->|"antigravity (default)"| AG_PATH["think_deep_via_antigravity()"]

    OLLAMA_PATH --> OLLAMA["Ollama API<br/>localhost:11434"]
    OLLAMA --> RESULT["JSON: {summary, state}"]

    AG_PATH --> SCREENSHOT["Take screenshot<br/>of active IDE"]
    SCREENSHOT --> WRITE["Write input.png<br/>to work dir"]
    WRITE --> CDP_SEND["Send prompt to<br/>brain window"]
    CDP_SEND --> POLL["Poll for output.txt<br/>(500ms intervals)"]
    POLL --> RESULT

    style OLLAMA_PATH fill:#2d3748,stroke:#48bb78,color:#fff
    style AG_PATH fill:#2d3748,stroke:#9f7aea,color:#fff
```

### Bridge Brain Deep Thinking Protocol (Antigravity Backend)

When `BRAIN_BACKEND=antigravity`, the brain delegates reasoning to another Antigravity IDE instance through a file-based protocol:

```mermaid
sequenceDiagram
    participant API as POST /summarize_deep
    participant Brain as Brain Module
    participant FS as ~/.antigravity/bridge/brain/work/
    participant Window as brain Window (CDP)

    API->>Brain: think_deep(tokens, screenshot)
    Brain->>Brain: Take screenshot of active IDE window via CDP
    Brain->>FS: Create dir: {session_id}/{timestamp}/
    Brain->>FS: Write screenshot as "input.jpg"
    Brain->>Window: insert_prompt(path + summarize prompt)
    Brain->>Window: trigger_submit()
    Brain->>FS: Poll for "output.txt" (every 500ms, timeout 60s)
    FS-->>Brain: output.txt contents
    Brain->>Brain: Parse JSON {summary, short_summary, state}
    Brain-->>API: Return (summary, state)
```

### Brain Work Directory Structure

```text
~/.antigravity/bridge/brain/work/
└── {session_id}/
    └── 2026-05-01_13-49-13/
        ├── input.jpg          # Screenshot of active IDE window
        └── output.txt         # Written by brain after processing
```

### Environment Variables

| Variable | Values | Default | Purpose |
|----------|--------|---------|---------|
| `BRAIN_BACKEND` | `antigravity`, `ollama` | `antigravity` | Which reasoning backend to use |
| `OLLAMA_MODEL` | Any model name | `gemma3:4b` | Ollama model for inference |
| `BRAIN_WINDOW` | Window title | `brain` | Antigravity window to use as brain |
| `BRAIN_TIMEOUT` | Seconds | `60` | Max wait for brain output |
| `AG_TUNNEL_HOSTNAME` | Hostname | *(auto-detect)* | Override tunnel hostname |
| `RUST_LOG` | Log directives | `antigravity_bridge=debug` | Control log verbosity |

---

## 🌐 Brigy — Companion Web App

Brigy (formerly "Mobile PWA") is the iPhone companion app that provides real-time visibility and control over the Antigravity IDE.

### Brigy Features

1. **Real-time Screencast** — Live video feed of the IDE via CDP screencast
2. **Remote Touch Input** — Tap on the screencast image to click in the IDE
3. **Chat Interface** — Submit prompts and receive streamed AI responses
4. **Mission Control** — Dual-path AI narration with audio clips and rich summaries
5. **Voice Dictation** — Speak prompts via Web Speech API
6. **Instance Switching** — Switch between multiple open IDE windows

### Mission Control — Dual-Path AI Narration

Two independent loops run in parallel, each optimized for a different latency/intelligence tradeoff:

```mermaid
graph TD
    subgraph "Antigravity IDE - Mac"
        IDE["🖥️ Agent working in IDE"]
        CDP["CDP MutationObserver"]
    end

    subgraph "🧠 Bridge Brain :8090"
        WS["WebSocket relay"]
        FAST_EP["POST /summarize<br/>(heuristic, <1ms)"]
        DEEP_EP["POST /summarize_deep<br/>(Brain, 2-60s)"]
    end

    subgraph "📱 Brigy (iPhone)"
        RECV["Receive token stream"]

        subgraph "⚡ Fast Path (every 500ms)"
            CLASS["State Classifier<br/>(JavaScript regex on tokens)"]
            AUDIO["🔊 Audio Engine<br/>Pre-recorded MP3 clips"]
            BADGE["📊 Companion State Badge"]
        end

        subgraph "🧠 Deep Path (every 15s)"
            SCREENSHOT["📸 Request Brain Summary"]
            SUMMARY["📝 Summary Cards"]
            SPEECH["💬 Robot Speech Bubble<br/>(6s rich text)"]
            STATE_OVR["🎯 Companion State Override"]
        end
    end

    IDE --> CDP --> WS --> RECV
    RECV -->|"debounce 500ms"| CLASS
    CLASS -->|"state change"| AUDIO
    CLASS --> BADGE

    RECV -->|"every 15s"| SCREENSHOT
    SCREENSHOT --> DEEP_EP
    DEEP_EP -->|"JSON: summary, short_summary + state"| SPEECH
    DEEP_EP --> SUMMARY
    DEEP_EP -.->|"state hint"| STATE_OVR
```

| Path | Interval | Engine | Latency | Output |
|------|----------|--------|---------|--------|
| ⚡ **Fast Path** | Every 500ms | Native PWA JavaScript regex | **<1ms** | Companion state + audio clip |
| 🧠 **Deep Path** | Every 15 seconds | Brain (Ollama or Antigravity) | **2–60s** | Rich detailed summary, short companion message + state override |

---

## Mac App Architecture (Tauri 2.0)

The bridge runs as a **macOS menu bar app** — no Dock icon, just a small ⚡ in the top-right menu bar.

### Startup Flow

```mermaid
sequenceDiagram
    participant App as ⚡ Menu Bar App
    participant Launcher as IDE Launcher
    participant IDE as Antigravity IDE
    participant Config as ~/.cloudflared/
    participant Keys as ~/.antigravity/bridge/
    participant Server as Axum :8090
    participant Tunnel as cloudflared
    participant Brain as 🧠 Brain Init

    App->>Launcher: is_ide_running()?
    alt IDE not running
        Launcher->>IDE: open Antigravity.app --args<br/>--remote-debugging-port=9222
        Launcher->>Launcher: Poll CDP until ready (15s timeout)
    else IDE running without debug port
        Launcher->>IDE: osascript "quit"
        Launcher->>IDE: Relaunch with --remote-debugging-port=9222
    else IDE running with debug port
        Note over Launcher: Already good ✅
    end

    App->>Brain: Load BrainConfig from env
    alt BRAIN_BACKEND=antigravity
        Brain->>IDE: Scan for "brain" window
        alt Window found
            Brain->>Brain: Connect CDP controller to brain
        else Window not found
            Note over Brain: ❌ Log error, deep thinking unavailable
        end
    end

    App->>Keys: Load pairing.json
    alt Key found and not expired (< 30 days)
        Note over App: Skip QR code — auto-authenticate
    else No key or expired
        App->>App: Generate pairing secret + QR code
    end

    App->>Server: Bind Axum on :8090
    App->>Config: Read config.yml → detect hostname
    App->>Tunnel: cloudflared tunnel run
    Tunnel-->>App: Tunnel registered ✅

    Note over App: Bridge fully operational
```

### Status Popover

Clicking the ⚡ icon opens a small popover anchored to the top-right of the screen:

```
┌──────────────────────────────────┐
│  ⚡ Antigravity Bridge    v0.1.0 │
│  ─────────────────────────────── │
│                                  │
│  IDE                             │
│  🟢 Running (debug mode)        │
│     › antigravity                │
│     › tiny-tastes-adk            │
│                                  │
│  MOBILE DEVICE                   │
│  🟢 iPhone Connected             │
│                                  │
│  TUNNEL                          │
│  🔵 Active                       │
│    bridge.yourdomain.com         │
│  ─────────────────────────────── │
│  [🔄 Re-scan] [🔓 Unpair] [⏹ Quit] │
└──────────────────────────────────┘
```

The popover auto-hides when it loses focus (native macOS behavior).

---

## Module Map

```mermaid
graph TD
    LIB["lib.rs<br/>Tauri setup: tray icon, popover,<br/>bridge startup, brain init, periodic status"]

    subgraph "server/"
        ROUTER["router.rs<br/>Axum routes: / /status /register_device<br/>/summarize (fast) /summarize_deep (brain) /ws"]
        WS["ws.rs<br/>WebSocket: select! loop, command dispatch"]
        AUTH["auth.rs<br/>ECDSA P-256 signature verification"]
        ST["state.rs<br/>AppState: keys, controller, brain config"]
        PERS["persistence.rs<br/>Disk-based pairing persistence (30-day TTL)"]
        BRAIN_MOD["brain.rs<br/>Bridge Brain: dual-backend deep thinking<br/>(Ollama + Antigravity)"]
        BRAIN_CFG["brain_config.rs<br/>BrainConfig: env var loading,<br/>backend selection"]
    end

    subgraph "ide/"
        CTRL["controller.rs<br/>IdeController trait"]
        CDPm["cdp.rs<br/>CdpController: chromiumoxide"]
        FALL["fallback.rs<br/>EnigoFallbackController"]
    end

    subgraph "network/"
        SCAN["scanner.rs<br/>Probes :9000-9010, :9222 for CDP"]
        TUN["tunnel.rs<br/>Named + ephemeral tunnels, QR code"]
    end

    LAUNCH["ide_launcher.rs<br/>Auto-detect + launch IDE in debug mode"]

    LIB --> LAUNCH
    LIB --> SCAN
    LIB --> TUN
    LIB --> ROUTER
    LIB --> CDPm
    LIB --> PERS
    LIB --> BRAIN_CFG
    ROUTER --> WS
    ROUTER --> AUTH
    ROUTER --> BRAIN_MOD
    BRAIN_MOD --> BRAIN_CFG
    WS --> AUTH
    WS --> ST
    WS --> CDPm
    CDPm --> CTRL
    FALL --> CTRL
```

---

## Persistence Model

All persistent state lives in well-known directories:

| Path | Contents | Purpose |
|------|----------|---------| 
| `~/.antigravity/bridge/pairing.json` | `{public_key, paired_at}` | Device public key (30-day TTL) |
| `~/.antigravity/bridge/app.log` | Structured tracing output | Application log file |
| `~/.antigravity/bridge/debug/brain/` | `{session_id}/...` request/response JSON per cycle | Brain (Ollama) debug traces |
| `~/.antigravity/bridge/debug/screencast/` | Snapshot + screenshot per cycle | Screencast debug snapshots |
| `~/.antigravity/bridge/brain/work/` | `{session_id}/{timestamp}/input.jpg + output.txt` | Brain (Antigravity) work files |
| `~/.cloudflared/config.yml` | Tunnel ID, credentials, hostname | Cloudflare Named Tunnel config |
| `~/.cloudflared/<tunnel-id>.json` | Tunnel credentials | Authentication to Cloudflare edge |

### CLI Flags

| Flag | Effect |
|------|--------|
| `--clean-keys` | Deletes `~/.antigravity/bridge/pairing.json`, forces re-pairing |

---

## Command Signing & Verification

Every WebSocket command is cryptographically signed:

```mermaid
sequenceDiagram
    participant Phone as 📱 Brigy
    participant Server as 🧠 Bridge Brain

    Phone->>Phone: message = payload_bytes || timestamp_bytes
    Phone->>Phone: signature = ECDSA.sign(SHA-256, privateKey, message)
    Note over Phone: Web Crypto hashes internally
    Phone->>Server: {type, data: {text, timestamp, signature}}

    Server->>Server: Decode public_key from base64url
    Server->>Server: Reconstruct message = payload || timestamp
    Server->>Server: Check timestamp within ±30s window
    Server->>Server: Decode signature (try P1363, then DER)
    Server->>Server: verifying_key.verify(message, signature)

    alt ✅ Verified
        Server->>Server: dispatch_command(cmd)
    else ❌ Failed
        Server-->>Phone: {type: "error", data: {message: "..."}}
    end
```

---

## WebSocket Event Loop

The `handle_socket` function uses `tokio::select!` to simultaneously process multiple streams:

```mermaid
graph TD
    subgraph "tokio::select! loop"
        A["receiver.next()"] -->|Mobile Command| B["Deserialize MobileCommand"]
        B --> C["verify_command()"]
        C -->|Valid| D["dispatch_command()"]
        C -->|Invalid| E["Send Error to phone"]

        F["token_rx.recv()"] -->|Token from CDP| G["Send TokenUpdate to phone"]
        H["screencast_rx.recv()"] -->|Frame from CDP| I["Send ScreencastFrame to phone"]
    end

    D -->|SubmitPrompt| J["ctrl.insert_prompt() → ctrl.trigger_submit()"]
    D -->|ClickAction| K["ctrl.click_action()"]
    D -->|SwitchInstance| L["Drop old controller → reconnect → init_streaming()"]
    D -->|GetSnapshot| M["ctrl.get_snapshot()"]
```

> **Critical design note:** The `RwLock` guard is never held across `.await` points. The `Arc<dyn IdeController>` is cloned out of the lock, the guard is dropped, and then async CDP operations proceed without blocking other handlers.

---

## CDP Integration Points

The `CdpController` interfaces with the running IDE through Chrome DevTools Protocol:

| Operation | CDP Method | DOM Target |
|-----------|-----------|------------|
| **Insert Prompt** | `page.evaluate()` → `document.execCommand('insertText')` | `[data-lexical-editor="true"]` |
| **Trigger Submit** | `page.evaluate()` → `button.click()` or `KeyboardEvent('Enter')` | `button[aria-label="Send"]`, `button.send-button` |
| **Click Action** | `page.evaluate()` → JS text-based button search | `button[aria-label="Accept"]`, text content search |
| **Get Snapshot** | `page.evaluate()` → `chat.innerHTML` | `.chat-messages`, `.conversation-container` |
| **Token Streaming** | `page.event_listener<EventConsoleApiCalled>` | MutationObserver → `console.debug("__ANTIGRAVITY_TOKEN__:...")` |

### Token Streaming Pipeline

```mermaid
graph LR
    A["IDE DOM Mutation"] --> B["MutationObserver<br/>(injected JS)"]
    B --> C["console.debug<br/>('__ANTIGRAVITY_TOKEN__:...')"]
    C --> D["CDP EventConsoleApiCalled"]
    D --> E["Filter: type==Debug<br/>prefix==__ANTIGRAVITY_TOKEN__"]
    E --> F["mpsc::Sender"]
    F --> G["tokio::select! rx.recv()"]
    G --> H["ServerEvent::TokenUpdate"]
    H --> I["WebSocket → Brigy"]
```

---

## Data Flow Summary

```mermaid
graph TB
    subgraph "Brigy (Phone)"
        TOUCH["👆 User types prompt"]
        SIGN["🔐 Sign with ECDSA P-256"]
        RENDER["📺 Render streamed tokens"]
    end

    subgraph "Network"
        WSS["WSS via Cloudflare"]
    end

    subgraph "Bridge Brain"
        VERIFY["✅ Verify signature"]
        CDP_CMD["🎯 Execute via CDP"]
        OBSERVE["👁️ MutationObserver captures tokens"]
        STREAM["📡 Stream back to Brigy"]
    end

    subgraph "IDE Side"
        LEXICAL["📝 Lexical Editor"]
        AI["🤖 AI Agent processes"]
        DOM["🔤 DOM mutations"]
    end

    TOUCH --> SIGN --> WSS --> VERIFY --> CDP_CMD --> LEXICAL
    LEXICAL --> AI --> DOM --> OBSERVE --> STREAM --> WSS --> RENDER
```

---

## File Reference

| File | Purpose |
|------|---------|
| **Mac App (src-tauri/)** | |
| [lib.rs](src-tauri/src/lib.rs) | Tauri entry point: tray icon, popover, bridge startup, brain init |
| [ide_launcher.rs](src-tauri/src/ide_launcher.rs) | Auto-detect and launch IDE with debug port |
| [status.html](ui/status.html) | Menu bar popover UI |
| **Server** | |
| [router.rs](src-tauri/src/server/router.rs) | HTTP routes, device registration, brain endpoints |
| [ws.rs](src-tauri/src/server/ws.rs) | WebSocket handler, command dispatch |
| [auth.rs](src-tauri/src/server/auth.rs) | ECDSA verification, replay protection |
| [state.rs](src-tauri/src/server/state.rs) | Shared application state (includes brain config) |
| [persistence.rs](src-tauri/src/server/persistence.rs) | Disk-based key persistence (30-day TTL) |
| **Bridge Brain** | |
| [brain.rs](src-tauri/src/server/brain.rs) | Brain module: dual-backend deep thinking (Ollama + Antigravity) + heuristic summarization |
| [brain_config.rs](src-tauri/src/server/brain_config.rs) | BrainConfig: env var loading, backend selection |
| **IDE** | |
| [cdp.rs](src-tauri/src/ide/cdp.rs) | Chrome DevTools Protocol controller |
| [controller.rs](src-tauri/src/ide/controller.rs) | IdeController trait |
| [fallback.rs](src-tauri/src/ide/fallback.rs) | OS-level input emulation (enigo) |
| **Network** | |
| [scanner.rs](src-tauri/src/network/scanner.rs) | CDP port scanner |
| [tunnel.rs](src-tauri/src/network/tunnel.rs) | Named + ephemeral tunnels, QR code |
| **Brigy (Companion App)** | |
| [index.html](frontend/index.html) | PWA: crypto, WebSocket, voice, Mission Control, dark UI |
| [generate_audio.py](scripts/generate_audio.py) | Pre-generates MP3 clips via Google Cloud TTS |
| `frontend/audio/*.mp3` | Pre-recorded narration clips (~15 files, ~200KB) |
