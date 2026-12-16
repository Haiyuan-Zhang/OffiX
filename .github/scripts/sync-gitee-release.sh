#!/usr/bin/env bash
# 把 GitHub Release 同步为 Gitee Release，并上传安装包附件。
#
# 用法（GitHub Actions release job 内）：
#   GITEE_TOKEN=<令牌> TAG=v0.1.0 DIST_DIR=dist bash sync-gitee-release.sh
#
# 依赖：GITEE_TOKEN（Gitee 私人令牌，至少 projects 权限）；可选 GITEE_OWNER/GITEE_REPO。
set -euo pipefail

: "${GITEE_TOKEN:?需要 GITEE_TOKEN}"
: "${TAG:?需要 TAG}"

GITEE_OWNER="${GITEE_OWNER:-haiyuanzhang}"
GITEE_REPO="${GITEE_REPO:-OffiX}"
DIST_DIR="${DIST_DIR:-dist}"
GITEE_API="https://gitee.com/api/v5/repos/${GITEE_OWNER}/${GITEE_REPO}"
BODY="与 GitHub Release 同步：https://github.com/Haiyuan-Zhang/OffiX/releases/tag/${TAG}"

# Gitee 在 Release 不存在时返回 HTTP 200 + 正文 null，不能只看 curl 的退出码。
has_release_id() {
  printf '%s' "$1" | python3 -c 'import json,sys
try:
    d = json.load(sys.stdin)
except Exception:
    sys.exit(1)
sys.exit(0 if isinstance(d, dict) and d.get("id") else 1)'
}

release_json=""
for i in $(seq 1 20); do
  if resp=$(curl -fsS "${GITEE_API}/releases/tags/${TAG}?access_token=${GITEE_TOKEN}" 2>/dev/null) \
    && has_release_id "$resp"; then
    release_json="$resp"
    echo "Gitee Release ${TAG} 已存在"
    break
  fi
  resp=$(curl -sS -X POST "${GITEE_API}/releases" \
    -d "access_token=${GITEE_TOKEN}" \
    -d "tag_name=${TAG}" \
    -d "name=${TAG}" \
    -d "target_commitish=main" \
    -d "body=${BODY}" || true)
  if has_release_id "$resp"; then
    release_json="$resp"
    echo "已创建 Gitee Release ${TAG}"
    break
  fi
  echo "创建失败（tag 可能尚未同步到 Gitee），第 ${i}/20 次：$(printf '%s' "$resp" | head -c 200)"
  sleep 15
done

if [ -z "$release_json" ]; then
  echo "::error::无法在 Gitee 创建 Release ${TAG}"
  exit 1
fi

release_id=$(printf '%s' "$release_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
echo "Gitee Release id=${release_id}"

existing=$(curl -sS "${GITEE_API}/releases/${release_id}/attach_files?access_token=${GITEE_TOKEN}" \
  | python3 -c 'import json,sys
try:
    print("\n".join(a["name"] for a in json.load(sys.stdin)))
except Exception:
    pass' || true)

upload_ok() {
  python3 -c 'import json,sys
try:
    d = json.load(sys.stdin)
except Exception:
    sys.exit(1)
sys.exit(0 if isinstance(d, dict) and d.get("id") else 1)'
}

failed=""
for f in "${DIST_DIR}"/*; do
  [ -f "$f" ] || continue
  name=$(basename "$f")
  if printf '%s\n' "$existing" | grep -qxF "$name"; then
    echo "跳过已存在的附件 ${name}"
    continue
  fi
  ok=0
  for attempt in 1 2 3; do
    code=$(curl -sS -o /tmp/gitee-attach.json -w '%{http_code}' -X POST \
      "${GITEE_API}/releases/${release_id}/attach_files" \
      -F "access_token=${GITEE_TOKEN}" \
      -F "file=@${f}")
    # Gitee 上传失败时也可能返回 200 + 正文 null，必须看返回体。
    if { [ "$code" = "200" ] || [ "$code" = "201" ]; } && upload_ok < /tmp/gitee-attach.json; then
      echo "已上传 ${name}（第 ${attempt} 次尝试）"
      ok=1
      break
    fi
    echo "上传 ${name} 未成功（HTTP ${code}，第 ${attempt}/3 次），重试中"
    sleep 3
  done
  if [ "$ok" != 1 ]; then
    echo "::error::上传 ${name} 失败"
    cat /tmp/gitee-attach.json 2>/dev/null || true
    failed="$failed $name"
  fi
  sleep 1
done

if [ -n "$failed" ]; then
  echo "::error::以下附件未能上传：${failed}"
  exit 1
fi

echo "Gitee Release 同步完成：https://gitee.com/${GITEE_OWNER}/${GITEE_REPO}/releases/tag/${TAG}"