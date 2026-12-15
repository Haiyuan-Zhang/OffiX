#!/usr/bin/env bash
# Dev runner: build, start the agent against a local data root, print the URL.
#
#   bash scripts/dev.sh [--release] [--port 25682]
#
# Uses ./.devdata as the data root so the repo stays clean.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODE="debug"
PORT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --release) MODE="release" ;;
    --port) shift; PORT="${1:-}" ;;
  esac
  shift || true
done

cd "$REPO_DIR"
if [ "$MODE" = "release" ]; then
  cargo build --release
  BIN="target/release/officeai-agent"
else
  cargo build
  BIN="target/debug/officeai-agent"
fi

ROOT="$REPO_DIR/.devdata"
mkdir -p "$ROOT/gateway" "$ROOT/agent"
if [ -d "$REPO_DIR/skills" ] && [ -z "$(ls -A "$ROOT/agent/skills" 2>/dev/null || true)" ]; then
  mkdir -p "$ROOT/agent/skills"
  cp -R "$REPO_DIR/skills/." "$ROOT/agent/skills/"
fi

ARGS=(--root "$ROOT" --web-root "$REPO_DIR/addins/wps")
if [ -n "$PORT" ]; then
  ARGS+=(--http-port "$PORT")
fi

echo "启动：$BIN ${ARGS[*]}"
exec "$BIN" "${ARGS[@]}"