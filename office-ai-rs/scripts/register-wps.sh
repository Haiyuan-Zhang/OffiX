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
DATA_ROOT="${HOME}/.officeai/local"
UNREGISTER=0
PLUGIN_NAME="officeai-rs"
PLUGIN_ET_NAME="officeai-rs-et"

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

BASE="http://127.0.0.1:${PORT}/officeai-wps"
PLUGIN_URL="${BASE}/pages/plugin/"
ET_URL="${BASE}/pages/plugin/"

if [ "$UNREGISTER" = 1 ]; then
  python3 - "$PUBLISH_XML" "$PLUGIN_NAME" "$PLUGIN_ET_NAME" <<'PY'
import sys, re
path, name, et = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path, encoding="utf-8").read()
for n in (name, et):
    text = re.sub(r'\s*<jspluginonline[^>]*name="%s"[^>]*/>' % re.escape(n), '', text)
open(path, "w", encoding="utf-8").write(text)
print("已移除 WPS 插件条目")
PY
  exit 0
fi

python3 - "$PUBLISH_XML" "$PLUGIN_NAME" "$PLUGIN_URL" <<'PY'
import sys, re
path, name, url = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path, encoding="utf-8").read()
entry = f'  <jspluginonline name="{name}" type="wps" url="{url}" enable="enable" install="null"/>'
if re.search(r'<jspluginonline[^>]*name="%s"' % re.escape(name), text):
    text = re.sub(r'<jspluginonline[^>]*name="%s"[^>]*/>' % re.escape(name), entry.strip(), text)
else:
    text = text.replace("</jsplugins>", entry + "\n</jsplugins>")
open(path, "w", encoding="utf-8").write(text)
print(f"已注册 WPS 插件：{name} -> {url}")
PY

echo "publish.xml: $PUBLISH_XML"
echo "重新打开 WPS 后，功能区会出现「Office AI」标签。"