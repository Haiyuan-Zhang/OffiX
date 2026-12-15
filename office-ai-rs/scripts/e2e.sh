#!/usr/bin/env bash
# End-to-end smoke test: boot the agent against a throwaway data root, exercise
# bootstrap / auth / session / streaming / tools / action plan over real HTTP.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_DIR"
cargo build -q
BIN="$REPO_DIR/target/debug/officeai-agent"
ROOT="$(mktemp -d)"
PORT=25691
LOG="$ROOT/agent.stdout.log"

cleanup() {
  if [ -f "$ROOT/gateway/agent.pid" ]; then
    kill "$(cat "$ROOT/gateway/agent.pid")" 2>/dev/null || true
  fi
  if [ -n "${PID:-}" ]; then kill "$PID" 2>/dev/null || true; fi
}
trap cleanup EXIT

"$BIN" --root "$ROOT" --http-port "$PORT" --web-root "$REPO_DIR/addins/wps" >"$LOG" 2>&1 &
PID=$!

for _ in $(seq 1 60); do
  if [ -s "$ROOT/gateway/gateway.port" ]; then break; fi
  sleep 0.2
done
[ -s "$ROOT/gateway/gateway.port" ] || { echo "FAIL: agent did not start"; tail -50 "$LOG"; exit 1; }
ACTUAL_PORT="$(tr -d ' \r\n' < "$ROOT/gateway/gateway.port")"
BASE="http://127.0.0.1:${ACTUAL_PORT}"
echo "agent listening on $BASE (data root $ROOT)"

pass=0
fail=0
check() { # name expected actual
  if [ "$2" = "$3" ]; then echo "PASS $1"; pass=$((pass+1)); else echo "FAIL $1: expected [$2] got [$3]"; fail=$((fail+1)); fi
}

# 1. health
health="$(curl -fsS "$BASE/v1/health")"
check "health ok" "true" "$(printf '%s' "$health" | python3 -c 'import sys,json;print(str(json.load(sys.stdin)["ok"]).lower())')"

# 2. bootstrap token
token="$(curl -fsS "$BASE/v1/bootstrap" | python3 -c 'import sys,json;print(json.load(sys.stdin)["token"])')"
[ -n "$token" ] || { echo "FAIL bootstrap token"; exit 1; }
echo "PASS bootstrap token"

# 3. unauthenticated /interact rejected
code="$(curl -s -o /dev/null -w '%{http_code}' -X POST "$BASE/interact" -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"ping"}')"
check "unauth rejected" "401" "$code"

# helper: rpc call (returns concatenated SSE body)
rpc() {
  curl -sS -X POST "$BASE/interact" \
    -H 'content-type: application/json' -H 'accept: text/event-stream' \
    -H "x-agent-token: $token" -H 'x-host-kind: wps-writer' \
    -d "$1"
}

# 4. ping
ping="$(rpc '{"jsonrpc":"2.0","id":1,"method":"ping"}')"
check "ping pong" "true" "$(printf '%s' "$ping" | python3 -c 'import sys,json,re;s=sys.stdin.read();
frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(str(any(f.get("result",{}).get("pong") for f in frames)).lower())')"

# 5. session/new
session="$(rpc '{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"","task_work_dir":"","host_kind":"wps-writer"}}')"
sid="$(printf '%s' "$session" | python3 -c 'import sys,json
s=sys.stdin.read()
frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(next((f["result"]["session_id"] for f in frames if "result" in f and "session_id" in f["result"]),""))')"
[ -n "$sid" ] || { echo "FAIL session/new: $session"; exit 1; }
echo "PASS session/new ($sid)"

# 6. streaming prompt (mock provider)
stream="$(rpc "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"session/prompt\",\"params\":{\"session_id\":\"$sid\",\"content\":\"你好，介绍一下你自己\"}}")"
printf '%s' "$stream" > "$ROOT/stream.log"
first_turn="$(printf '%s' "$stream" | python3 -c 'import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(next((f["result"].get("turn_id","") for f in frames if "result" in f and "turn_id" in f["result"]),""))')"
[ -n "$first_turn" ] || { echo "FAIL: no turn_id frame"; head -20 "$ROOT/stream.log"; exit 1; }
echo "PASS prompt first frame turn_id"
chunks="$(printf '%s' "$stream" | python3 -c 'import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(sum(1 for f in frames if f.get("method")=="session/update" and f.get("params",{}).get("update",{}).get("type")=="agent_message_chunk"))')"
[ "$chunks" -ge 1 ] || { echo "FAIL: no message chunks"; exit 1; }
echo "PASS prompt streamed $chunks chunks"
stop_reason="$(printf '%s' "$stream" | python3 -c 'import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(next((f["result"].get("stop_reason","") for f in reversed(frames) if "result" in f and "stop_reason" in f["result"]),""))')"
check "prompt stop_reason" "stop" "$stop_reason"

# 7. tool call round trip (mock provider trigger)
tool_stream="$(rpc "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"session/prompt\",\"params\":{\"session_id\":\"$sid\",\"content\":\"__tool__ list_dir {}\"}}")"
tool_status="$(printf '%s' "$tool_stream" | python3 -c 'import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(next((f["params"]["update"].get("status","") for f in frames if f.get("method")=="session/update" and f["params"]["update"].get("type")=="tool_call_update"),""))')"
check "tool executed" "succeeded" "$tool_status"

# 8. action plan proposal + validation
plan_stream="$(rpc "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"session/prompt\",\"params\":{\"session_id\":\"$sid\",\"content\":\"__tool__ propose_action_plan {\\\"summary\\\":\\\"替换选区\\\",\\\"operations\\\":[{\\\"type\\\":\\\"replace-text\\\",\\\"target\\\":\\\"selection\\\",\\\"replacement\\\":\\\"新的内容\\\"}]}\"}}")"
plan_ok="$(printf '%s' "$plan_stream" | python3 -c 'import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith("data:")]
print(str(any(f.get("method")=="session/update" and f["params"]["update"].get("type")=="action_plan" for f in frames)).lower())')"
check "action plan emitted" "true" "$plan_ok"

# 9. invalid plan rejected over REST
bad='{"version":1,"task_id":"t","summary":"x","operations":[{"type":"set-formula","sheet":"S","address":"nope","formula":"=1"}],"warnings":[]}'
code="$(curl -s -o /tmp/plan-check.$$ -w '%{http_code}' -X POST "$BASE/v1/actions/validate" -H "x-agent-token: $token" -H 'content-type: application/json' -d "$bad")"
check "invalid plan rejected" "422" "$code"

# 10. session list contains the session
list="$(rpc '{"jsonrpc":"2.0","id":6,"method":"session/list"}')"
found="$(printf '%s' "$list" | python3 -c "import sys,json
s=sys.stdin.read(); frames=[json.loads(l[5:]) for l in s.splitlines() if l.startswith('data:')]
print(str(any(f.get('result',{}).get('sessions') and any(x['id']=='$sid' for x in f['result']['sessions']) for f in frames)).lower())")"
check "session listed" "true" "$found"

echo
echo "passed=$pass failed=$fail"
[ "$fail" = 0 ] || exit 1