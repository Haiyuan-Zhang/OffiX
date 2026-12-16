#!/usr/bin/env bash
# ============================================================================
# Register (or unregister) the WPS JS add-in in publish.xml.
#
#   bash scripts/register-wps.sh --port <port> [--data-root <dir>] [--unregister]
#
# Follows the WPS jsaddons layout used by the reference distribution:
#   macOS App Store : ~/Library/Containers/com.kingsoft.wpsoffice.mac/Data/.kingsoft/wps/jsaddons
#   macOS standalone: ~/.kingsoft/wps/jsaddons
#   Linux           : ~/.local/share/Kingsoft/wps/jsaddons
# ============================================================================
set -euo pipefail

PORT=""
DATA_ROOT="${HOME}/.offix/local"
UNREGISTER=0
PLUGIN_NAME="offix"
PLUGIN_ET_NAME="offix-et"
PLUGIN_WPP_NAME="offix-wpp"

while [ $# -gt 0 ]; do
  case "$1" in
    --port|-p) shift; PORT="${1:-}" ;;
    --port=*) PORT="${1#--port=}" ;;
    --data-root) shift; DATA_ROOT="${1:-}" ;;
    --unregister) UNREGISTER=1 ;;
  esac
  shift || true
done

if [ "$UNREGISTER" = 0 ]; then
  case "$PORT" in
    ''|*[!0-9]*) echo "错误：--port 必须是 1..65535 的数字" >&2; exit 1 ;;
  esac
  [ "${#PORT}" -le 5 ] && [ "$PORT" -ge 1 ] && [ "$PORT" -le 65535 ] || {
    echo "错误：端口越界：$PORT" >&2; exit 1; }
fi

detect_dir() {
  local mac_app="$HOME/Library/Containers/com.kingsoft.wpsoffice.mac/Data/.kingsoft/wps/jsaddons"
  local mac_std="$HOME/.kingsoft/wps/jsaddons"
  local linux="$HOME/.local/share/Kingsoft/wps/jsaddons"
  if [ -d "$mac_app" ]; then echo "$mac_app"; return; fi
  if [ -d "$mac_std" ]; then echo "$mac_std"; return; fi
  if [ -d "$linux" ]; then echo "$linux"; return; fi
  case "$(uname -s)" in
    Darwin)
      if [ -d "$HOME/Library/Containers/com.kingsoft.wpsoffice.mac" ]; then echo "$mac_app"; else echo "$mac_std"; fi ;;
    *) echo "$linux" ;;
  esac
}

JSADDONS_DIR="$(detect_dir)"
PUBLISH_XML="$JSADDONS_DIR/publish.xml"
mkdir -p "$JSADDONS_DIR"

if [ ! -f "$PUBLISH_XML" ]; then
  cat > "$PUBLISH_XML" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<jsplugins>
</jsplugins>
XML
  echo "已创建 $PUBLISH_XML"
fi

BASE="http://127.0.0.1:${PORT}/offix-wps"
PLUGIN_URL="${BASE}/pages/plugin/"
ET_URL="${BASE}/pages/plugin-et/"
WPP_URL="${BASE}/pages/plugin-wpp/"

if [ "$UNREGISTER" = 1 ]; then
  python3 - "$PUBLISH_XML" "$PLUGIN_NAME" "$PLUGIN_ET_NAME" "$PLUGIN_WPP_NAME" <<'PY'
import sys, re
path, names = sys.argv[1], sys.argv[2:]
text = open(path, encoding="utf-8").read()
for n in names:
    text = re.sub(r'\s*<jspluginonline[^>]*name="%s"[^>]*/>' % re.escape(n), '', text)
open(path, "w", encoding="utf-8").write(text)
print("已移除 WPS 插件条目")
PY
  exit 0
fi

python3 - "$PUBLISH_XML" "$PLUGIN_NAME" "$PLUGIN_URL" "$PLUGIN_ET_NAME" "$ET_URL" "$PLUGIN_WPP_NAME" "$WPP_URL" <<'PY'
import sys, re
path = sys.argv[1]
pairs = [(sys.argv[i], sys.argv[i + 1]) for i in range(2, len(sys.argv), 2)]
text = open(path, encoding="utf-8").read()
for name, url in pairs:
    typ = "wps" if name == "offix" else ("et" if name.endswith("-et") else "wpp")
    entry = f'  <jspluginonline name="{name}" type="{typ}" url="{url}" enable="enable" install="null"/>'
    m = re.search(r'<jspluginonline[^>]*name="%s"[^>]*/>' % re.escape(name), text)
    if m:
        # 已存在同 URL 条目（WPS 可能已改写属性并完成信任确认）：保持原样，避免再次弹窗
        if ('url="%s"' % url) in m.group(0):
            continue
        text = text[:m.start()] + entry.strip() + text[m.end():]
    else:
        text = text.replace("</jsplugins>", entry + "\n</jsplugins>")
    print(f"已注册 WPS 插件：{name} -> {url}")
open(path, "w", encoding="utf-8").write(text)
PY

echo "publish.xml: $PUBLISH_XML"
echo "重新打开 WPS 后，功能区会出现「OffiX」标签。"