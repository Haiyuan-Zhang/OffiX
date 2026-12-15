#!/usr/bin/env bash
# ============================================================================
# Office AI（Rust 版，无登录）卸载入口
#
#   bash uninstall.sh --stop-only   # 只停止 Agent，保留数据
#   bash uninstall.sh               # 停止、注销 WPS 插件、删除程序与（可选）数据
# ============================================================================
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "${DIR}/scripts/uninstall.sh" "$@"