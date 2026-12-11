#!/bin/sh
# Enhanced fork (Phase 11.1): the agent lifecycle against a real hub, as root
# on a disposable runner (custom-ci only; it installs a system service). The
# commands are the ones the panel shows (since 11.1.1 the 增强版 tab's one
# command, its script served beside the test release), printed by web-admin/src/lib/editions.ts
# itself; the installs go through this branch's install.sh and one-command
# script, and the agent repository's installer (and, for the independent
# method, its bootstrap), with throwaway test keys:
#
#   fresh 增强版 install -> official update command refused -> 「Linux」 install
#   (back to official) -> 增强版 update command refused -> 「Linux 增强版」 install
#   (official -> custom) -> 增强版 update -> up-to-date update -> exposure off
#   kept by a reinstall
#
# with one node throughout, its connection confirmed each time, and the hub's
# exposure state following: ok, 不支持 with nothing closed, ok again.
#
#   custom-lifecycle-e2e.sh HUB AGENT_SRC WORK   (WORK from AGENT_SRC's ci-build.sh)
set -eu
HUB=$1
A=$(cd "$2" && pwd)
W=$3
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PORT=${E2E_PORT:-9971}
PROXY=$((PORT + 1))
URL=http://127.0.0.1:$PORT
S=http://127.0.0.1:$PROXY
NAME=monitor-agent-custom
ARCH=$(uname -m)
BIN=/opt/monitor/monitor-agent
ENVF=/opt/monitor/agent.env
KEPT=/opt/monitor/custom/current/install-custom.sh
EDITION=custom-linux-test
DIR=$(mktemp -d)
PIDS=""
cleanup() {
	status=$?
	# shellcheck disable=SC2086
	kill $PIDS 2>/dev/null || true
	if [ "$status" -ne 0 ]; then
		for log in hub proxy; do [ -f "$DIR/$log.log" ] && { echo "--- $log.log" >&2; tail -n 40 "$DIR/$log.log" >&2; }; done
		journalctl -u monitor-agent -n 30 --no-pager >&2 || true
	fi
	rm -rf "$DIR"
}
trap cleanup EXIT
fail() {
	echo "FAIL  $*" >&2
	[ ! -f "$DIR/out" ] || tail -n 20 "$DIR/out" >&2
	exit 1
}
pass() { echo "PASS  $*"; }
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
expect() { # CODE WHAT COMMAND...
	want=$1 what=$2
	shift 2
	rc=0
	"$@" >"$DIR/out" 2>&1 || rc=$?
	[ "$rc" = "$want" ] || { cat "$DIR/out"; fail "$what: exit $rc, expected $want"; }
}
version() { "$BIN" version 2>/dev/null | sed -n 's/^monitor-agent \([0-9.]*\) (\([a-z-]*\) .*/\1 \2/p'; }
started() { systemctl show -p ActiveEnterTimestampMonotonic --value monitor-agent; }

# ---- throwaway keys and test builds, made beforehand by the agent's own
# scripts/custom-linux/ci-build.sh WORK install.sh (not as root) ----
[ -x "$W/v1/$NAME-$ARCH-unknown-linux-musl" ] && [ -f "$W/key.pem" ] || fail "$W holds no test builds; run ci-build.sh first"
V1=$("$W/v1/$NAME-$ARCH-unknown-linux-musl" version | sed -n 's/^monitor-agent \([0-9.]*\) .*/\1/p')
V2=$("$W/v2/$NAME-$ARCH-unknown-linux-musl" version | sed -n 's/^monitor-agent \([0-9.]*\) .*/\1/p')
bundle() { # DIR FROM
	d=$W/$1
	rm -rf "$d"
	mkdir -p "$d"
	cp "$W/$2/$NAME-$ARCH-unknown-linux-musl" "$d/"
	sed "s/^EDITION_EXPECTED=.*/EDITION_EXPECTED=\"$EDITION\"/" "$A/scripts/custom-linux/install-custom.sh" >"$d/install-custom.sh"
	v=$("$d/$NAME-$ARCH-unknown-linux-musl" version | sed -n 's/^monitor-agent \([0-9.]*\) .*/\1/p')
	"$A/scripts/custom-linux/release.sh" manifest "$d" "$ARCH" "$v" 0123456789abcdef0123456789abcdef01234567 \
		2026-12-09T00:00:00Z "$("$A/scripts/custom-linux/release.sh" key-id "$W/pub.pem")" "$EDITION"
	openssl pkeyutl -sign -inkey "$W/key.pem" -rawin -in "$d/$NAME-$ARCH.manifest" -out "$d/$NAME-$ARCH.manifest.sig"
}
bundle r1 v1
bundle r2 v2
mkdir -p "$W/www"
relay() { ln -sfn "$W/$1" "$W/www/custom"; }
relay r1
# The owner's bootstrap, holding the throwaway key.
KEY="$("$A/scripts/custom-linux/release.sh" key-id "$W/pub.pem") $("$A/scripts/custom-linux/release.sh" fingerprint "$W/pub.pem") $(grep -v -- ----- "$W/pub.pem" | tr -d '\n')"
sed '1d;$d' "$A/scripts/custom-linux/bootstrap.sh" | awk -v k="$KEY" -v ed="$EDITION" '
	/^KEYS=/ { print "KEYS=\x27"; print k; print "\x27"; skip = 1; next }
	skip && /^\x27$/ { skip = 0; next }
	skip { next }
	/^EDITION=/ { print "EDITION=" ed; next }
	{ print }' >"$W/boot.sh"
