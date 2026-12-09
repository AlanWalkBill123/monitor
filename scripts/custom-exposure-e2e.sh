#!/bin/sh
# Enhanced fork (Phase 11): 暴露面监控 end to end, on loopback, with throwaway
# state. A hub, the custom agent edition with collection switched on, and an
# agent without the feature; test listeners; a local webhook receiver.
#
#   custom-exposure-e2e.sh HUB CUSTOM_AGENT OLD_AGENT [OUT_DIR]
#
# Takes about nine minutes: a change is confirmed only by two independent
# collections, each at least four minutes after the last one counted, so the
# custom agent is restarted (a new process collects at once) twice. OUT_DIR, when given, keeps the
# notification the receiver got and the API answers, for review.
set -eu

HUB=$1
AGENT=$2
OLD=$3
OUT=${4:-}
PORT=${E2E_PORT:-9961}
HOOK=$((PORT + 1))
URL=http://127.0.0.1:$PORT
DIR=$(mktemp -d)
PIDS=""

cleanup() {
	status=$?
	# shellcheck disable=SC2086
	kill $PIDS 2>/dev/null || true
	if [ "$status" -ne 0 ]; then
		for log in hub agent old hook; do
			[ -f "$DIR/$log.log" ] && { echo "--- $log.log" >&2; tail -n 60 "$DIR/$log.log" >&2; }
		done
	fi
	rm -rf "$DIR"
}
trap cleanup EXIT

fail() {
	echo "FAIL  $*" >&2
	exit 1
}
pass() { echo "PASS  $*"; }

wait_for() {
	what=$1
	limit=$2
	shift 2
	i=0
	until "$@" >/dev/null 2>&1; do
		i=$((i + 1))
		[ "$i" -le "$limit" ] || fail "timed out waiting for $what"
		sleep 1
	done
}

"$HUB" --listen "127.0.0.1:$PORT" --db "$DIR/hub.db" --themes "$DIR/themes" >"$DIR/hub.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the hub" 60 curl -fs "$URL/api/me"
PASSWORD=$(sed -n 's/.*Emergency password: //p' "$DIR/hub.log")
COOKIE=$(curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$PASSWORD\"}" \
	"$URL/api/auth/login" | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: \(monitor_session=[^;]*\).*/\1/p')
[ -n "$COOKIE" ] || fail "no session"
admin() { # METHOD PATH [BODY]
	curl -fsS -X "$1" -H "Cookie: $COOKIE" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "$URL$2"
}

# A webhook receiver that keeps every body it is sent.
python3 -c '
import http.server, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        with open(sys.argv[1], "ab") as f: f.write(body + b"\n")
        self.send_response(200); self.end_headers(); self.wfile.write(b"{\"errcode\":0}")
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[2])), H).serve_forever()
' "$DIR/hook.bodies" "$HOOK" >"$DIR/hook.log" 2>&1 &
PIDS="$PIDS $!"
admin PUT /api/settings "{\"notify_webhook_url\":\"http://127.0.0.1:$HOOK/hook\"}" >/dev/null
admin PUT /api/exposure/config '{"enabled":true,"new_tcp":true,"new_udp":true,"broadened":true,"gone":false,"required_gone":false,"cooldown_hours":24,"retention_days":90,"channels":["webhook"]}' >/dev/null

node() { # name -> id, token
	admin POST /api/nodes "{\"name\":\"$1\"}" >/dev/null
	id=$(admin GET /api/nodes | jq -r --arg n "$1" '.nodes[] | select(.name == $n) | .id')
	echo "$id $(admin GET "/api/nodes/$id/token" | jq -r .token)"
}
# shellcheck disable=SC2046
set -- $(node custom)
CID=$1 CTOKEN=$2
# shellcheck disable=SC2046
set -- $(node official)
OID=$1 OTOKEN=$2

# Test listeners: what any service would open.
python3 -c '
import socket, time, sys
s = []
def tcp(f, a, v6only=False):
    x = socket.socket(f, socket.SOCK_STREAM); x.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    if v6only: x.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
    x.bind(a); x.listen(); s.append(x)
