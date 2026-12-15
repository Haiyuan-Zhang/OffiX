#!/usr/bin/env bash
# ============================================================================
# Uninstall Office AI (Rust). Two modes:
#   bash scripts/uninstall.sh --stop-only   # stop the agent, keep data
#   bash scripts/uninstall.sh              # stop, unregister WPS, remove program+data
# ============================================================================
set -euo pipefail

ROOT="${HOME}/.officeai/local"
PREFIX="${HOME}/.local/share/officeai-rs"
STOP_ONLY=0
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

while [ $# -gt 0 ]; do
  case "$1" in
    --stop-only) STOP_ONLY=1 ;;
    --root) shift; ROOT="${1:-}" ;;
    --prefix) shift; PREFIX="${1:-}" ;;
  esac
  shift || true
done

PID_FILE="$ROOT/gateway/agent.pid"
if [ -f "$PID_FILE" ]; then
  PID="$(cat "$PID_FILE")"
  if kill -0 "$PID" 2>/dev/null; then
    kill "$PID" 2>/dev/null || true
    for _ in $(seq 1 20); do
      kill -0 "$PID" 2>/dev/null || break
      sleep 0.2
    done
    kill -9 "$PID" 2>/dev/null || true
    echo "已停止 Agent（pid ${PID}）"
  fi
  rm -f "$PID_FILE"
fi
pkill -f "officeai-agent --root $ROOT" 2>/dev/null || true

if [ "$STOP_ONLY" = 1 ]; then
  echo "已停止，数据保留在 $ROOT"
  exit 0
fi

bash "$REPO_DIR/scripts/register-wps.sh" --unregister || true

rm -rf "$PREFIX"
printf '删除用户数据？[y/N] '
read -r answer || answer="n"
case "$answer" in
  y|Y) rm -rf "$ROOT"; echo "已删除 $ROOT" ;;
  *) echo "保留用户数据：$ROOT" ;;
esac
echo "卸载完成。"