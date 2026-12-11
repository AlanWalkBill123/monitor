#!/bin/sh
# Enhanced fork (Phase 11.1.1, 11.1.2): the 「Linux 增强版」 installation command,
# one paste, against a real hub and the real, owner-signed releases: the
# custom-linux-v* release custom-linux-agent.pin names (through this hub's
# relay, or from GitHub), the one-command script this hub renders for it, and
# for the migration the published custom-linux-v1.3.0.1. CI only, as root on a
# disposable runner: it binds port 443, edits /etc/hosts and the CA store, and
# installs a system service or runs privileged containers.
#
#   custom-oneclick-e2e.sh HUB_BINARY TARGET
#
# TARGET is where the agent is installed:
#   host                 the runner itself (a GitHub-hosted VM)
#   ubuntu20 debian11    containers with systemd as init: OpenSSL 1.1.1
#   ubuntu24             a current release
#   debian12-noopenssl   no openssl program at all
#   alpine               BusyBox and OpenRC
# Containers share the runner's kernel and network; they are compatibility
# tests of each system's userland, init and tools, not of a full VM.
#
# The node side is scripts/custom-oneclick-node.sh. Its commands are the
# panel's own: from web-admin/src/lib/editions.ts for the hub's loopback
# address (the panel shows commands only for an https domain, and the agent's
# compiled-in roots trust no test certificate, so only loopback lets the hub
# see the agent connect), and the text the real dialog's 「复制」 copies in
# headless Chrome, for https://hub.test, run verbatim. Nodes run with GitHub
# unreachable unless the source is GitHub; the hub itself reaches GitHub.
set -eu
HUB=$1 TARGET=$2
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PORT=${E2E_PORT:-9981}
PROXY=$((PORT + 1))
URL=http://127.0.0.1:$PORT
S=http://127.0.0.1:$PROXY
CTL=$S/__tamper
SITE=https://hub.test
CHROME_PORT=$((PORT + 2))
AGENT=AlanWalkBill123/agent
CTR=oneclick-$TARGET
# Outside /tmp and /var/tmp, which the node side searches for a leaked token:
# the hub's own database holds it by design.
DIR=$(mktemp -d /root/oneclick.XXXXXX)
PIDS=""
cleanup() {
	status=$?
	if [ "$status" -ne 0 ]; then
		for log in hub proxy tls chrome; do [ -f "$DIR/$log.log" ] && { echo "--- $log.log" >&2; tail -n 40 "$DIR/$log.log" >&2; }; done
	fi
	docker rm -f "$CTR" >/dev/null 2>&1 || true
	# shellcheck disable=SC2086
	kill $PIDS 2>/dev/null || true
	# Started here, so waited for; Chrome's own children may still be
	# closing its profile, hence one retry.
	for pid in $PIDS; do wait "$pid" 2>/dev/null || true; done
	rm -f /usr/local/share/ca-certificates/oneclick-e2e.crt
	update-ca-certificates --fresh >/dev/null 2>&1 || true
	rm -rf "$DIR" 2>/dev/null || { sleep 3; rm -rf "$DIR"; }
}
trap cleanup EXIT
fail() {
	echo "FAIL  $*" >&2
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
case "$TARGET" in host | ubuntu20 | debian11 | ubuntu24 | debian12-noopenssl | alpine) ;; *) fail "unknown target $TARGET" ;; esac
ARCH=$(uname -m)

# ---- the hub, and in front of it a proxy that can corrupt what nodes receive ----
"$HUB" --listen "127.0.0.1:$PORT" --site "$SITE" --db "$DIR/hub.db" --themes "$DIR/themes" >"$DIR/hub.log" 2>&1 &
PIDS="$PIDS $!"
wait_for "the hub" 60 curl -fs "$URL/api/me"
echo none >"$DIR/tamper"
# /agent/custom/<file> is fetched whole from the hub and passed on, or altered
# as the last GET /__tamper/<mode> said (script, bootstrap, manifest,
# installer: one byte added; sig, binary: the last byte flipped, sizes kept;
# gone-<kind>: 404). Everything else, the agent's WebSocket included, is
# piped through untouched.
cat >"$DIR/proxy.py" <<'PY'
import asyncio, sys, urllib.request, urllib.error
tamper_file, hub, port = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
def kind_of(name):
    return ("script" if name == "oneclick.sh" else "bootstrap" if name == "bootstrap.sh" else
            "sig" if name.endswith(".sig") else "manifest" if name.endswith(".manifest") else
            "installer" if name == "install-custom.sh" else "binary" if name.endswith("-musl") else "")
