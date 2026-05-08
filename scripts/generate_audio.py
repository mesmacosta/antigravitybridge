#!/usr/bin/env python3
"""
Generate Mission Control audio clips using Google Cloud Text-to-Speech.

Usage:
  1. Install deps:   pip install google-cloud-texttospeech
  2. Authenticate:   gcloud auth application-default login
  3. Run:            python scripts/generate_audio.py

Output: frontend/audio/*.mp3 (~15 clips, ~200KB total)

Voice: en-US-Neural2-J (male, calm, professional — NASA mission control style)
"""

import os
import sys

try:
    from google.cloud import texttospeech
except ImportError:
    print("❌ Missing dependency. Run: pip install google-cloud-texttospeech")
    sys.exit(1)

OUTPUT_DIR = os.path.join(os.path.dirname(__file__), "..", "frontend", "audio")

# Voice config: calm male, NASA mission control
VOICE = texttospeech.VoiceSelectionParams(
    language_code="en-US",
    name="en-US-Neural2-J",
    ssml_gender=texttospeech.SsmlVoiceGender.MALE,
)

AUDIO_CONFIG = texttospeech.AudioConfig(
    audio_encoding=texttospeech.AudioEncoding.MP3,
    speaking_rate=0.95,   # Slightly slower for clarity
    pitch=-2.0,           # Slightly deeper for authority
    volume_gain_db=0.0,
)

# Clip definitions: (filename, text, optional SSML)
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
    client = texttospeech.TextToSpeechClient()
    os.makedirs(OUTPUT_DIR, exist_ok=True)

    print(f"🎙️  Generating {len(CLIPS)} audio clips...")
    print(f"📂 Output: {os.path.abspath(OUTPUT_DIR)}")
    print(f"🗣️  Voice: en-US-Neural2-J (male, calm)")
    print()

    total_bytes = 0
    for filename, text in CLIPS:
        input_text = texttospeech.SynthesisInput(text=text)
        response = client.synthesize_speech(
            input=input_text, voice=VOICE, audio_config=AUDIO_CONFIG
        )

        out_path = os.path.join(OUTPUT_DIR, f"{filename}.mp3")
        with open(out_path, "wb") as f:
            f.write(response.audio_content)

        size = len(response.audio_content)
        total_bytes += size
        print(f"  ✅ {filename}.mp3 ({size:,} bytes) — \"{text}\"")

    print()
    print(f"🎉 Done! {len(CLIPS)} clips generated ({total_bytes:,} bytes total)")
    print(f"   Average: {total_bytes // len(CLIPS):,} bytes per clip")


if __name__ == "__main__":
    generate_clips()
