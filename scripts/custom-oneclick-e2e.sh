#!/bin/sh
# Enhanced fork (Phase 11.1.1): the 「Linux 增强版」 installation command, one
# paste, against a real hub and the real, owner-signed releases: the
# custom-linux-v* release custom-linux-agent.pin names (through this hub's
# relay, or from GitHub), the bootstrap this hub bundles, and for the migration
# the published custom-linux-v1.3.0.1. CI only, as root on a disposable runner:
# it installs a system service, edits /etc/hosts and the CA store, and runs a
# container.
#
# Every installation command is the panel's own: from web-admin/src/lib/editions.ts
# for the hub's loopback address (the panel shows commands only for an https
# domain, and the agent's compiled-in roots trust no test certificate), and,
# for the last fresh install, the text the real dialog's 「复制」 button copies
# in headless Chrome, for https://hub.test, run verbatim.
#
# Nodes are run with GitHub unreachable (a dead HTTPS proxy) unless the source
# is GitHub; the hub itself reaches GitHub for its relay.
#
#   custom-oneclick-e2e.sh HUB_BINARY
set -eu
HUB=$1
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PORT=${E2E_PORT:-9981}
PROXY=$((PORT + 1))
URL=http://127.0.0.1:$PORT
S=http://127.0.0.1:$PROXY
SITE=https://hub.test
CHROME_PORT=$((PORT + 2))
BIN=/opt/monitor/monitor-agent
ENVF=/opt/monitor/agent.env
UNIT=/etc/systemd/system/monitor-agent.service
KEEP=/opt/monitor/custom
KEPT=$KEEP/current/install-custom.sh
AGENT=AlanWalkBill123/agent
FP=c826f2eb00a37af989a771107b9675b4680e96d3deb7b73ae778b2d3fd724eda
DROPIN=/etc/systemd/system/monitor-agent.service.d/zz-oneclick-e2e.conf
DIR=$(mktemp -d /var/tmp/oneclick.XXXXXX)
PIDS=""
cleanup() {
	status=$?
	# shellcheck disable=SC2086
	kill $PIDS 2>/dev/null || true
	rm -f "$DROPIN"
	if [ "$status" -ne 0 ]; then
		for log in hub proxy tls chrome; do [ -f "$DIR/$log.log" ] && { echo "--- $log.log" >&2; tail -n 40 "$DIR/$log.log" >&2; }; done
		journalctl -u monitor-agent -n 30 --no-pager >&2 || true
	fi
	# Started here, so waited for; Chrome's own children may still be
	# closing its profile, hence one retry.
	for pid in $PIDS; do wait "$pid" 2>/dev/null || true; done
	rm -rf "$DIR" 2>/dev/null || { sleep 3; rm -rf "$DIR"; }
}
trap cleanup EXIT
fail() {
	echo "FAIL  $*" >&2
	[ ! -f "$DIR/out" ] || tail -n 25 "$DIR/out" >&2
	exit 1
}
pass() { echo "PASS  $*"; }
# The terminal output of the last run, token masked, as an administrator sees it.
transcript() {
	echo "----- $1"
	echo "# $(sed "s/$TOKEN/<token>/g" "$DIR/cmd")"
	sed "s/$TOKEN/<token>/g" "$DIR/out"
	echo "----- exit $rc"
}
wait_for() {
	what=$1 limit=$2
	shift 2
	i=0
	until "$@" >/dev/null 2>&1; do
		i=$((i + 1))
		[ "$i" -le "$limit" ] || fail "timed out waiting for $what"
		sleep 1
	done
}
# CODE WHAT COMMAND...: the output kept in $DIR/out, with the token masked when shown.
expect() {
	want=$1 what=$2
	shift 2
	rc=0
	eval "printf '%s\n' \"\${$#}\"" >"$DIR/cmd"
	"$@" >"$DIR/out" 2>&1 || rc=$?
	[ "$rc" = "$want" ] || { sed "s/$TOKEN/<token>/g" "$DIR/out"; fail "$what: exit $rc, expected $want"; }
}
# A node without GitHub: every HTTPS request but the hub's goes to a dead proxy.
nogithub() { env https_proxy=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 no_proxy=127.0.0.1,hub.test NO_PROXY=127.0.0.1,hub.test "$@"; }
version() { "$BIN" version 2>/dev/null | sed -n 's/^monitor-agent \([0-9.]*\) (\([a-z-]*\) .*/\1 \2/p'; }
started() { systemctl show -p ActiveEnterTimestampMonotonic --value monitor-agent; }
# Everything a refused run must leave as it was.
machine() { { sha256sum "$BIN" "$ENVF" "$UNIT" 2>/dev/null; ls -R "$KEEP" 2>/dev/null; started; } | sha256sum; }
no_token_left() {
	! grep -rlsF "$TOKEN" /tmp /var/tmp --exclude-dir="$(basename "$DIR")" >/dev/null || fail "the token was left in a temporary file: $(grep -rlsF "$TOKEN" /tmp /var/tmp --exclude-dir="$(basename "$DIR")")"
	! grep -qF "$TOKEN" "$DIR/hub.log" || fail "the token is in the hub's log"
	[ "$(stat -c %a "$ENVF" 2>/dev/null || echo 600)" = 600 ] || fail "agent.env is not 0600"
}
uninstall_all() {
	sh "$ROOT/install.sh" --uninstall >/dev/null 2>&1 || true
	rm -rf "$KEEP" /opt/monitor/.custom-txn
	[ ! -e "$BIN" ] || fail "uninstall left the agent"
}