def body_for(path):
    mode = open(tamper_file).read().strip()
    kind = kind_of(path.rsplit("/", 1)[1])
    if mode == "gone-" + kind:
        return 404, b""
    try:
        b = urllib.request.urlopen(f"http://127.0.0.1:{hub}{path}", timeout=280).read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()
    if mode == kind and kind in ("script", "bootstrap", "manifest", "installer"):
        b += b"\n# altered\n"
    elif mode == kind and kind in ("sig", "binary"):
        b = b[:-1] + bytes([b[-1] ^ 1])
    return 200, b
async def pipe(r, w):
    try:
        while (b := await r.read(65536)): w.write(b); await w.drain()
    except Exception: pass
    finally: w.close()
async def handle(r, w):
    head = await r.readuntil(b"\r\n\r\n")
    path = head.split(b" ", 2)[1].decode()
    if path.startswith("/__tamper/"):
        open(tamper_file, "w").write(path.rsplit("/", 1)[1])
        w.write(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); await w.drain(); w.close(); return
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
admin POST /api/nodes "{\"name\":\"oneclick-$TARGET\"}" >/dev/null
ID=$(admin GET /api/nodes | jq -r '.nodes[0].id')
TOKEN=$(admin GET "/api/nodes/$ID/token" | jq -r .token)

# ---- what this hub reports and serves ----
admin GET /api/version | jq '.fork_agents' >"$DIR/fork.json"
SHA=$(jq -r .linux_oneclick "$DIR/fork.json")
RELAY=$(jq -r .linux_relay "$DIR/fork.json")
read -r PIN_V PIN_TAG PIN_X PIN_A <<EOF
$(grep -v '^#' "$ROOT/custom-linux-agent.pin" | grep .)
EOF
[ "$RELAY" = "$PIN_V" ] || fail "/api/version reports relay $RELAY, the pin says $PIN_V"
echo "$SHA" | grep -Eqx '[0-9a-f]{64}' || fail "/api/version has no one-command script: $(cat "$DIR/fork.json")"
curl -fsS "$S/agent/custom/oneclick.sh" -o "$DIR/oneclick.sh"
[ "$(sha256sum <"$DIR/oneclick.sh" | cut -d' ' -f1)" = "$SHA" ] || fail "the script served does not hash to $SHA"
sed -e "s/@PIN_VERSION@/$PIN_V/" -e "s/@PIN_X86_64@/$PIN_X/" -e "s/@PIN_AARCH64@/$PIN_A/" "$ROOT/custom-linux-oneclick.sh" | cmp -s - "$DIR/oneclick.sh" ||
	fail "the script served is not custom-linux-oneclick.sh with the pin filled in"
