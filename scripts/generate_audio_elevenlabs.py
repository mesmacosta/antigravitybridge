#!/usr/bin/env python3
"""
Generate Mission Control audio clips using ElevenLabs Text-to-Speech API.

Free plan: 10,000 characters/month — our clips use ~400 total.

Setup:
  1. Sign up at https://elevenlabs.io (free, no credit card)
  2. Go to https://elevenlabs.io/app/settings/api-keys → copy your API key
  3. Install: pip install elevenlabs
  4. Run:    ELEVENLABS_API_KEY=your_key python scripts/generate_audio_elevenlabs.py

Output: frontend/audio/*.mp3 (~15 clips)

Voice: "Daniel" (calm, male, professional) — or any voice from your ElevenLabs library.
"""

import os
import sys

try:
    from elevenlabs import ElevenLabs
except ImportError:
    print("❌ Missing dependency. Run: pip install elevenlabs")
    sys.exit(1)

OUTPUT_DIR = os.path.join(os.path.dirname(__file__), "..", "frontend", "audio")

# ── Configuration ──────────────────────────────────────────────────
# Get API key from environment or prompt
API_KEY = os.environ.get("ELEVENLABS_API_KEY")
if not API_KEY:
    API_KEY = input("Enter your ElevenLabs API key: ").strip()
    if not API_KEY:
        print("❌ No API key provided. Get one at: https://elevenlabs.io/app/settings/api-keys")
        sys.exit(1)

# ── Voice Configuration ────────────────────────────────────────────
# Requires Starter plan ($5/mo) for library voices.
#
#   Voice               ID                          Style             Plan
#   ─────────────────── ─────────────────────────── ───────────────── ─────────
#   Declan Sage         kqVT88a5QfII1HNAEPTJ        Wise, deliberate  Starter+ ← DEFAULT
#   Daniel              onwK4e9ZLuTAKqWW03F9        British, calm     Free
#   Brian               nPczCjzI2devNBz1zQrb        American, deep    Free
#   Adam                pNInz6obpgDQGcFmaJgB        American, steady  Free
#
# Change VOICE_ID below to try a different voice.

VOICE_ID = "kqVT88a5QfII1HNAEPTJ"  # Declan Sage (authoritative, wise, deliberate — NASA mission control)

# Model: "eleven_turbo_v2_5" is fast and high-quality
MODEL_ID = "eleven_turbo_v2_5"

# Clip definitions: (filename, text)
CLIPS = [
    ("connected", "Mission control online. Bridge connected."),
    ("disconnected", "Connection lost. Attempting to reconnect."),
    ("thinking", "Agent is analyzing the problem."),
    ("coding", "Writing code."),
    ("editing", "Making edits."),
    ("tests_running", "Running tests."),
    ("tests_passed", "All tests passed."),
    ("tests_failed", "Tests failed."),
    ("build_success", "Build succeeded. All green."),
    ("build_error", "Build error detected."),
    ("researching", "Researching."),
    ("planning", "Planning the approach."),
    ("task_complete", "Task complete."),
    ("idle", "Agent is idle. Standing by."),
    ("error_detected", "Error detected in the output."),
    # Robot tap greetings
    ("greet_hey", "Hey there!"),
    ("greet_beep", "Beep boop!"),
    ("greet_here", "I'm here!"),
    ("greet_roger", "Roger that!"),
    ("greet_ready", "Standing by, commander."),
]


def generate_clips():
    client = ElevenLabs(api_key=API_KEY)

    os.makedirs(OUTPUT_DIR, exist_ok=True)

    # Count total characters
    total_chars = sum(len(text) for _, text in CLIPS)
    print(f"🎙️  Generating {len(CLIPS)} audio clips via ElevenLabs")
    print(f"📂 Output: {os.path.abspath(OUTPUT_DIR)}")
    print(f"🗣️  Voice: Daniel (male, calm, professional)")
    print(f"📊 Total characters: {total_chars} (free plan = 10,000/month)")
    print()

    total_bytes = 0
    for filename, text in CLIPS:
        audio_generator = client.text_to_speech.convert(
            voice_id=VOICE_ID,
            model_id=MODEL_ID,
            text=text,
            output_format="mp3_44100_128",
        )

        # The API returns a generator of bytes chunks
        audio_bytes = b"".join(audio_generator)

        out_path = os.path.join(OUTPUT_DIR, f"{filename}.mp3")
        with open(out_path, "wb") as f:
            f.write(audio_bytes)

        size = len(audio_bytes)
        total_bytes += size
        print(f'  ✅ {filename}.mp3 ({size:,} bytes) — "{text}"')

    print()
    print(f"🎉 Done! {len(CLIPS)} clips generated ({total_bytes:,} bytes total)")
    print(f"   Characters used: {total_chars} / 10,000 free")


if __name__ == "__main__":
    generate_clips()