[ ! -e "$BIN" ] || fail "the runner already has an agent"

# ---- the hub, and in front of it a proxy that can corrupt what nodes receive ----
"$HUB" --listen "127.0.0.1:$PORT" --site "$SITE" --db "$DIR/hub.db" --themes "$DIR/themes" >"$DIR/hub.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the hub" 60 curl -fs "$URL/api/me"
echo none >"$DIR/tamper"
# /agent/custom/<file> is fetched whole from the hub and passed on, or altered
# as $DIR/tamper says (bootstrap, sig, binary, installer: one byte changed or
# added; gone-binary, gone-bootstrap: 404). Everything else, the agent's
# WebSocket included, is piped through untouched.
cat >"$DIR/proxy.py" <<'PY'
import asyncio, sys, urllib.request, urllib.error
tamper_file, hub, port = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
def body_for(path):
    mode = open(tamper_file).read().strip()
    name = path.rsplit("/", 1)[1]
    kind = ("bootstrap" if name == "bootstrap.sh" else "sig" if name.endswith(".sig") else
            "installer" if name == "install-custom.sh" else "binary" if name.endswith("-musl") else "")
    if mode == "gone-" + kind:
        return 404, b""
    try:
        b = urllib.request.urlopen(f"http://127.0.0.1:{hub}{path}", timeout=280).read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()
    if mode == kind == "installer" or mode == kind == "bootstrap":
        b += b"\n# altered\n"
    elif mode == kind and kind in ("sig", "binary"):
        b = b[:-1] + bytes([b[-1] ^ 1])
    return 200, b
async def pipe(r, w):
    try:
        while (b := await r.read(65536)): w.write(b); await w.drain()
    finally: w.close()