pass "the hub serves its one-command script for $PIN_TAG (SHA-256 $SHA), manifests x86_64 ${PIN_X%"${PIN_X#????????????????}"}…, aarch64 ${PIN_A%"${PIN_A#????????????????}"}…"
curl -fsS "$S/agent/custom/bootstrap.sh" | cmp -s - "$ROOT/custom-linux-bootstrap.sh" ||
	fail "the custom.10 bootstrap is no longer served unchanged"

panel() { node --input-type=module -e "import * as e from '$ROOT/web-admin/src/lib/editions.ts'; console.log($1)"; }
HUBCMD=$(panel "e.enhancedCommand('$S', '$TOKEN', 'hub', '$RELAY', '$SHA')")
GHCMD=$(panel "e.enhancedCommand('$S', '$TOKEN', 'github', '$RELAY', '$SHA')")
echo "增强版 command: $(echo "$HUBCMD" | sed "s/$TOKEN/<token>/g")"

# ---- custom Linux 1.3.0.1 for this architecture, anchored by its manifest hash ----
L=$DIR/legacy
mkdir -m 0755 "$L"
gh release download custom-linux-v1.3.0.1 --repo "$AGENT" -D "$L" -p "monitor-agent-custom-$ARCH*" -p install-custom.sh
curl -fsSL "https://raw.githubusercontent.com/$AGENT/custom-linux-v1.3.0.1/custom/keys/c826f2eb00a37af9.pem" -o "$DIR/release.pem"
openssl pkeyutl -verify -pubin -inkey "$DIR/release.pem" -rawin -in "$L/monitor-agent-custom-$ARCH.manifest" \
	-sigfile "$L/monitor-agent-custom-$ARCH.manifest.sig" >/dev/null || fail "1.3.0.1's signature"
LEGACY_SHA=$(sha256sum <"$L/monitor-agent-custom-$ARCH.manifest" | cut -d' ' -f1)
chmod -R go-w "$L"

# ---- https://hub.test, and what the real dialog copies for it ----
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
EXPECT_HUB=$(panel "e.enhancedCommand('$SITE', '$TOKEN', 'hub', '$RELAY', '$SHA')")
EXPECT_GH=$(panel "e.enhancedCommand('$SITE', '$TOKEN', 'github', '$RELAY', '$SHA')")
if command -v google-chrome >/dev/null 2>&1; then
	google-chrome --headless=new --no-sandbox --disable-gpu --remote-debugging-port="$CHROME_PORT" \
		--user-data-dir="$DIR/chrome" about:blank >"$DIR/chrome.log" 2>&1 &
	PIDS="$PIDS $!"
	wait_for "Chrome" 30 curl -fs "http://127.0.0.1:$CHROME_PORT/json/list"
	COPIED=$(node "$ROOT/scripts/custom-panel-command.mjs" "$CHROME_PORT" "$URL" "$COOKIE" "oneclick-$TARGET" "Linux 增强版" Hub) || fail "reading the dialog"
	COPIED_GH=$(node "$ROOT/scripts/custom-panel-command.mjs" "$CHROME_PORT" "$URL" "$COOKIE" "oneclick-$TARGET" "Linux 增强版" GitHub) || fail "reading the dialog"
	[ "$COPIED" = "$EXPECT_HUB" ] || fail "the dialog copies something else: $COPIED"
	[ "$COPIED_GH" = "$EXPECT_GH" ] || fail "the dialog's GitHub command differs: $COPIED_GH"
	pass "the dialog's 「复制」 copies the generator's command for both sources, the pinned v$RELAY for each"
else
	# No Chrome for this architecture: the generator the dialog calls, whose
	# output the x86_64 runs compare with the dialog's clipboard.
	COPIED=$EXPECT_HUB
	echo "NOTE  no Chrome on this runner: the dialog's command taken from its generator (compared with the real dialog on x86_64)"
fi
echo "copied from the dialog: $(echo "$COPIED" | sed "s/$TOKEN/<token>/g")"

# ---- the machine the agent goes on ----
export TARGET URL COOKIE ID TOKEN S CTL HUBCMD GHCMD COPIED RELAY LEGACY_SHA
if [ "$TARGET" = host ]; then
	LEGACY=$L timeout 1800 sh "$ROOT/scripts/custom-oneclick-node.sh"
else
	case "$TARGET" in
	ubuntu20) FROM=ubuntu:20.04 ;;
	debian11) FROM=debian:11 ;;
	ubuntu24) FROM=ubuntu:24.04 ;;
	debian12-noopenssl) FROM=debian:12 ;;
	alpine) FROM=alpine:3.20 ;;
	esac
	mkdir "$DIR/image"
	if [ "$TARGET" = alpine ]; then
		# OpenRC started by hand under docker's init: rc_sys docker, and
		# loopback and net provided, as the agent's service needs net.
		cat >"$DIR/image/Dockerfile" <<EOF
