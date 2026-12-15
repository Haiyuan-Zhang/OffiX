#!/usr/bin/env bash
# ============================================================================
# OffiX - package the current build for the host platform (macOS/Linux).
#
#   bash scripts/package.sh
#
# Produces dist/OffiX-<version>-<os>-<arch>.tar.gz containing:
#   install.sh, uninstall.sh, VERSION, README.md, bin/offix-agent,
#   addins/, skills/, docs/, scripts/register-wps.sh
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version=//p' VERSION | head -1)"
VERSION="${VERSION:-0.1.0}"

OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
case "$OS" in
  darwin) OS="macos" ;;
  linux) OS="linux" ;;
esac

ARCH="$(uname -m)"
case "$ARCH" in
  x86_64|amd64) ARCH="x64" ;;
  arm64|aarch64) ARCH="arm64" ;;
esac

BIN="${BIN:-}"
if [ -z "$BIN" ]; then
  if [ -x "target/release/offix-agent" ]; then
    BIN="target/release/offix-agent"
  else
    BIN="$(find bin -maxdepth 1 -name 'offix-agent-*' -type f 2>/dev/null | head -1 || true)"
  fi
fi
[ -n "$BIN" ] && [ -x "$BIN" ] || {
  echo "错误：找不到 offix-agent，请先 cargo build --release" >&2
  exit 1
}

NAME="OffiX-${VERSION}-${OS}-${ARCH}"
DIST="${DIST:-dist}"
STAGE="${DIST}/${NAME}"

if [ -d "$STAGE" ]; then
  rm -rf "$STAGE"
fi
mkdir -p "$STAGE/bin" "$STAGE/scripts" "$STAGE/skills"

cp "$BIN" "$STAGE/bin/offix-agent"
chmod 0755 "$STAGE/bin/offix-agent"

cp install.sh uninstall.sh VERSION README.md "$STAGE/"
chmod 0755 "$STAGE/install.sh" "$STAGE/uninstall.sh"

cp -R addins "$STAGE/addins"
cp -R docs "$STAGE/docs"
cp -R skills/. "$STAGE/skills/"
cp scripts/register-wps.sh scripts/install.sh scripts/uninstall.sh "$STAGE/scripts/"
chmod 0755 "$STAGE/scripts/register-wps.sh" "$STAGE/scripts/install.sh" "$STAGE/scripts/uninstall.sh"

ARCHIVE="${DIST}/${NAME}.tar.gz"
tar -czf "$ARCHIVE" -C "$DIST" "$NAME"
echo "$ARCHIVE"