# Quickstart Guide

Get Antigravity Bridge running in ~10 minutes. This guide covers the common friction points and how to solve them.

---

## Prerequisites

Before cloning, make sure you have these installed:

| Tool | Install | Verify |
|------|---------|--------|
| **Rust** (1.85+) | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh` | `rustc --version` |
| **Node.js** (18+) | [nodejs.org](https://nodejs.org) or `brew install node` | `node --version` |
| **cloudflared** | `brew install cloudflared` | `cloudflared --version` |
| **Antigravity IDE** | [antigravity.dev](https://antigravity.dev) → install to `/Applications/Antigravity.app` | Open it once |

> [!NOTE]
> Antigravity IDE is a VS Code fork. If you're familiar with Cursor or VS Code, you'll feel right at home.

---

## Step 1 — Clone and Install

```bash
git clone https://github.com/mesmacosta/antigravitybridge.git
cd antigravitybridge
npm install
```

This installs the Tauri CLI (`@tauri-apps/cli`) which is the only npm dependency.

---

## Step 2 — Build and Run the Mac App

From the repo root:

```bash
# Development build + run (from repo root)
cd src-tauri && cargo run
```

Or use the convenience script (also from repo root):

```bash
./scripts/build_and_restart.sh
```

> [!IMPORTANT]
> **First build takes 2–3 minutes** — Cargo needs to download and compile ~250 dependencies. Subsequent builds take ~6 seconds. Don't cancel the first build thinking it's stuck.

**What happens on startup:**

1. ⚡ **Menu bar app:** An icon appears in your Mac menu bar (no Dock icon).
2. 🚀 **Auto-Launch IDE:** The bridge checks if Antigravity IDE is running with `--remote-debugging-port` flags. **If not, it automatically launches two windows for you:**
   - **Main Window (port 9001):** Your primary coding window.
   - **Brain Window (port 9000):** A separate, isolated-profile window that acts as the AI reasoning engine.
3. 🧠 **Connects CDP:** The bridge attaches to both IDE windows via Chrome DevTools Protocol.
4. 🌐 **Starts Server:** Starts a local HTTP/WebSocket server on port `8090`.
5. ☁️ **Starts Tunnel:** Automatically spawns a Cloudflare Quick Tunnel (gives you a public HTTPS URL with zero configuration).
6. 📱 **Ready to Pair:** Displays a QR code in the terminal.

> [!WARNING]
> **Port 8090 already in use?** If you get a bind error, kill the stale process:
> ```bash
> lsof -ti :8090 | xargs kill -9 2>/dev/null; echo "Port 8090 freed ✅"
> ```

---

## Step 3 — Trust the Brain Workspace

Because the bridge automatically launched the Brain window pointing to `~/.antigravity/brain` with an isolated user profile, two things need your attention on first launch:

> [!IMPORTANT]
> **Two first-time prompts in the Brain window:**
>
> 1. **"Do you trust the authors of the files in this folder?"** → **Click "Yes, I trust the authors."**
>    If you skip this, the brain cannot write `output.txt` and deep summarization will silently fail.
>
> 2. **Sign in to Antigravity** — Because `--user-data-dir` creates a fresh profile, the Brain window is not logged in. You'll need to sign in to your Antigravity/Cursor account once in this window. This also lets you select a **different AI model** for the brain (e.g. Gemini for reasoning) without affecting your main coding window.

---

## Step 4 — Pair Your Phone (QR Code)

1. Look at your terminal output — you'll see a QR code printed in Unicode characters. (You can also click the **⚡ menu bar icon** to see the QR code in the status popover.)
2. Open your **iPhone Camera** and point it at the QR code.
3. Tap the notification banner that appears → Safari opens the PWA.
4. The PWA automatically generates an ECDSA P-256 key pair and registers securely with the bridge.
5. You're connected! The dashboard shows your live IDE screen.

### Add to Home Screen (Recommended)

For a full-screen, app-like cyberpunk experience:
1. In Safari, tap the **Share** button (□↑).
2. Tap **"Add to Home Screen"** and confirm.
3. Open the new "Antigravity Bridge" app from your iOS home screen.

> [!IMPORTANT]
> **Ephemeral Tunnel Friction:** By default, the bridge uses a free Cloudflare Quick Tunnel (`.trycloudflare.com`). **This URL changes every time you restart the bridge.** Because the PWA's security keys are scoped to the URL (origin), you will need to re-pair (scan a new QR code) each time, unless you set up a Named Tunnel (see Step 5).

---

## Step 5 — Configure a Named Cloudflare Tunnel (Optional but Recommended)

If you want a persistent URL (e.g. `bridge.yourdomain.com`) so your phone stays paired permanently across restarts, set up a named tunnel. This requires a Cloudflare account with a domain on Cloudflare DNS — the free tier is sufficient.

```bash
# 1. Login to Cloudflare (opens browser)
cloudflared tunnel login

