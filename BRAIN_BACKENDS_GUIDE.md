# Brain Backends — Local Inference Guide

> Configuration and benchmarks for the Bridge Brain's inference backends.
> The brain supports two backends: **Antigravity** (default) and **Ollama**.

## Backend Selection

Set the `BRAIN_BACKEND` environment variable before starting the bridge:

| Backend | Env Value | Description |
|---------|-----------|-------------|
| **Antigravity** (default) | `BRAIN_BACKEND=antigravity` | Delegates reasoning to another Antigravity window. Requires a window named `brain` (configurable via `BRAIN_WINDOW`). |
| **Ollama** | `BRAIN_BACKEND=ollama` | Local LLM via Ollama (gemma3:4b). No external dependencies beyond Ollama. |

---

## Backend 1: Ollama

### System Specifications

| Component | Details |
|-----------|---------|
| **CPU** | Intel Core i7-1068NG7 @ 2.30GHz (Ice Lake, 4C/8T) |
| **RAM** | 32 GB DDR4 |
| **GPU** | Intel Iris Plus Graphics (1536 MB dynamic VRAM) |
| **OS** | macOS (Intel x86_64) |
| **Ollama** | v0.21.2 (`brew install ollama`) |

> [!IMPORTANT]
> This is an **Intel Mac**, not Apple Silicon. There is **no unified memory** and
> **no Metal GPU acceleration** for Ollama. All inference runs on **CPU only** (`vram=0MB`).

### Benchmark Results

All tests run with `stream: false`, `temperature: 0.1`, text-only (no vision/images).

#### Model Comparison (60 tokens, same prompt)

| Model | Size | Duration | Tokens/sec | Response Text | Verdict |
|-------|------|----------|-----------|---------------|---------|
| **gemma3:4b** | 3.3 GB | **18s** | ~3.3 tok/s | ✅ Valid JSON | **✅ Selected** |
| gemma4:e2b | 5.2 GB | ~85s | ~3.5 tok/s | ❌ Empty (Thought process cut off cutoff) | ❌ Too slow (85s) |
| gemma4:e4b | 9.6 GB | 60s+ (timeout) | ~1 tok/s | ✅ Valid (when it completes) | ❌ Too slow |
| gemma4:e4b (vision+schema) | 9.6 GB | 88-120s+ | ~0.4 tok/s | ✅ Valid JSON | ❌ Way too slow |

#### Cold Start vs Warm Inference

| Scenario | gemma3:4b | gemma4:e4b |
|----------|-----------|------------|
| **Cold start** (model not loaded) | ~24s | 60s+ |
| **Warm** (model in RAM) | ~10-18s | 60s+ |
| **Minimal prompt** ("hi", 3 tokens) | ~6s | ~28s |

### Key Decisions & Rationale

#### 1. Default Model: `gemma3:4b`

**Why not gemma4?**
- `gemma4:e4b` (9.6GB) exceeds comfortable CPU inference bounds — every request takes 60-120s
- `gemma4:e2b` (5.2GB) is a **reasoning model** (it generates invisible `<think>` blocks before answering). While it generates ~3.5 tokens/sec, it needs ~300 tokens to finish thinking. With our `num_predict: 60`, it gets cut off in the middle of a thought, producing an **empty response**. If given `num_predict: 300`, it takes **85 seconds** — way too slow.
- `gemma3:4b` (3.3GB) fits comfortably in RAM alongside the IDE, doesn't need to overthink, and returns valid JSON in 10-18s

**Configuration:** Set `OLLAMA_MODEL=gemma4:e2b` (or any model) env var to override.

#### 2. Text-Only Inference (No Vision)

We removed screenshot/vision processing entirely:
- Vision inference with `gemma4:e4b` took **88-120s** on CPU — unusable
- Even with 800px downscaled images (~30KB), vision was 3-4x slower than text-only
- The activity log captured via CDP provides sufficient context for state classification
- **Result:** 10-18s per cycle vs 120s+

#### 3. No JSON Schema Constraint

Ollama's `format` schema (for structured JSON output) adds **constrained decoding** overhead:
- With schema: ~88s for 36 tokens (constrained sampling is very slow on CPU)
- Without schema: ~18s for 60 tokens (free generation + manual JSON extraction)
- We parse JSON from the response text, with fallback extraction for markdown-wrapped JSON

#### 4. Single In-Flight Request Guard

The frontend polls every 15 seconds, but inference takes 10-18s:
- Without a guard, requests queue up behind each other in Ollama's single-threaded inference
- Second request waits for first to complete → cascading timeouts
- **Fix:** An `AtomicBool` guard returns 503 immediately if another request is in-flight

#### 5. Server-Side Model Warmup