FROM $FROM
RUN apk add --no-cache openrc curl ca-certificates jq strace && \\
    sed -i -e 's/^#\\?rc_sys=.*/rc_sys="docker"/' -e 's/^#\\?rc_provide=.*/rc_provide="loopback net"/' /etc/rc.conf && \\
    ! command -v openssl
CMD ["sleep", "infinity"]
EOF
	else
		# Debian 11's LTS ended in August 2026: its packages are on the archive.
		SOURCES=""
		[ "$TARGET" != debian11 ] || SOURCES="RUN printf 'deb http://archive.debian.org/debian bullseye main\\ndeb http://archive.debian.org/debian-security bullseye-security main\\n' >/etc/apt/sources.list && rm -f /etc/apt/sources.list.d/*"
		cat >"$DIR/image/Dockerfile" <<EOF
FROM $FROM
ENV DEBIAN_FRONTEND=noninteractive
$SOURCES
RUN apt-get -o Acquire::Check-Valid-Until=false update && apt-get install -y --no-install-recommends systemd systemd-sysv curl ca-certificates openssl jq strace procps && \\
    rm -rf /var/lib/apt/lists/* && \\
    systemctl mask systemd-logind.service getty.target console-getty.service systemd-udevd.service systemd-udevd-kernel.socket systemd-udevd-control.socket
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
EOF
	fi
	docker build -t "oneclick-e2e:$TARGET" "$DIR/image" >"$DIR/build.log" 2>&1 || { tail -n 40 "$DIR/build.log"; fail "building the $TARGET image"; }
	echo "image $TARGET: $FROM, $(docker run --rm "oneclick-e2e:$TARGET" sh -c '. /etc/os-release; echo "$PRETTY_NAME"; openssl version 2>/dev/null || echo no openssl')" | tr '\n' ' '; echo
	set -- -d --name "$CTR" --privileged --network host --add-host hub.test:127.0.0.1 -v "$ROOT/scripts:/e2e:ro" -v "$L:/legacy:ro"
	if [ "$TARGET" = alpine ]; then
		docker run "$@" --init "oneclick-e2e:$TARGET" >/dev/null
		docker exec "$CTR" sh -c 'mkdir -p /run/openrc && touch /run/openrc/softlevel && openrc default >/dev/null 2>&1; rc-status -r'
	else
		docker run "$@" --cgroupns=private --tmpfs /run --tmpfs /run/lock "oneclick-e2e:$TARGET" >/dev/null
		wait_for "systemd in the container" 60 sh -c "docker exec $CTR systemctl is-system-running 2>/dev/null | grep -Eqx 'running|degraded'"
	fi
	docker exec "$CTR" mkdir -p /usr/local/share/ca-certificates
	docker cp "$DIR/ca.crt" "$CTR:/usr/local/share/ca-certificates/oneclick-e2e.crt"
	docker exec "$CTR" update-ca-certificates >/dev/null 2>&1
	if [ "$TARGET" = debian12-noopenssl ]; then
		# The CA store stays; the openssl program goes.
		docker exec "$CTR" dpkg --purge --force-depends openssl >/dev/null 2>&1
		! docker exec "$CTR" sh -c 'command -v openssl' >/dev/null || fail "openssl is still installed"
	fi
	docker exec "$CTR" curl -fsS -o /dev/null "$SITE/api/me" || fail "the container does not reach https://hub.test through its CA store"
	docker exec -e TARGET -e URL -e COOKIE -e ID -e TOKEN -e S -e CTL -e HUBCMD -e GHCMD -e COPIED -e RELAY \
		-e LEGACY=/legacy -e LEGACY_SHA "$CTR" timeout 1800 sh /e2e/custom-oneclick-node.sh
fi
! grep -qF "$TOKEN" "$DIR/hub.log" || fail "the token is in the hub's log"
echo "all one-command end-to-end checks passed on $TARGET ($ARCH)"