# 2. Create a tunnel
cloudflared tunnel create antigravity-bridge

# 3. Route DNS (replace with your domain)
cloudflared tunnel route dns antigravity-bridge bridge.yourdomain.com
```

Then create `~/.cloudflared/config.yml`:

```yaml
tunnel: <TUNNEL_ID>       # from step 2
credentials-file: /Users/<you>/.cloudflared/<TUNNEL_ID>.json

ingress:
  - hostname: bridge.yourdomain.com
    service: http://localhost:8090
  - service: http_status:404
```

Finally, tell the bridge about your hostname by creating `~/.antigravity/bridge/config.json`:

```json
{
  "tunnel_hostname": "bridge.yourdomain.com"
}
```

The bridge reads this config on startup and automatically starts the Named Tunnel + configures CORS for your domain. Once configured, you never have to scan a QR code again (the pairing persists for 30 days).

> [!NOTE]
> **Why does the URL matter for pairing?** The PWA stores its ECDSA private key in the browser's IndexedDB, scoped to the origin (domain). When the URL changes, the browser treats it as a new origin and the old key is inaccessible. A stable Named Tunnel URL means a stable origin, so the key persists.
>
> **Hostname resolution priority:** `AG_TUNNEL_HOSTNAME` env var → `config.json` → `~/.cloudflared/config.yml` auto-detection → ephemeral Quick Tunnel.

---

## Step 6 — Enable Mission Control (Optional)

Mission Control is the AI narration engine that makes the companion feel alive. It monitors your IDE activity and plays audio clips + summaries.

1. On the PWA, tap **🎙️ MC** in the action bar.
2. The button turns green — you'll hear "Mission Control online".
3. As the agent works, Brigy narrates: *"Writing code"*, *"Tests passed"*, *"Build error detected"*.

### Audio Clips

The repo ships with 20 pre-generated MP3 clips in `frontend/audio/`. If you want to regenerate them with a different voice:

```bash
# Using Google Cloud TTS (requires gcloud auth)
pip install google-cloud-texttospeech
python scripts/generate_audio.py

# Or using macOS built-in TTS (works immediately, lower quality)
mkdir -p frontend/audio
for clip in "connected:Mission control online" "thinking:Agent is analyzing" \
  "coding:Writing code" "tests_passed:All tests passed"; do
  name="${clip%%:*}"; text="${clip#*:}"
  say -v Daniel "$text" -o "frontend/audio/${name}.aiff"
  afconvert -f mp4f -d aac "frontend/audio/${name}.aiff" "frontend/audio/${name}.mp3"
  rm "frontend/audio/${name}.aiff"
done
```

> [!TIP]
> **No audio on iPhone?** iOS requires a user gesture to unlock audio playback. Make sure you tap the 🎙️ MC button while the app is in the foreground — the first tap unlocks the audio context.

---

## Step 7 — Choose a Brain Backend (Optional)

The Bridge Brain uses one of two backends for deep summarization:

| Backend | Env Var | Pros | Cons |
|---------|---------|------|------|
| **Antigravity** (default) | `BRAIN_BACKEND=antigravity` | Uses frontier models (Gemini, Claude), vision-capable, fast | Requires a second IDE window |
| **Ollama** | `BRAIN_BACKEND=ollama` | Fully local, no cloud dependency | CPU-only on Intel Macs, 10-18s per cycle |

### Using the default (Antigravity) backend

No extra setup needed — the bridge automatically uses the brain window it launched in Step 2.

### Using Ollama

```bash
brew install ollama
brew services start ollama
ollama pull gemma3:4b