tcp(socket.AF_INET, ("0.0.0.0", 17001)); tcp(socket.AF_INET6, ("::", 17002), True)
tcp(socket.AF_INET, ("127.0.0.1", 17003))
u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(("0.0.0.0", 17004)); s.append(u)
time.sleep(3600)
' &
LISTEN=$!
PIDS="$PIDS $LISTEN"

MONITOR_EXPOSURE=1 "$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
"$OLD" --server "$URL" --token "$OTOKEN" --interval 5 >"$DIR/old.log" 2>&1 &
OPID=$!
PIDS="$PIDS $OPID"

state() { admin GET "/api/exposure/$1" | jq -r .state; }
wait_for "the first snapshot" 60 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -r .state)\" = ok ]"
D=$(admin GET "/api/exposure/$CID")
for k in 't|0.0.0.0|17001' 't|::|17002' 't|127.0.0.1|17003' 'u|0.0.0.0|17004'; do
	echo "$D" | jq -e --arg k "$k" '.endpoints[] | select(.key == $k)' >/dev/null || fail "snapshot lacks $k"
	echo "$D" | jq -e --arg k "$k" '.baseline[] | select(.key == $k)' >/dev/null || fail "initial baseline lacks $k"
done
echo "$D" | jq -e '.collector.edition | startswith("custom-linux")' >/dev/null || fail "edition not recorded"
echo "$D" | jq -e '.reviewed == false and .history[-1].change.kind == "initial"' >/dev/null || fail "initial baseline not pending review"
[ "$(echo "$D" | jq -r '.collector.check')" = ok ] || fail "self-check $(echo "$D" | jq -r .collector.check)"
pass "first snapshot: all four test endpoints, state ok, self-check ok, recorded as the baseline to review"
[ -n "$OUT" ] && echo "$D" >"$OUT/node-initial.json"

wait_for "the old agent's hello" 30 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$OID | jq -r .state)\" = unsupported ]"
admin GET /api/exposure | jq -e --argjson id "$OID" '.nodes[] | select(.id == $id) | .state == "unsupported" and .counts.current == 0' >/dev/null ||
	fail "the old agent's node"
pass "an agent without the feature reads as unsupported (不支持), not as a node with no ports"

# Public isolation and admin authorisation.
PUB=$(curl -fsS "$URL/api/nodes")
for leak in 17001 17002 exposure custom-linux edition; do
	echo "$PUB" | grep -q "$leak" && fail "the public node list carries $leak"
done
for route in /api/exposure "/api/exposure/$CID" /api/exposure/history; do
	code=$(curl -s -o /dev/null -w '%{http_code}' "$URL$route")
	[ "$code" = 401 ] || fail "$route without a session answered $code"
done
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' -d '{"add":[]}' "$URL/api/exposure/$CID/baseline")
[ "$code" = 401 ] || [ "$code" = 403 ] || fail "baseline edit without a session answered $code"
pass "exposure data is admin-only and absent from the public node list"

# A new listener, then a second independent collection: the agent is
# restarted after its five-minute spacing, so it collects anew.
python3 -c '
import socket, time
x = socket.socket(); x.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); x.bind(("0.0.0.0", 17010)); x.listen()
time.sleep(3600)
' &
PIDS="$PIDS $!"
echo "waiting 4 minutes for an independent collection"
sleep 245
kill "$APID"
sleep 2
MONITOR_EXPOSURE=1 "$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "the new listener to be seen" 60 sh -c "curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -e '.endpoints[] | select(.key == \"t|0.0.0.0|17010\") | .streak == 1' >/dev/null"
admin GET "/api/exposure/$CID" | jq -e '[.history[].change.kind] | index("new") == null' >/dev/null || fail "notified after one collection"
pass "a new listener seen once is pending (待确认), not reported"
echo "waiting 4 minutes for a second independent collection"
sleep 245
kill "$APID"
sleep 2
MONITOR_EXPOSURE=1 "$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "the confirmation" 60 sh -c "curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -e '.history[] | select(.change.kind == \"new\" and .change.key == \"t|0.0.0.0|17010\")' >/dev/null"
pass "confirmed by a second independent collection: recorded as new (not in the baseline)"
wait_for "the webhook notice" 90 grep -q '17010' "$DIR/hook.bodies"
grep -q '不代表公网可达' "$DIR/hook.bodies" || fail "the notice does not say what a local observation means"
[ "$(grep -c '17010' "$DIR/hook.bodies")" = 1 ] || fail "notified more than once"
[ "$(grep -c '17001' "$DIR/hook.bodies" || true)" = 0 ] || fail "the initial baseline was notified"
pass "one plain-text webhook notice, none for the initial baseline"
mem() { awk '/^VmRSS|^VmHWM/ { printf "%s %s kB  ", $1, $2 }' "/proc/$1/status"; }
echo "memory: custom agent, exposure on: $(mem "$APID")| agent without exposure: $(mem "$OPID")"
[ -n "$OUT" ] && echo "custom agent, exposure on: $(mem "$APID"); agent without exposure: $(mem "$OPID")" >"$OUT/memory.txt"
[ -n "$OUT" ] && cp "$DIR/hook.bodies" "$OUT/webhook-notice.txt"

