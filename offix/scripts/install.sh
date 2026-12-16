#!/usr/bin/env bash
# ============================================================================
# OffiX (Rust, login-free) - macOS / Linux installer
#
#   bash scripts/install.sh [--port 25682] [--no-start] [--prefix <dir>]
#
# What it does:
#   1. installs the agent binary + add-in bundle under ~/.local/share/offix
#   2. creates ~/.offix/local/{gateway,agent}
#   3. starts the agent (loopback only), waits for the port file
#   4. registers the WPS JS add-in in publish.xml (idempotent)
#   5. rewrites the Office add-in manifest port (manual sideload afterwards)
#
# There is no login step and no cloud dependency.
# ============================================================================
set -euo pipefail

PORT_ARG=""
NO_START=0
PREFIX="${HOME}/.local/share/offix"
ROOT="${HOME}/.offix/local"
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

while [ $# -gt 0 ]; do
  case "$1" in
    --port|-p) shift; PORT_ARG="${1:-}" ;;
    --port=*) PORT_ARG="${1#--port=}" ;;
    --no-start) NO_START=1 ;;
    --prefix) shift; PREFIX="${1:-}" ;;
    --help|-h) sed -n '2,20p' "$0"; exit 0 ;;
  esac
  shift || true
done

say() { printf '%s\n' "$*"; }
fail() { printf '错误：%s\n' "$*" >&2; exit 1; }

# 二进制来源：源码构建产物优先，其次交付包内预编译二进制（bin/）。
BIN_SRC=""
if [ -x "${REPO_DIR}/target/release/offix-agent" ]; then
  BIN_SRC="${REPO_DIR}/target/release/offix-agent"
elif [ -x "${REPO_DIR}/bin/offix-agent" ]; then
  BIN_SRC="${REPO_DIR}/bin/offix-agent"
else
  for candidate in "${REPO_DIR}"/bin/offix-agent-*; do
    if [ -x "$candidate" ]; then
      BIN_SRC="$candidate"
      break
    fi
  done
fi
[ -n "$BIN_SRC" ] || fail "找不到 offix-agent：请先 cargo build --release，或使用含 bin/ 的交付包"

mkdir -p "$PREFIX/bin" "$PREFIX/addins" "$ROOT/gateway" "$ROOT/agent"
cp "$BIN_SRC" "$PREFIX/bin/offix-agent"
chmod +x "$PREFIX/bin/offix-agent"

# macOS：浏览器下载的包会带 com.apple.quarantine，直接启动会被 Gatekeeper 拦下
# （提示「无法验证开发者」或「已损坏」）。安装时清掉隔离属性并补 ad-hoc 签名。
if [ "$(uname -s)" = "Darwin" ]; then
  xattr -d com.apple.quarantine "$BIN_SRC" 2>/dev/null || true
  xattr -dr com.apple.quarantine "$PREFIX" 2>/dev/null || true
  if command -v codesign >/dev/null 2>&1; then
    codesign --force --sign - "$PREFIX/bin/offix-agent" >/dev/null 2>&1 || \
      say "提示：ad-hoc 签名失败；若启动仍被拦截，执行 xattr -dr com.apple.quarantine \"$PREFIX\""
  fi
fi

# Add-in bundle (served by the agent under /offix-wps/).
rm -rf "$PREFIX/addins/wps"
cp -R "$REPO_DIR/addins/wps" "$PREFIX/addins/wps"

# Seed skills on first install only.
mkdir -p "$ROOT/agent/skills"
if [ -d "$REPO_DIR/skills" ] && [ -z "$(ls -A "$ROOT/agent/skills" 2>/dev/null)" ]; then
  cp -R "$REPO_DIR/skills/." "$ROOT/agent/skills/"
  say "已内置示例技能：$(ls "$ROOT/agent/skills" | tr '\n' ' ')"
fi

# gateway.yaml (never overwrite an existing file).
if [ ! -f "$ROOT/gateway/gateway.yaml" ]; then
  cat > "$ROOT/gateway/gateway.yaml" <<'YAML'
# OffiX local agent (login-free build)
http:
  bind: "127.0.0.1"
  bodyLimitBytes: 8388608
  # webRoot auto-discovers the bundled add-ins directory
logging:
  level: info
  retentionDays: 14
  maxSizeMB: 50
  stderr: false
agentLoop:
  maxIterations: 40
privacy:
  localOnly: false
permissions:
  mode: bypassPermissions
YAML
  say "已写入默认 gateway.yaml"
fi

if [ -n "$PORT_ARG" ]; then
  printf '%s\n' "$PORT_ARG" > "$ROOT/gateway/offix-http-port.dat"
fi

start_agent() {
  local pid_file="$ROOT/gateway/agent.pid"
  if [ -f "$pid_file" ] && kill -0 "$(cat "$pid_file")" 2>/dev/null; then
    say "Agent 已在运行（pid $(cat "$pid_file")）"
    return 0
  fi
  nohup "$PREFIX/bin/offix-agent" --root "$ROOT" --web-root "$PREFIX/addins/wps" \
    > "$ROOT/gateway/agent.stdout.log" 2>&1 &
  echo $! > "$pid_file"
  # wait for the port file
  for _ in $(seq 1 40); do
    if [ -s "$ROOT/gateway/gateway.port" ]; then
      say "Agent 已启动，端口 $(cat "$ROOT/gateway/gateway.port")"
      return 0
    fi
    sleep 0.25
  done
  fail "Agent 未在预期时间内启动，请查看 $ROOT/gateway/agent.stdout.log"
}

if [ "$NO_START" = 1 ]; then
  say "已跳过启动（--no-start）。手动启动：$PREFIX/bin/offix-agent --root $ROOT"
  exit 0
fi

start_agent

PORT="$(tr -d ' \r\n' < "$ROOT/gateway/gateway.port")"
[ -n "$PORT" ] || fail "端口文件为空"

# Register the WPS add-in.
bash "$REPO_DIR/scripts/register-wps.sh" --port "$PORT" --data-root "$ROOT" || \
  say "WPS 注册未完成（可能未安装 WPS），插件 URL 仍为 http://127.0.0.1:${PORT}/offix-wps/pages/plugin/"

# Rewrite the Office add-in manifest port for manual sideload.
MANIFEST_SRC="$PREFIX/addins/wps/office/manifest.xml"
if [ -f "$MANIFEST_SRC" ]; then
  python3 - "$MANIFEST_SRC" "$PORT" <<'PY'
import sys, re
path, port = sys.argv[1], sys.argv[2]
text = open(path, encoding="utf-8").read()
text = re.sub(r"127\.0\.0\.1:\d+", f"127.0.0.1:{port}", text)
open(path, "w", encoding="utf-8").write(text)
print(f"Office 清单已指向端口 {port}")
PY
fi

say ""
say "安装完成。"
say "  数据目录 : $ROOT/agent"
say "  端口     : $PORT"
say "  插件页面 : http://127.0.0.1:${PORT}/offix-wps/pages/sidebar/index.html"
say "  WPS      : 功能区「OffiX」→ 右侧面板"
say "  Office   : 手动 sideload 清单 $MANIFEST_SRC"
say "  停止     : bash scripts/uninstall.sh --stop-only"