# Then run the bridge with:
BRAIN_BACKEND=ollama cargo run
```

See [BRAIN_BACKENDS_GUIDE.md](BRAIN_BACKENDS_GUIDE.md) for benchmarks and advanced configuration.

---

## Common Friction Points

### "Antigravity IDE running but NOT in debug mode. Restarting..."

**Cause:** You had Antigravity open when you started the bridge, but it wasn't launched with `--remote-debugging-port`. The bridge will **force-quit** your IDE and relaunch it with the correct flags.

**Prevention:** Save your work before starting the bridge, or start the bridge *before* opening the IDE.

### "No Antigravity instances found"

**Cause:** The bridge launched the IDE but CDP isn't responding yet. This can happen if the IDE is still loading.

```bash
# Verify the debug port is active
curl -s http://127.0.0.1:9001/json/version | head -1

# If it fails, fully quit Antigravity (Cmd+Q) and restart the bridge
```

> [!TIP]
> The bridge auto-recovers every 5 seconds — if the IDE starts up late, the bridge will find it automatically without needing a restart.

### "Warning: 'remote-debugging-port' is not in the list of known options"

**This is normal and harmless.** The Antigravity CLI prints this warning, but the flag is correctly passed through to the underlying Electron runtime.

### Bridge starts but phone can't connect

1. **Check the tunnel:** Open the tunnel URL in a desktop browser — you should see the Brigy PWA.
2. **Check cloudflared:** Run `cloudflared --version`. If not found, `brew install cloudflared`.
3. **macOS Firewall:** macOS may block `cloudflared` on first run. Allow it in System Settings → Privacy & Security.

### Brain deep summarization not working

1. **Check the brain workspace is trusted:** Open the brain IDE window — if you still see a "Do you trust?" banner, click "Yes, I trust the authors".
2. **Check the brain window is signed in:** The isolated profile needs its own login.
3. **Check the logs:**
   ```bash
   tail -f ~/.antigravity/bridge/app.log | grep -i brain
   ```

### Pairing expired or "Signature verification failed"

The PWA key pair is origin-scoped. If you switched from a Quick Tunnel to a Named Tunnel (or vice versa), the old keys are on a different origin.

**Fix:** On the PWA, tap "Clear local keys & Re-pair", or delete `~/.antigravity/bridge/pairing.json` on your Mac and restart.

### Port 8090 is in use

```bash
lsof -ti :8090 | xargs kill -9 2>/dev/null; echo "Port 8090 freed ✅"
```

### macOS Gatekeeper blocks the .app bundle

If you build a release bundle (`./scripts/build_and_restart.sh release`) and macOS blocks it:

```bash
# Remove the quarantine flag
xattr -cr "src-tauri/target/release/bundle/macos/Antigravity Bridge.app"
```

Or allow it in System Settings → Privacy & Security → "Open Anyway".

---

## Logs & Debugging

All runtime data is stored under `~/.antigravity/bridge/`:

```
~/.antigravity/bridge/
├── app.log                                    # Main application log
├── pairing.json                               # Saved device pairing (public key + timestamp)
├── debug/
│   └── brain/
│       └── session_20260503_143519/           # One directory per session
│           └── 2026-05-03_14-35-25/           # One sub-directory per 15s brain cycle
│               ├── request.json               # Prompt sent to Ollama
│               ├── response.json              # Full raw Ollama API response
│               ├── parsed.json                # Extracted summary, state, latency, token count
│               └── error.txt                  # Only present on failure
└── brain/
    └── work/
        └── session_20260503_143519/           # One directory per session
            └── 2026-05-03_14-35-25/           # One sub-directory per 15s brain cycle
                ├── input.jpg                  # Screenshot the brain "saw"
                └── output.txt                 # JSON response from the brain window
```

### Application Log

The main log captures all bridge activity — startup, CDP connections, tunnel status, pairing, and brain cycles:

```bash
# Tail the live log
tail -f ~/.antigravity/bridge/app.log

# Search for brain-related entries
grep -i brain ~/.antigravity/bridge/app.log | tail -20

# Search for errors
grep -iE 'error|fail|warn' ~/.antigravity/bridge/app.log | tail -20
```

### Inspecting Brain Decisions

Every 15 seconds, the brain takes a reasoning cycle. You can inspect exactly what it saw and decided:

**For the Ollama backend** (`BRAIN_BACKEND=ollama`):

```bash
# Find the latest brain debug cycle
LATEST_SESSION=$(ls -t ~/.antigravity/bridge/debug/brain/ | head -1)
LATEST_CYCLE=$(ls -t ~/.antigravity/bridge/debug/brain/$LATEST_SESSION/ | head -1)
DEBUG_DIR=~/.antigravity/bridge/debug/brain/$LATEST_SESSION/$LATEST_CYCLE