# Phase 11.1.2: the one-command script, rendered as the hub renders it for
# its pin (here each test release, for this test edition), served beside it.
oneclick() { # DIR
	m=$(sha256sum "$W/$1/$NAME-$ARCH.manifest" | cut -d' ' -f1)
	v=$(sed -n 's/^version //p' "$W/$1/$NAME-$ARCH.manifest")
	sed -e "s/^EDITION=custom-linux$/EDITION=$EDITION/" -e "s/@PIN_VERSION@/$v/" -e "s/@PIN_X86_64@/$m/" -e "s/@PIN_AARCH64@/$m/" \
		"$ROOT/custom-linux-oneclick.sh" >"$W/$1/oneclick.sh"
	grep -qx "EDITION=$EDITION" "$W/$1/oneclick.sh" || fail "the test edition was not set in the script"
	sha256sum "$W/$1/oneclick.sh" | cut -d' ' -f1
}
SHA1=$(oneclick r1)
SHA2=$(oneclick r2)

# GitHub's runner images ship /opt world-writable, which the one-command
# script refuses to stage under (custom-oneclick-node.sh tests that refusal).
chmod 0755 /opt

# ---- the hub, and in front of it the relay a hub release would pin ----
"$HUB" --listen "127.0.0.1:$PORT" --db "$DIR/hub.db" --themes "$DIR/themes" >"$DIR/hub.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the hub" 60 curl -fs "$URL/api/me"
# /agent/custom/<file> from the test release; everything else, the agent's
# websocket included, passed through to the hub untouched.
python3 -c '
import asyncio, os, sys
files, hub = sys.argv[1], int(sys.argv[2])
async def pipe(r, w):
    try:
        while (b := await r.read(65536)): w.write(b); await w.drain()
    finally: w.close()
