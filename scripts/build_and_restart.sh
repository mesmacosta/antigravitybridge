#!/bin/bash
# scripts/build_and_restart.sh
# Build the Antigravity Bridge desktop app, kill any running instance, and relaunch.
#
# Usage:
#   ./scripts/build_and_restart.sh          # Debug build (fast, cargo only)
#   ./scripts/build_and_restart.sh release  # Full Tauri build (.app bundle)

set -euo pipefail
cd "$(dirname "$0")/.."

MODE="${1:-debug}"
APP_NAME="Antigravity Bridge"
PROCESS_NAME="antigravity-bridge"

echo "🔨 Building ${APP_NAME} (${MODE})..."

if [ "$MODE" = "release" ]; then
    # Full Tauri build: bundles frontend assets into .app, code-signs, creates .dmg
    npm run build
    BINARY="src-tauri/target/release/bundle/macos/${APP_NAME}.app/Contents/MacOS/${PROCESS_NAME}"
    LAUNCH_CMD="open src-tauri/target/release/bundle/macos/${APP_NAME}.app"
else
    # Fast dev build: just the Rust binary, frontend served from disk
    cargo build --manifest-path src-tauri/Cargo.toml
    BINARY="src-tauri/target/debug/${PROCESS_NAME}"
    LAUNCH_CMD="$BINARY"
fi

if [ ! -f "$BINARY" ]; then
    echo "❌ Build failed — binary not found at ${BINARY}"
    exit 1
fi

echo "✅ Build complete: ${BINARY}"

# Kill any running instances
if pgrep -f "${PROCESS_NAME}" > /dev/null 2>&1; then
    echo "🔄 Stopping running ${APP_NAME}..."
    pkill -f "${PROCESS_NAME}" || true
    sleep 1
    # Force kill if still running
    if pgrep -f "${PROCESS_NAME}" > /dev/null 2>&1; then
        echo "⚠️  Force-killing lingering process..."
        pkill -9 -f "${PROCESS_NAME}" || true
        sleep 0.5
    fi
    echo "✅ Stopped"
else
    echo "ℹ️  No running instance found"
fi

echo "🚀 Launching ${APP_NAME} (${MODE})..."
if [ "$MODE" = "release" ]; then
    # Launch the .app bundle (registers with macOS properly — tray icon, etc.)
    open "src-tauri/target/release/bundle/macos/${APP_NAME}.app"
else
    nohup "$BINARY" > /dev/null 2>&1 &
    echo "   PID: $!"
fi
echo "✅ ${APP_NAME} started"