On bridge startup, a background task sends a minimal 1-token request to pre-load the model:
- Eliminates the 6-15s cold-start penalty on the first real request
- Uses `keep_alive: "30m"` to keep the model in RAM for 30 minutes between requests
- **Only runs when `BRAIN_BACKEND=ollama`** — skipped for Antigravity backend

---

## Backend 2: Antigravity (Default Self-Referential Brain)

When `BRAIN_BACKEND=antigravity`, the bridge delegates deep thinking to another Antigravity IDE window. This allows the bridge to use the full power of whatever AI model is configured in that Antigravity instance (including frontier models like Claude, GPT-4, Gemini, etc.).

### How It Works

1. The bridge looks for a window titled `brain` (or whatever `BRAIN_WINDOW` is set to)
2. At startup, it connects a separate CDP controller to this window
3. When `think_deep` is called:
   - Takes a screenshot of the active IDE window
   - Writes it to `~/.antigravity/bridge/brain/work/{timestamp}/input.png`
   - Sends a detailed analysis prompt to the `brain` window
   - Polls for `output.txt` in the same directory
   - Parses JSON from the output and returns it

### Setup

To prevent the `brain` window from syncing its AI model selection with your day-to-day coding window, you should run it as an isolated process.

1. **Start your main coding window** normally.


```bash
antigravity --remote-debugging-port=9001
```

2. **Start the brain window** via your terminal with an isolated profile and a different debug port:
   ```bash
   antigravity ~/.antigravity/brain --remote-debugging-port=9000 --user-data-dir=$HOME/.antigravity/bridge-profile
   ```
   *(Note: Because this is an isolated profile, you will need to log into your Antigravity/Cursor account once here. You can now select a different model like Gemini for the brain, while keeping GPT-4o in your main window!)*
3. In this new window, ensure the workspace/folder name is `brain` (or your custom name). Since you opened the `work` folder directly, the IDE won't constantly prompt for permission to read the files.
4. Set environment variables in the terminal where you plan to run the bridge:
   ```bash
   export BRAIN_BACKEND=antigravity
   export BRAIN_WINDOW=brain  # optional, this is the default
   ```
5. Start the bridge. The scanner will automatically find your main window on the default port and the brain on port `9000`!

### Advantages Over Ollama

- **No local model required** — uses whatever model is in the Antigravity window
- **Frontier model quality** — can use Claude Opus, GPT-4o, Gemini 2.5 Pro, etc.
- **Vision capability** — the model can actually see the screenshot
- **No CPU/GPU constraints** — inference happens in the cloud

### Limitations

- Requires an extra Antigravity window to be open
- Latency depends on the model and network (typically 5-30s)
- The `brain` window must stay open while the bridge is running

---

## Troubleshooting

### Check loaded models (Ollama)
```bash
curl -s http://127.0.0.1:11434/api/ps | python3 -c "
import sys,json
d=json.load(sys.stdin)
for m in d.get('models',[]):
    print(f'{m[\"name\"]} size={m.get(\"size\",0)//1024//1024}MB vram={m.get(\"size_vram\",0)//1024//1024}MB')
"
```

### Unload a model to free RAM (Ollama)
```bash
curl -s http://127.0.0.1:11434/api/generate -d '{"model":"gemma4:e4b","keep_alive":0}'
```

### Test inference speed directly (Ollama)
```bash
time curl -s http://127.0.0.1:11434/api/generate \
  -d '{"model":"gemma3:4b","prompt":"Say hello","stream":false,"options":{"num_predict":10}}' \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print(d['response'], d['total_duration']//1000000, 'ms')"
```

### Check latest brain debug cycle
```bash
LATEST=$(ls -t ~/.antigravity/bridge/debug/brain/ | head -1)
echo "=== $LATEST ==="
ls ~/.antigravity/bridge/debug/brain/$LATEST/
cat ~/.antigravity/bridge/debug/brain/$LATEST/parsed.json 2>/dev/null || echo "No parsed response"
```

### Check latest brain work directory (Antigravity backend)
```bash
LATEST=$(ls -t ~/.antigravity/bridge/brain/work/ | head -1)
echo "=== $LATEST ==="
ls ~/.antigravity/bridge/brain/work/$LATEST/
cat ~/.antigravity/bridge/brain/work/$LATEST/output.txt 2>/dev/null || echo "No output yet"
```

---

## Future Improvements

1. **Upgrade to Apple Silicon Mac** → Metal GPU acceleration would give 10-50x speedup for Ollama
2. **Monitor Ollama updates** → `gemma4:e2b` tokenizer bug may be fixed in future versions
3. **Consider llamafile** → Reported to be faster than Ollama on CPU-only Intel hardware
4. **Reduce context window** → Lowering `num_ctx` to 2048 could improve speed further
5. **Hybrid backend** → Use Ollama for fast heuristics and Antigravity for complex analysis