async def handle(r, w):
    head = await r.readuntil(b"\r\n\r\n")
    path = head.split(b" ", 2)[1].decode()
    if path.startswith("/agent/custom/"):
        f = os.path.join(files, os.path.basename(path))
        if os.path.isfile(f):
            body = open(f, "rb").read()
            w.write(b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(body) + body)
        else:
            w.write(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        await w.drain(); w.close(); return
    hr, hw = await asyncio.open_connection("127.0.0.1", hub)
    hw.write(head); await hw.drain()
    await asyncio.gather(pipe(r, hw), pipe(hr, w))
async def main():
    async with await asyncio.start_server(handle, "127.0.0.1", int(sys.argv[3])) as s: await s.serve_forever()
asyncio.run(main())
' "$W/www/custom" "$PORT" "$PROXY" >"$DIR/proxy.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the relay" 30 curl -fs "$S/api/me"
PASSWORD=$(sed -n 's/.*Emergency password: //p' "$DIR/hub.log")
COOKIE=$(curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$PASSWORD\"}" \
	"$URL/api/auth/login" | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: \(monitor_session=[^;]*\).*/\1/p')
admin() {
	curl -fsS -X "$1" -H "Cookie: $COOKIE" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "$URL$2"
}
admin POST /api/nodes '{"name":"lifecycle"}' >/dev/null
ID=$(admin GET /api/nodes | jq -r '.nodes[] | select(.name == "lifecycle") | .id')
TOKEN=$(admin GET "/api/nodes/$ID/token" | jq -r .token)
exposure() { admin GET "/api/exposure/$ID" | jq -r "$1"; }
state_is() { [ "$(exposure .state)" = "$1" ]; }
one_node() { [ "$(admin GET /api/nodes | jq '.nodes | length')" = 1 ] || fail "the hub has more than one node"; }

# ---- the panel's own commands ----
panel() { node --input-type=module -e "import * as e from '$ROOT/web-admin/src/lib/editions.ts'; console.log($1)"; }
LINE2=$(panel "e.enhancedLine('$S', '$TOKEN', 'hub', '$V2')")
INSTALL1=$(panel "e.enhancedCommand('$S', '$TOKEN', 'hub', '$V1', '$SHA1')")
INSTALL2=$(panel "e.enhancedCommand('$S', '$TOKEN', 'hub', '$V2', '$SHA2')")
OFFICIAL_INSTALL="curl -fsSL $S/install.sh | sh -s -- --server $S --token $TOKEN"
OFFICIAL_UPDATE=$(panel "e.guardOfficial('curl -fsSL $S/install.sh | sh -s -- --upgrade')")
ENHANCED_UPDATE=$(panel "e.enhancedUpgradeCommand('hub', '$V2')")
echo "增强版 command: $(echo "$INSTALL1" | sed "s/$TOKEN/<token>/")"
echo "增强版 update: $ENHANCED_UPDATE"

# 1. A fresh machine, the 「Linux 增强版」 tab: one command, connection confirmed.
[ ! -e "$BIN" ] || fail "the runner already has an agent"
expect 0 "fresh install" sh -c "$INSTALL1"
grep -q 'connected to the hub' "$DIR/out" || fail "connection not confirmed"
[ "$(version)" = "$V1 $EDITION" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
wait_for "the first collection" 60 state_is ok
[ "$(exposure .collector.edition)" = "$EDITION" ] || fail "edition $(exposure .collector.edition)"
one_node
BASE=$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')
pass "fresh 增强版 install from the panel's command: connected, exposure collected (state ok), one node"

# 2. The official update command on it: refused, nothing changed.
before=$(sha256sum "$BIN")
expect 0 "official update on 增强版" sh -c "$OFFICIAL_UPDATE"
grep -q '本机运行 Linux 增强版' "$DIR/out" || fail "no refusal message"
[ "$(sha256sum "$BIN")" = "$before" ] || fail "the binary changed"
pass "the official update command refuses a 增强版 machine and says which command to use"

# 3. The 「Linux」 tab's install command: back to official, same node.
expect 0 "official install" sh -c "$OFFICIAL_INSTALL"
"$BIN" version >/dev/null 2>&1 && fail "still the custom binary"
grep -q '^MONITOR_EXPOSURE=' "$ENVF" && fail "exposure line kept"
wait_for "不支持" 60 state_is unsupported
admin GET "/api/exposure/$ID" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "something read as closed"
[ "$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')" = "$BASE" ] || fail "baseline changed"
one_node
pass "「Linux」 install on a 增强版 machine: official agent, same node, 不支持, baseline kept, nothing closed"

# 4. The 增强版 update command on the official agent: refused.
expect 4 "增强版 update on official" sh -c "$ENHANCED_UPDATE"
grep -q 'never switches editions\|本机未安装 Linux 增强版' "$DIR/out" || fail "no refusal"
"$BIN" version >/dev/null 2>&1 && fail "the edition changed"
pass "the 增强版 update command never switches the official agent"

# 5. The 「Linux 增强版」 tab again: official -> custom, same node, exposure on.
expect 0 "official -> custom" sh -c "$INSTALL1"
[ "$(version)" = "$V1 $EDITION" ] || fail "installed $(version)"
wait_for "collection again" 60 state_is ok
admin GET "/api/exposure/$ID" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "something read as closed"
[ "$(admin GET "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort')" = "$BASE" ] || fail "baseline changed"
one_node
pass "「Linux 增强版」 install on an official machine: replaced, connected, same baseline"

# 6. The update page's 增强版 command: upgrade, then nothing to do.
relay r2
expect 0 "增强版 update" sh -c "$ENHANCED_UPDATE"
[ "$(version)" = "$V2 $EDITION" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure changed"
was=$(started)
expect 0 "增强版 update, up to date" sh -c "$ENHANCED_UPDATE"
[ "$(started)" = "$was" ] || fail "restarted"
pass "增强版 update: $V1 -> $V2 verified by the installed agent, exposure kept; repeated, nothing restarted"

# 7. Collection switched off locally survives a reinstall from the panel.
sh "$KEPT" --exposure off >"$DIR/out" 2>&1 || fail "exposure off"
wait_for "未开启" 60 state_is disabled
expect 0 "reinstall" sh -c "$INSTALL2"
grep -q '^MONITOR_EXPOSURE=' "$ENVF" && fail "a reinstall switched collection back on"
state_is disabled || fail "state $(exposure .state)"
one_node
pass "collection off on the node stays off through a reinstall; the hub shows 未开启"

# 8. The independent method (owner's bootstrap, the line alone) still works.
expect 0 "independent bootstrap" sh "$W/boot.sh" "$LINE2"
[ "$(version)" = "$V2 $EDITION" ] || fail "installed $(version)"
grep -q '^MONITOR_EXPOSURE=' "$ENVF" && fail "collection switched back on"
pass "独立可信安装: the owner's bootstrap with the panel's line alone still runs, setting kept"

sh "$ROOT/install.sh" --uninstall >/dev/null 2>&1 || true
echo "all lifecycle end-to-end checks passed"