async def handle(r, w):
    head = await r.readuntil(b"\r\n\r\n")
    path = head.split(b" ", 2)[1].decode()
    if path.startswith("/agent/custom/"):
        code, body = await asyncio.to_thread(body_for, path)
        w.write(b"HTTP/1.1 %d X\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % (code, len(body)) + body)
        await w.drain(); w.close(); return
    hr, hw = await asyncio.open_connection("127.0.0.1", hub)
    hw.write(head); await hw.drain()
    await asyncio.gather(pipe(r, hw), pipe(hr, w))
async def main():
    async with await asyncio.start_server(handle, "127.0.0.1", port) as s: await s.serve_forever()
asyncio.run(main())
PY
python3 "$DIR/proxy.py" "$DIR/tamper" "$PORT" "$PROXY" >"$DIR/proxy.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the proxy" 30 curl -fs "$S/api/me"
PASSWORD=$(sed -n 's/.*Emergency password: //p' "$DIR/hub.log")
COOKIE=$(curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$PASSWORD\"}" \
	"$URL/api/auth/login" | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p')
admin() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$COOKIE" -H 'Origin: https://hub.test' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "$URL$2"
}
admin POST /api/nodes '{"name":"oneclick"}' >/dev/null
ID=$(admin GET /api/nodes | jq -r '.nodes[] | select(.name == "oneclick") | .id')
TOKEN=$(admin GET "/api/nodes/$ID/token" | jq -r .token)
exposure() { admin GET "/api/exposure/$ID" | jq -r "$1"; }
state_is() { [ "$(exposure .state)" = "$1" ]; }
one_node() { [ "$(admin GET /api/nodes | jq '.nodes | length')" = 1 ] || fail "the hub has more than one node"; }
connected() { admin GET /api/nodes | jq -e --argjson i "$ID" '.nodes[] | select(.id == $i) | .online' >/dev/null; }

# ---- what this hub reports and serves ----
admin GET /api/version | jq '.fork_agents' >"$DIR/fork.json"
SHA=$(jq -r .linux_bootstrap "$DIR/fork.json")
RELAY=$(jq -r .linux_relay "$DIR/fork.json")
LATEST=$(jq -r .linux_latest "$DIR/fork.json")
TAG=custom-linux-v$RELAY
for v in "$SHA" "$RELAY" "$LATEST"; do
	echo "$v" | grep -Eqx '[0-9a-f]{64}|[0-9]+(\.[0-9]+){3}' || fail "/api/version fork_agents incomplete (GitHub rate limit?): $(cat "$DIR/fork.json")"
done
[ "$SHA" = "$(sed -n 's/.*BOOTSTRAP_SHA256: &str = "\([0-9a-f]*\)".*/\1/p' "$ROOT/src/custom_agent.rs")" ] || fail "/api/version reports bootstrap $SHA"
curl -fsS "$S/agent/custom/bootstrap.sh" -o "$DIR/served.sh"
curl -fsSL "https://raw.githubusercontent.com/$AGENT/$TAG/scripts/custom-linux/bootstrap.sh" -o "$DIR/published.sh"
cmp -s "$DIR/served.sh" "$DIR/published.sh" || fail "the bootstrap served is not the agent repository's at $TAG"
[ "$(sha256sum <"$DIR/served.sh" | cut -d' ' -f1)" = "$SHA" ] || fail "the bootstrap served does not hash to $SHA"
pass "the hub serves $TAG's bootstrap byte for byte (SHA-256 $SHA); relay v$RELAY, GitHub latest v$LATEST"

panel() { node --input-type=module -e "import * as e from '$ROOT/web-admin/src/lib/editions.ts'; console.log($1)"; }
HUBCMD=$(panel "e.enhancedCommand('$S', '$TOKEN', 'hub', '$RELAY', '$SHA')")
GHCMD=$(panel "e.enhancedCommand('$S', '$TOKEN', 'github', '$LATEST', '$SHA')")
OFFICIAL="curl -fsSL $S/install.sh | sh -s -- --server $S --token $TOKEN"
echo "增强版 command: $(echo "$HUBCMD" | sed "s/$TOKEN/<token>/g")"
nogithub curl -fsS -o /dev/null --max-time 10 https://github.com 2>/dev/null && fail "GitHub is reachable through nogithub"

# 1. A fresh machine, no GitHub: the hub relays everything.
expect 0 "fresh install" nogithub sh -c "$HUBCMD"
grep -q "签名（密钥 c826f2eb00a37af9）与两个文件均已校验" "$DIR/out" || fail "no verification reported"
grep -q 'connected to the hub' "$DIR/out" || fail "connection not confirmed"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
wait_for "the first collection" 90 state_is ok
[ "$(exposure .collector.edition)" = custom-linux ] || fail "edition $(exposure .collector.edition)"
one_node
no_token_left
BASE=$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')
transcript "fresh machine, GitHub unreachable, the 增强版 command pasted once"
pass "fresh install from one command, GitHub unreachable: signed $RELAY verified, connected, exposure collected, one node"

# 2. The same command again: nothing to do, nothing restarted.
before=$(machine)
expect 0 "repeat" nogithub sh -c "$HUBCMD"
[ "$(machine)" = "$before" ] || fail "a repeated install changed the machine"
pass "repeated: idempotent, the agent not restarted"

# 3. Collection switched off on the node survives the installation command.
sh "$KEPT" --exposure off >"$DIR/out" 2>&1 || fail "exposure off"
wait_for "未开启" 90 state_is disabled
expect 0 "reinstall with collection off" nogithub sh -c "$HUBCMD"
grep -q '^MONITOR_EXPOSURE=1' "$ENVF" && fail "the command switched collection back on"
state_is disabled || fail "state $(exposure .state)"
sh "$KEPT" --exposure on >"$DIR/out" 2>&1 || fail "exposure on"
wait_for "collection again" 90 state_is ok
pass "collection off is kept by the installation command (hub: 未开启)"

# 4. Corrupted downloads and failed downloads: refused, nothing changed.
for mode in bootstrap gone-bootstrap sig binary installer gone-binary; do
	echo "$mode" >"$DIR/tamper"
	before=$(machine)
	expect 1 "tampered: $mode" nogithub sh -c "$HUBCMD"
	echo "$mode" >"$DIR/tamper"
	[ "$(machine)" = "$before" ] || fail "$mode: the machine changed"
	connected || fail "$mode: the agent is offline"
	echo "      $mode: $(grep -m1 'monitor-enhanced:' "$DIR/out")"
done
echo none >"$DIR/tamper"
no_token_left
pass "altered bootstrap, signature, binary or installer, and missing files: refused, machine and agent untouched"

# 5. The 「Linux」 tab: back to the official agent, same node.
expect 0 "custom -> official" sh -c "$OFFICIAL"
"$BIN" version >/dev/null 2>&1 && fail "still the custom binary"
wait_for "不支持" 90 state_is unsupported
admin GET "/api/exposure/$ID" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "something read as closed"
[ "$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')" = "$BASE" ] || fail "baseline changed"
one_node
pass "「Linux」 command on 增强版: official agent, same node, 不支持, baseline kept, nothing closed"

# 6. A release whose agent does not start: the official agent is put back.
mkdir -p "$(dirname "$DROPIN")"
printf '[Service]\nExecStartPre=/bin/sh -c "! %s version 2>/dev/null | grep -q custom-linux"\n' "$BIN" >"$DROPIN"
systemctl daemon-reload
systemctl restart monitor-agent
wait_for "the official agent" 60 connected
official=$(sha256sum "$BIN")
expect 1 "custom agent that cannot start" nogithub sh -c "$HUBCMD"
grep -q 'previous agent and its configuration are back in place' "$DIR/out" || fail "no rollback reported"
[ "$(sha256sum "$BIN")" = "$official" ] || fail "the official binary is not back"
grep -q '^MONITOR_EXPOSURE=' "$ENVF" && fail "exposure line left"
wait_for "the official agent again" 60 connected
rm -f "$DROPIN"
systemctl daemon-reload
pass "official -> 增强版 whose agent fails to start: official agent and configuration restored, connected"

# 7. The 「Linux 增强版」 command on the official agent: replaced, same node, collection on.
expect 0 "official -> custom" nogithub sh -c "$HUBCMD"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
wait_for "collection after the switch" 90 state_is ok
[ "$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')" = "$BASE" ] || fail "baseline changed"
one_node
transcript "official agent, the 增强版 command pasted once"
pass "「Linux 增强版」 command on the official agent: replaced, connected, collection on, same baseline"

# 8. The GitHub source.
expect 0 "GitHub source" sh -c "$GHCMD"
grep -q "github.com/$AGENT/releases/download/custom-linux-v$LATEST" "$DIR/out" || fail "not downloaded from GitHub"
grep -q "签名（密钥 c826f2eb00a37af9）与两个文件均已校验" "$DIR/out" || fail "no verification reported"
[ "$(version)" = "$LATEST custom-linux" ] || fail "installed $(version)"
pass "GitHub source: v$LATEST downloaded from GitHub, verified, installed or kept"

# 9. A node installed with custom Linux 1.3.0.1 (its own installer), then the command.
uninstall_all
expect 0 "official install" sh -c "$OFFICIAL"
L=$DIR/legacy
mkdir -m 0700 "$L"
gh release download custom-linux-v1.3.0.1 --repo "$AGENT" -D "$L" -p "monitor-agent-custom-$(uname -m)*" -p install-custom.sh
curl -fsSL "https://raw.githubusercontent.com/$AGENT/custom-linux-v1.3.0.1/custom/keys/c826f2eb00a37af9.pem" -o "$L/release.pem"
expect 0 "1.3.0.1 installer" sh "$L/install-custom.sh" --first-install --trust-key "$L/release.pem" --fingerprint "$FP" --exposure on
[ "$(version)" = "1.3.0.1 custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "1.3.0.1: exposure not on"
expect 0 "1.3.0.1 -> $RELAY" nogithub sh -c "$HUBCMD"
grep -q '本机已安装的增强版 agent 也已校验此发布' "$DIR/out" || fail "the installed 1.3.0.1 agent did not verify"
transcript "custom Linux 1.3.0.1 node, the 增强版 command pasted once"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure changed"
[ "$(sed -n 's/^version //p' "$KEEP/previous/monitor-agent-custom-$(uname -m).manifest")" = 1.3.0.1 ] || fail "1.3.0.1 not kept for rollback"
wait_for "the upgraded agent" 60 connected
one_node
pass "custom 1.3.0.1 (production release) -> $RELAY by one command: verified by the installed agent too, exposure kept, 1.3.0.1 kept for rollback"

# 10. The real dialog: what 「复制」 copies, run verbatim on a fresh machine.
uninstall_all
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj /CN=oneclick-e2e-ca \
	-keyout "$DIR/ca.key" -out "$DIR/ca.crt" 2>/dev/null
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=hub.test -keyout "$DIR/tls.key" -out "$DIR/tls.csr" 2>/dev/null
printf 'subjectAltName=DNS:hub.test\n' >"$DIR/san"
openssl x509 -req -in "$DIR/tls.csr" -CA "$DIR/ca.crt" -CAkey "$DIR/ca.key" -CAcreateserial -days 1 -extfile "$DIR/san" -out "$DIR/tls.crt" 2>/dev/null
cp "$DIR/ca.crt" /usr/local/share/ca-certificates/oneclick-e2e.crt
update-ca-certificates >/dev/null 2>&1
grep -q ' hub.test$' /etc/hosts || echo '127.0.0.1 hub.test' >>/etc/hosts
python3 -c '
import asyncio, ssl, sys
ctx = ssl.create_default_context(ssl.Purpose.CLIENT_AUTH); ctx.load_cert_chain(sys.argv[1], sys.argv[2])
async def pipe(r, w):
    try:
        while (b := await r.read(65536)): w.write(b); await w.drain()
    except Exception: pass
    finally: w.close()
async def handle(r, w):
    hr, hw = await asyncio.open_connection("127.0.0.1", int(sys.argv[3]))
    await asyncio.gather(pipe(r, hw), pipe(hr, w))
async def main():
    async with await asyncio.start_server(handle, "127.0.0.1", 443, ssl=ctx) as s: await s.serve_forever()
asyncio.run(main())' "$DIR/tls.crt" "$DIR/tls.key" "$PROXY" >"$DIR/tls.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "https://hub.test" 30 curl -fs "$SITE/api/me"
google-chrome --headless=new --no-sandbox --disable-gpu --remote-debugging-port="$CHROME_PORT" \
	--user-data-dir="$DIR/chrome" about:blank >"$DIR/chrome.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "Chrome" 30 curl -fs "http://127.0.0.1:$CHROME_PORT/json/list"
COPIED=$(node "$ROOT/scripts/custom-panel-command.mjs" "$CHROME_PORT" "$URL" "$COOKIE" oneclick "Linux 增强版" Hub) || fail "reading the dialog"
COPIED_GH=$(node "$ROOT/scripts/custom-panel-command.mjs" "$CHROME_PORT" "$URL" "$COOKIE" oneclick "Linux 增强版" GitHub) || fail "reading the dialog"
[ "$COPIED" = "$(panel "e.enhancedCommand('$SITE', '$TOKEN', 'hub', '$RELAY', '$SHA')")" ] || fail "the dialog copies something else: $COPIED"
[ "$COPIED_GH" = "$(panel "e.enhancedCommand('$SITE', '$TOKEN', 'github', '$LATEST', '$SHA')")" ] || fail "the dialog's GitHub command differs"
echo "copied from the dialog: $(echo "$COPIED" | sed "s/$TOKEN/<token>/g")"
# The agent's compiled-in roots (as upstream's) do not hold this test CA, so
# its connection cannot be confirmed here: exit 3, installed and running.
expect 3 "the dialog's command, verbatim" nogithub sh -c "$COPIED"
grep -q "签名（密钥 c826f2eb00a37af9）与两个文件均已校验" "$DIR/out" || fail "no verification reported"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
grep -qx "MONITOR_SERVER=$SITE" "$ENVF" || fail "server not recorded"
systemctl is-active -q monitor-agent || fail "not running"
no_token_left
transcript "fresh machine: the text the dialog's 复制 put on the clipboard, pasted as is"
pass "the text the dialog's 「复制」 copies, pasted as is on a fresh machine without GitHub: verified and installed (exit 3: test CA not in the agent's roots)"

# 11. BusyBox ash (Alpine): the same command, up to the verified installer.
uninstall_all
if command -v docker >/dev/null 2>&1; then
	docker run --rm --network host -e "CMD=$HUBCMD" alpine:3 sh -c \
		'apk add -q curl openssl coreutils >/dev/null && env https_proxy=http://127.0.0.1:9 no_proxy=127.0.0.1 sh -c "$CMD"' >"$DIR/out" 2>&1 || true
	grep -q "签名（密钥 c826f2eb00a37af9）与两个文件均已校验" "$DIR/out" || { sed "s/$TOKEN/<token>/g" "$DIR/out"; fail "Alpine: not verified"; }
	pass "Alpine (BusyBox ash): the command downloads, checks and verifies; the installer ran (no service manager in the container)"
else
	echo "SKIP  Alpine: no docker on this runner"
fi

rm -f /usr/local/share/ca-certificates/oneclick-e2e.crt
update-ca-certificates --fresh >/dev/null 2>&1 || true
echo "all one-command end-to-end checks passed"