# See the prompt that was sent
cat $DEBUG_DIR/request.json | python3 -m json.tool

# See the parsed decision (summary, state, latency)
cat $DEBUG_DIR/parsed.json | python3 -m json.tool

# See the raw model response
cat $DEBUG_DIR/response.json | python3 -m json.tool
```

**For the Antigravity backend** (`BRAIN_BACKEND=antigravity`):

```bash
# Find the latest brain work cycle
LATEST_SESSION=$(ls -t ~/.antigravity/bridge/brain/work/ | head -1)
LATEST_CYCLE=$(ls -t ~/.antigravity/bridge/brain/work/$LATEST_SESSION/ | head -1)
WORK_DIR=~/.antigravity/bridge/brain/work/$LATEST_SESSION/$LATEST_CYCLE

# View the screenshot the brain analyzed
open $WORK_DIR/input.jpg

# See the brain's JSON response
cat $WORK_DIR/output.txt | python3 -m json.tool
```

### Cleaning Up Debug Data

Debug traces accumulate over time. Clean them up periodically:

```bash
# Remove all Ollama debug traces
rm -rf ~/.antigravity/bridge/debug/brain/*

# Remove all Antigravity brain work directories
rm -rf ~/.antigravity/bridge/brain/work/*
```

---

## Environment Variables Reference

| Variable | Default | Description |
|----------|---------|-------------|
| `BRAIN_BACKEND` | `antigravity` | Brain backend: `antigravity` or `ollama` |
| `BRAIN_WINDOW` | `brain` | Title of the brain IDE window to look for |
| `BRAIN_TIMEOUT` | `60` | Seconds to wait for brain output |
| `OLLAMA_MODEL` | `gemma3:4b` | Ollama model name (when using Ollama backend) |
| `AG_TUNNEL_HOSTNAME` | *(from config.json or auto-detect)* | Override the tunnel hostname (highest priority) |
| `AG_CORS_ORIGINS` | *(localhost + config.json hostname)* | Additional CORS origins (comma-separated) |
| `RUST_LOG` | *(unset)* | Override log verbosity (e.g. `RUST_LOG=debug`). Note: `antigravity_bridge=debug` is always enabled. |

> [!TIP]
> Instead of environment variables, you can set `tunnel_hostname` in `~/.antigravity/bridge/config.json`.
> The bridge reads it on startup and uses it for both the Named Tunnel and CORS configuration.

---

## Useful Commands

```bash
# Tail logs in real-time
tail -f ~/.antigravity/bridge/app.log

# Check which IDE instances the scanner finds
curl -s http://127.0.0.1:9001/json/list | python3 -m json.tool

# Force re-pair (delete saved pairing)
rm ~/.antigravity/bridge/pairing.json

# Free port 8090
lsof -ti :8090 | xargs kill -9 2>/dev/null

# Verify both IDE debug ports are active
curl -s http://127.0.0.1:9001/json/version | head -1 && echo "Main ✅"
curl -s http://127.0.0.1:9000/json/version | head -1 && echo "Brain ✅"

# View latest brain screenshot (Antigravity backend)
open ~/.antigravity/bridge/brain/work/$(ls -t ~/.antigravity/bridge/brain/work/ | head -1)/$(ls -t ~/.antigravity/bridge/brain/work/$(ls -t ~/.antigravity/bridge/brain/work/ | head -1) | head -1)/input.jpg

# View latest brain decision (Ollama backend)
cat ~/.antigravity/bridge/debug/brain/$(ls -t ~/.antigravity/bridge/debug/brain/ | head -1)/$(ls -t ~/.antigravity/bridge/debug/brain/$(ls -t ~/.antigravity/bridge/debug/brain/ | head -1) | head -1)/parsed.json
```

---

## Next Steps

- 📖 [Architecture Document](ARCHITECTURE.md) — How the system works under the hood
- 🧠 [Brain Backends Guide](BRAIN_BACKENDS_GUIDE.md) — Ollama vs Antigravity backend details
- ⚙️ [Full Setup Guide](SETUP_AND_TESTING_GUIDE.md) — Comprehensive reference for all configuration options