# Accept it; switch collection off; nothing is taken as closed.
admin POST "/api/exposure/$CID/baseline" '{"add":["t|0.0.0.0|17010"],"required":{"t|0.0.0.0|17001":true},"reviewed":true}' >/dev/null
admin GET "/api/exposure/$CID" | jq -e '.reviewed and (.baseline[] | select(.key == "t|0.0.0.0|17010"))' >/dev/null || fail "accept"
kill "$APID"
sleep 2
"$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "the disabled state" 60 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -r .state)\" = disabled ]"
D=$(admin GET "/api/exposure/$CID")
echo "$D" | jq -e '[.history[].change.kind] | (index("gone") == null) and (index("disabled") != null)' >/dev/null ||
	fail "switching off closed something"
echo "$D" | jq -e '.endpoints | length >= 5' >/dev/null || fail "the last view was dropped"
pass "accepted into the baseline by the administrator; collection off is recorded, nothing reads as closed"
[ -n "$OUT" ] && { echo "$D" >"$OUT/node-final.json"; admin GET /api/exposure >"$OUT/overview.json"; }
grep -q 'exposure collection is enabled' "$DIR/agent.log" || fail "the agent did not log its setting"

# Phase 11.1: the node's agent replaced by the official one (what the
# 「Linux」 install command does), then by the custom edition again (the
# 「Linux 增强版」 one), with the same token: unsupported meanwhile, nothing
# closed, the baseline and the history kept.
kill "$APID"
sleep 2
MONITOR_EXPOSURE=1 "$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "collection on again" 60 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -r .state)\" = ok ]"
BASE=$(admin GET "/api/exposure/$CID" | jq -c '[.baseline[].key] | sort')
kill "$APID"
sleep 2
"$OLD" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "the official agent's hello" 60 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -r .state)\" = unsupported ]"
D=$(admin GET "/api/exposure/$CID")
echo "$D" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "switching to the official agent closed something"
echo "$D" | jq -e --argjson b "$BASE" '[.baseline[].key] | sort == $b' >/dev/null || fail "the baseline changed"
echo "$D" | jq -e '.history[] | select(.change.detail | test("without exposure collection"))' >/dev/null || fail "the switch was not recorded"
echo "$D" | jq -e '.endpoints | length >= 5' >/dev/null || fail "what was seen was dropped"
pass "custom -> official on the same node: 不支持, the switch recorded, baseline and last view kept, nothing reads as closed"
kill "$APID"
sleep 2
MONITOR_EXPOSURE=1 "$AGENT" --server "$URL" --token "$CTOKEN" --interval 5 >>"$DIR/agent.log" 2>&1 &
APID=$!
PIDS="$PIDS $APID"
wait_for "the custom edition back" 60 sh -c "[ \"\$(curl -fsS -H 'Cookie: $COOKIE' $URL/api/exposure/$CID | jq -r .state)\" = ok ]"
D=$(admin GET "/api/exposure/$CID")
echo "$D" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "switching back closed something"
echo "$D" | jq -e --argjson b "$BASE" '[.baseline[].key] | sort == $b' >/dev/null || fail "the baseline changed"
echo "$D" | jq -e '.history[] | select(.change.detail | test("again"))' >/dev/null || fail "the return was not recorded"
[ "$(admin GET /api/nodes | jq '.nodes | length')" = 2 ] || fail "a node was added"
pass "official -> custom again: collection resumes against the same baseline; no node added, nothing notified twice"
echo "all exposure end-to-end checks passed"
