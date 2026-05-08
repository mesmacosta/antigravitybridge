# Setup and Running Guide: Antigravity Bridge

This guide covers everything you need to build, run, and configure the Antigravity Bridge Mac App (Bridge Brain + Brigy) — from installing prerequisites to generating Mission Control audio clips and pairing your iPhone.

---

## 1. Prerequisites

### 1.1 Rust Toolchain

The bridge is written in Rust (edition 2024). Install via rustup:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Verify:
```bash
rustc --version   # Should be 1.85+
cargo --version
```

### 1.2 Node.js + npm

Tauri CLI is installed via npm. You need Node.js 18+:

```bash
node --version   # Should be 18+
npm --version
```

### 1.3 Tauri CLI

Install the Tauri CLI (it's already in `devDependencies`):

```bash
cd /path/to/antigravity
npm install
```

### 1.4 Cloudflare Tunnel (`cloudflared`)

The bridge uses Cloudflare to expose your local server over HTTPS (required for iOS mic, WebSocket, etc.).

**Install on macOS:**
```bash
brew install cloudflared
```

**Verify:**
```bash
cloudflared --version
# Should print: cloudflared version 2026.x.x
```

### 1.5 Antigravity IDE

The IDE should be installed at:
```
/Applications/Antigravity.app
```

> **Note:** The bridge automatically launches two IDE instances: port `9001` (main development window) and port `9000` (brain reasoning window). You don't need to start them manually.

### 1.6 Ollama & Gemma (Local AI Engine — Optional)

The Bridge Brain can use Google's Gemma models via Ollama for local AI summarization. This is the `BRAIN_BACKEND=ollama` mode. If you use the default `BRAIN_BACKEND=antigravity` instead, Ollama is not required.

**Install Ollama:**
```bash
brew install ollama
```

**Start the Ollama Background Service:**
```bash
brew services start ollama
```

**Pull the Gemma 4 Vision Model (required for Deep Path):**

The `e4b` model (~2.7GB) supports multimodal input — it can read IDE screenshots to understand what the agent is doing visually:
```bash
ollama pull gemma4:e4b
```

> **Why `e4b`?** The Deep Path captures a screenshot of the Antigravity IDE via CDP every 15 seconds and sends it to Gemma 4 for visual reasoning. The `e4b` variant (4B effective parameters) is the smallest Gemma 4 model that supports image input. Text-only models like `gemma4:2b` cannot process screenshots.

**Verify it's working:**
```bash
ollama run gemma4:e4b
```

Once you see the `>>>` prompt, type `/bye` to exit. The model is now cached and Ollama is quietly servicing API requests at `http://localhost:11434`. The bridge sets `keep_alive: 30m` so the model stays warm in memory during your session.

---

## 2. Cloudflare Named Tunnel Setup (One-Time)

If you own a domain (e.g., `yourdomain.com`), set up a persistent Named Tunnel so your phone always connects to the same URL. If you don't have a domain, the bridge will use a random Cloudflare Quick Tunnel URL that changes every restart.

### 2.1 Login to Cloudflare

```bash
cloudflared tunnel login
```

This opens a browser — select your Cloudflare zone (domain).

### 2.2 Create the Tunnel

```bash
cloudflared tunnel create antigravity-bridge
```

This creates a credentials file at `~/.cloudflared/<TUNNEL_ID>.json`.

### 2.3 Configure DNS

```bash
cloudflared tunnel route dns antigravity-bridge bridge.yourdomain.com
```

### 2.4 Create Config File

Create `~/.cloudflared/config.yml`:

```yaml
tunnel: <TUNNEL_ID>
credentials-file: /Users/<you>/.cloudflared/<TUNNEL_ID>.json

ingress:
  - hostname: bridge.yourdomain.com
    service: http://localhost:8090
  - service: http_status:404
```

Replace `<TUNNEL_ID>` with the ID from step 2.2, and `<you>` with your username.

Finally, save your hostname in the bridge config so CORS and tunnel routing work automatically:

```json
// ~/.antigravity/bridge/config.json
{
  "tunnel_hostname": "bridge.yourdomain.com"
}
```

> The bridge reads `config.json` on startup. No environment variable needed.

---

## 3. Building the Mac App

### 3.1 Development Build (fast, unoptimized)

```bash
cd src-tauri
cargo build
```

First build takes ~2-3 minutes (downloads + compiles all dependencies). Subsequent builds take ~5-20 seconds.

### 3.2 Release Build (optimized .app bundle)

```bash
npm run build
```

This creates the built macOS application bundle at:
```
src-tauri/target/release/bundle/macos/Antigravity Bridge.app
```

**To launch your newly built app:**
1. Double-click the `Antigravity Bridge` icon in Finder at this location.
2. OR launch it securely from your terminal via:
```bash
open "src-tauri/target/release/bundle/macos/Antigravity Bridge.app"
```

For permanent installation, you can drag the `.app` bundle into your `/Applications/` folder.

### 3.3 Running in Development

```bash
cd src-tauri
cargo run
```

Or using the npm script:
```bash
npm run dev
```

**What happens on startup:**

1. ⚡ Menu bar icon appears (no Dock icon)
2. 🖥️ The bridge checks if Antigravity IDE is running with `--remote-debugging-port=9001` (main) and `--remote-debugging-port=9000` (brain)
   - If not running → launches it automatically
   - If running without debug port → quits and relaunches with the flag
3. 🔌 Connects to the IDE via Chrome DevTools Protocol (CDP)
4. 📂 Loads saved device pairing from `~/.antigravity/pairing.json` (if exists)
5. 🌐 Starts the HTTP server on port 8090
6. ☁️ Starts the Cloudflare tunnel (named or ephemeral)
7. 📱 Displays a QR code in the terminal (if no device is paired yet)
8. ✅ Prints "Bridge fully operational"

### 3.4 Build & Restart Script

For rapid iteration during development, use the convenience script that builds, kills any running instance, and relaunches:

```bash
# Debug build (fast ~6s, frontend served from disk)
./scripts/build_and_restart.sh

# Release build (full .app bundle with bundled frontend)
./scripts/build_and_restart.sh release
```

| Mode | Command | Build Tool | Output | Frontend |
|------|---------|-----------|--------|----------|
| **Debug** | `./scripts/build_and_restart.sh` | `cargo build` | Bare binary | Served from `frontend/` on disk |
| **Release** | `./scripts/build_and_restart.sh release` | `npm run build` (`tauri build`) | `.app` bundle + `.dmg` | Bundled inside `.app` |

The script will gracefully stop any running Antigravity Bridge instance before launching the new build.

### 3.5 Clicking the Menu Bar Icon

Click the ⚡ icon in the top-right of your Mac's menu bar to see the status popover:

- **IDE** — Shows if the IDE is running in debug mode and lists open windows
- **Mobile** — Shows if an iPhone is connected. If not paired, a **QR code** is displayed that you can scan with your iPhone camera to pair instantly
- **Tunnel** — Shows the active tunnel URL
- **Buttons** — Re-scan for IDE instances, View logs, Unpair device (regenerates QR), Quit

---

## 4. Pairing Your iPhone

### 4.1 First-Time Pairing

1. Start the bridge (see step 3.3)
2. A QR code appears in the terminal output
3. Open **Camera** on your iPhone and scan the QR code
4. Safari opens the PWA at `https://bridge.yourdomain.com#token=...` (or the auto-generated Quick Tunnel URL)
5. Tap **"Add to Home Screen"** (Share → Add to Home Screen) for a native app experience
6. The PWA generates a **hardware-bound ECDSA P-256 key pair** and registers with the bridge. See the security details below.
7. The public key is sent to the bridge and stored at `~/.antigravity/pairing.json`
8. You're connected! The dashboard shows live IDE windows

### 4.2 Subsequent Connections

After pairing, the device is remembered for **30 days**. Just open the PWA — it auto-reconnects without needing to scan the QR code again.

### 4.3 Re-Pairing

If you need to re-pair (new phone, expired key):

```bash
# Option 1: From the menu bar popover
Click ⚡ → "🔓 Unpair" → restart bridge

# Option 2: Delete the pairing file
rm ~/.antigravity/pairing.json
---

### 4.4 Private Key Security — Deep Dive

#### How the key is generated

The PWA calls the **Web Crypto API** to generate an ECDSA P-256 key pair:

```javascript
const keyPair = await crypto.subtle.generateKey(
  { name: "ECDSA", namedCurve: "P-256" },
  false,  // ← extractable: false — THIS IS THE CRITICAL FLAG
  ["sign", "verify"]
);
```

The `extractable: false` parameter means the browser's crypto engine generates the key inside a **protected memory region**. The raw private key bytes are never exposed to JavaScript — not through `crypto.subtle.exportKey()`, not through the debugger, not through any API. The only operation available is `crypto.subtle.sign()`.

#### Where the key is stored

The `CryptoKey` object (an opaque handle, not raw bytes) is stored in the browser's **IndexedDB** database, scoped to the PWA's origin (your tunnel hostname):

```
IndexedDB
└── bridge.yourdomain.com
    └── database: "antigravity-keys"
        └── objectStore: "keyPair"
            └── { privateKey: CryptoKey, publicKey: CryptoKey }
```

On iOS Safari, IndexedDB data is backed by **SQLite files** in the app's sandboxed container:
```
/var/mobile/Containers/Data/Application/<UUID>/Library/WebKit/WebsiteData/IndexedDB/
```

This directory is:
- **Encrypted at rest** by iOS full-disk encryption (tied to the device passcode)
- **Sandboxed** — no other app can access it
- **Not included in iCloud backups** (WebKit storage is excluded by default)
- **Not accessible via USB** unless the device is jailbroken

#### What actions clear the key

| Action | Key Destroyed? | Notes |
|--------|---------------|-------|
| **Clear Safari Website Data** (Settings → Safari → Clear History and Data) | ✅ Yes | Wipes all IndexedDB for all origins |
| **Clear data for specific site** (Settings → Safari → Advanced → Website Data → Edit) | ✅ Yes | Wipes IndexedDB for your tunnel origin only |
| **Delete PWA from Home Screen** | ✅ Yes | iOS deletes all associated storage |
| **Factory reset / erase device** | ✅ Yes | Everything is wiped |
| **Close Safari / reboot phone** | ❌ No | IndexedDB persists across sessions |
| **iOS automatic storage eviction** | ⚠️ Possible | If device is critically low on storage, iOS *may* evict non-persistent IndexedDB data (rare in practice for Home Screen PWAs) |
| **Force-close the PWA** | ❌ No | Storage persists |
| **Update iOS** | ❌ No | Storage survives OS updates |

> **Recovery if key is cleared:** Just scan the QR code again (or delete `~/.antigravity/pairing.json` on the Mac and restart to get a new QR code). A new key pair is generated and re-paired.

#### Can the key be hijacked?

| Attack Vector | Risk | Why |
|--------------|------|-----|
| **JavaScript on the same origin** | ⚠️ Medium | JS running on your tunnel origin *can* call `sign()` with the stored key, but **cannot read the raw key bytes**. Since the PWA is self-contained (served from the bridge, no third-party scripts), this is controlled. |
| **XSS (cross-site scripting)** | 🔒 Low | The PWA has no user-generated content, no external script tags, and all input is sanitized. An attacker would need to compromise the bridge server itself. |
| **Man-in-the-middle** | 🔒 None | All traffic goes through Cloudflare's TLS tunnel. Certificate pinning is handled by Cloudflare. |
| **Another website/origin** | 🔒 None | IndexedDB is **origin-scoped**. No other website can read your tunnel origin's database. |
| **Another app on the phone** | 🔒 None | iOS sandboxing prevents any app from accessing Safari/WebKit storage of another. |
| **Physical access (unlocked phone)** | ⚠️ Medium | Someone with an unlocked phone could open the PWA and send commands. Mitigation: iOS Face ID / passcode protects the phone itself. |
| **Physical access (locked phone)** | 🔒 None | iOS full-disk encryption protects all storage when locked. |
| **Stolen `pairing.json` from Mac** | 🔒 None | `pairing.json` only contains the **public key**. An attacker cannot sign commands without the private key on the phone. |
| **Replay attack** | 🔒 None | Every command includes a timestamp. The bridge rejects any command older than ±30 seconds. |
| **Jailbroken device** | ⚠️ High | A jailbroken device could theoretically inspect WebKit's internal SQLite databases. However, `extractable: false` keys are stored as opaque blobs — the raw key material may still be protected by the Secure Enclave on newer iPhones (implementation varies by WebKit version). |

#### Summary

The private key is **never exposed as raw bytes** to any layer of the software stack. It exists only as an opaque handle inside WebKit's crypto engine. The only operations possible with it are `sign()` and `verify()`. Even if an attacker gains full JavaScript execution on the same origin, they cannot extract the key — they could only sign messages while the page is open, which is equivalent to the user being physically present.

---

## 5. Mission Control — Audio Narration Setup

Mission Control is the AI narration feature that plays audio clips and shows summaries as the agent works.

### 5.1 Generate Audio Clips

The bridge comes with a script to generate ~15 short MP3 clips using Google Cloud Text-to-Speech.

#### Prerequisites

```bash
# Install Python dependency
pip install google-cloud-texttospeech

# Authenticate with Google Cloud
gcloud auth application-default login
```

> You need a Google Cloud project with the **Text-to-Speech API** enabled. [Enable it here](https://console.cloud.google.com/apis/library/texttospeech.googleapis.com).

#### Run the Script

```bash
python scripts/generate_audio.py
```

**Output:**
```
🎙️  Generating 15 audio clips...
📂 Output: /path/to/antigravity/frontend/audio
🗣️  Voice: en-US-Neural2-J (male, calm)

  ✅ connected.mp3 (12,345 bytes) — "Mission control online. Bridge connected."
  ✅ thinking.mp3 (8,901 bytes) — "Agent is analyzing the problem."
  ✅ coding.mp3 (6,789 bytes) — "Writing code."
  ...

🎉 Done! 15 clips generated (145,678 bytes total)
```

The clips are saved to `frontend/audio/` and served by the bridge at `/audio/*.mp3`.

#### Voice Configuration

The default voice is **en-US-Neural2-J** (male, calm, NASA mission control style). You can customize the voice in `scripts/generate_audio.py`:

| Parameter | Default | Options |
|-----------|---------|---------|
| Voice | `en-US-Neural2-J` | Any Neural2 or Studio voice from [Google Cloud TTS voices](https://cloud.google.com/text-to-speech/docs/voices) |
| Speaking rate | `0.95` | 0.25 to 4.0 (lower = slower) |
| Pitch | `-2.0` | -20.0 to 20.0 (lower = deeper) |

#### Without Google Cloud (Manual Alternative)

If you don't have Google Cloud access, you can generate clips using any TTS service (ElevenLabs, macOS `say`, etc.) and save them as MP3 files in `frontend/audio/` with these filenames:

```
connected.mp3      disconnected.mp3    thinking.mp3
coding.mp3          editing.mp3         tests_running.mp3
tests_passed.mp3    tests_failed.mp3    build_success.mp3
build_error.mp3     researching.mp3     planning.mp3
task_complete.mp3   idle.mp3            error_detected.mp3
```

**Quick macOS alternative (lower quality, but works immediately):**
```bash
mkdir -p frontend/audio
for clip in "connected:Mission control online" "thinking:Agent is analyzing" \
  "coding:Writing code" "tests_running:Running tests" \
  "tests_passed:All tests passed" "tests_failed:Tests failed" \
  "build_success:Build succeeded" "build_error:Build error detected" \
  "idle:Agent is idle" "task_complete:Task complete" \
  "researching:Researching" "planning:Planning the approach" \
  "editing:Making edits" "disconnected:Connection lost" \
  "error_detected:Error detected"; do
  name="${clip%%:*}"
  text="${clip#*:}"
  say -v Daniel "$text" -o "frontend/audio/${name}.aiff"
  afconvert -f mp4f -d aac "frontend/audio/${name}.aiff" "frontend/audio/${name}.mp3"
  rm "frontend/audio/${name}.aiff"
done
echo "✅ All clips generated with macOS TTS"
```

### 5.2 Using Mission Control

1. Open the PWA on your iPhone
2. Tap **🎙️ MC** in the action bar
3. The button turns green — Mission Control is active
4. As the agent works, you'll hear audio narration:
   - *"Writing code."* — when the agent starts coding
   - *"Running tests."* — when tests start
   - *"All tests passed."* / *"Tests failed."* — when tests finish
   - *"Build succeeded."* / *"Build error detected."* — build results
5. Summary cards appear in the chat feed every ~45 seconds with a text summary of what the agent is doing
6. Tap **🎙️ MC ●** again to disable

---

## 6. File Layout

```
antigravity/
├── frontend/
│   ├── index.html          # Brigy PWA (crypto, WebSocket, Mission Control, voice)
│   ├── icon-180.png         # Apple touch icon
│   └── audio/               # Pre-generated MP3 clips (after running generate_audio.py)
│       ├── connected.mp3
│       ├── coding.mp3
│       └── ...
├── scripts/
│   └── generate_audio.py   # Google Cloud TTS audio generation
├── ui/
│   └── status.html          # Menu bar popover UI
├── src-tauri/
│   ├── Cargo.toml           # Rust dependencies
│   ├── build.rs             # Tauri build script
│   ├── tauri.conf.json      # Tauri config (menu bar, icons, permissions)
│   ├── capabilities/
│   │   └── default.json     # Tauri permission manifest
│   ├── icons/               # App icons (32x32, 128x128, icns, ico)
│   └── src/
│       ├── main.rs          # Entry point → lib::run()
│       ├── lib.rs           # Tauri setup: tray, popover, bridge startup, brain init
│       ├── ide_launcher.rs  # Auto-detect/launch IDE with debug port
│       ├── ide/
│       │   ├── controller.rs  # IdeController trait
│       │   ├── cdp.rs         # Chrome DevTools Protocol controller
│       │   └── fallback.rs    # OS-level input emulation (enigo)
│       ├── server/
│       │   ├── router.rs      # HTTP routes + /summarize + /summarize_deep + /audio
│       │   ├── ws.rs          # WebSocket handler
│       │   ├── auth.rs        # ECDSA signature verification
│       │   ├── state.rs       # Shared app state (includes brain config)
│       │   ├── persistence.rs # Device pairing persistence
│       │   ├── brain.rs       # Bridge Brain: dual-backend deep thinking
│       │   └── brain_config.rs # Brain configuration (env var loading)
│       └── network/
│           ├── scanner.rs     # CDP port scanner
│           └── tunnel.rs      # Cloudflare tunnel management
├── package.json             # npm scripts (tauri dev, tauri build)
├── ARCHITECTURE.md          # Full system architecture with diagrams
└── BRAIN_BACKENDS_GUIDE.md  # Brain backends guide (Ollama + Antigravity)
```

---

## 7. Persistent State

| File | Purpose | TTL |
|------|---------|-----|
| `~/.antigravity/bridge/pairing.json` | Paired device public key + timestamp | 30 days |
| `~/.cloudflared/config.yml` | Named tunnel configuration | Permanent |
| `~/.cloudflared/<id>.json` | Tunnel credentials | Permanent |

## 8. Logs & Debug Data

All runtime data is stored under `~/.antigravity/bridge/`:

```
~/.antigravity/bridge/
├── app.log                          # Main application log (structured tracing output)
├── pairing.json                     # Saved device pairing (public key + timestamp)
├── debug/
│   ├── brain/                       # Brain (Ollama) debug traces
│   │   └── 2026-04-25_13-35-19/     # One directory per 15s cycle (timestamp)
│   │       ├── request.json         # Prompts sent to model
│   │       ├── response.json        # Full raw API response
│   │       ├── parsed.json          # Extracted summary, state, latency, token count
│   │       └── error.txt            # Only present on failure
│   └── screencast/                  # Screencast debug snapshots
│       └── 2026-04-25_13-35-19/
│           ├── snapshot.txt         # HTML snapshot of IDE state
│           ├── decision.json        # Agent evaluation result
│           └── screenshot.jpg       # IDE screenshot at time of debug
└── brain/
    └── work/                        # Brain (Antigravity) work directory
        └── 2026-04-25_13-35-19/
            ├── input.png            # Screenshot sent to brain
            └── output.txt           # Response from brain
```

**Useful commands:**
```bash
# View the latest brain debug cycle
ls -lt ~/.antigravity/bridge/debug/brain/ | head -5

# Check what the brain saw and returned
cat ~/.antigravity/bridge/debug/brain/$(ls -t ~/.antigravity/bridge/debug/brain/ | head -1)/parsed.json

# Tail the main app log in real time
tail -f ~/.antigravity/bridge/app.log

# Clean up old debug traces
rm -rf ~/.antigravity/bridge/debug/brain/*

# Check brain work directory (Antigravity backend)
ls -lt ~/.antigravity/bridge/brain/work/ | head -5
```

---

## 9. Troubleshooting

### Bridge won't start
```bash
# Check if another process is using port 8090
lsof -i :8090

# Kill any stale cloudflared processes
killall cloudflared
```

### IDE not detected (or "Warning: 'remote-debugging-port' is not in the list...")
If you run `antigravity --remote-debugging-port=9001` but the scanner still reports `No Antigravity instances found`, this usually happens for two reasons:

1. **Antigravity is already running**: The CLI command delegates to the already-running instance and exits without applying the debug port flag. **Solution:** Fully quit Antigravity (`Cmd+Q`) before running the command.
2. **Port conflict**: Another browser or process is already using the port. **Solution:** The scanner checks ports 9000-9010 and 9222. Run it with an alternative port:
   ```bash
   antigravity --remote-debugging-port=9000
   ```

*(Note: The CLI warning `'remote-debugging-port' is not in the list of known options` is completely normal and harmless. The flag is still correctly passed down to Electron.)*

```bash
# Verify the IDE is running with debug port
curl http://127.0.0.1:9001/json/version

# If empty or error, ensure you fully quit the app first, then launch manually:
open /Applications/Antigravity.app --args --remote-debugging-port=9000
```

### QR code doesn't appear
The QR code only shows when no device is paired. If you've previously paired:
```bash
# Force re-pairing
rm ~/.antigravity/bridge/pairing.json
# Then restart the bridge
```

### Audio clips don't play on iPhone
- You must tap **🎙️ MC** while the page is in the foreground (iOS requires user gesture)
- Check that `frontend/audio/*.mp3` files exist
- Open Safari Dev Tools → check Console for audio errors

### Tunnel not connecting
```bash
# Check if cloudflared is installed
which cloudflared

# Test a manual tunnel
cloudflared tunnel --url http://127.0.0.1:8090

# Verify DNS (for named tunnels)
nslookup bridge.yourdomain.com
```

---

## 10. Environment Variables

| Variable | Purpose | Example |
|----------|---------|---------|
| `AG_TUNNEL_HOSTNAME` | Override the tunnel hostname (highest priority) | `bridge.yourdomain.com` |
| `RUST_LOG` | Control log verbosity | `antigravity_bridge=debug` |
| `BRAIN_BACKEND` | Brain reasoning backend | `antigravity` (default) or `ollama` |
| `OLLAMA_MODEL` | Ollama model name | `gemma3:4b` |
| `BRAIN_WINDOW` | Antigravity window for brain | `brain` |
| `BRAIN_TIMEOUT` | Max wait for brain output (seconds) | `60` |
| `AG_CORS_ORIGINS` | Additional CORS origins (comma-separated) | `https://custom.example.com` |

> **Tip:** Set `tunnel_hostname` in `~/.antigravity/bridge/config.json` instead of using env vars.

---

## 11. Quick Start (TL;DR)

```bash
# 1. Clone and enter the project
cd /path/to/antigravity

# 2. Install Tauri CLI
npm install

# 3. Generate audio clips (optional but recommended)
pip install google-cloud-texttospeech
gcloud auth application-default login
python scripts/generate_audio.py

# 4. Build and run
cd src-tauri && cargo run

# 5. Scan the QR code with your iPhone camera
# 6. Add to Home Screen for PWA experience
# 7. Tap 🎙️ MC to enable Mission Control narration
```

## 11 Helpers
```bash
lsof -ti :8090 | xargs kill -9 2>/dev/null; echo "Port 8090 freed ✅"
```