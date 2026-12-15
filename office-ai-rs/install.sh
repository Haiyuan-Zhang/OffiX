#!/usr/bin/env bash
# ============================================================================
# Office AI（Rust 版，无登录）安装入口
#
#   bash install.sh [--port 25682] [--no-start] [--prefix <dir>]
#
# 该脚本是交付包顶层入口：优先使用包内预编译二进制（bin/），
# 源码目录下运行时回退到 target/release。详细逻辑见 scripts/install.sh。
# ============================================================================
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "${DIR}/scripts/install.sh" "$@"