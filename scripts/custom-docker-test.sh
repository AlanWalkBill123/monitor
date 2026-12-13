#!/bin/bash
# Enhanced fork: container acceptance test for a hub image, run in the Docker
# Compose shape a deployment uses (named volume on /data, published port,
# environment). It upgrades from the official image, restarts, and rolls back:
#
#   1. Start the official image, add a node, settings and a running official
#      Linux agent.
#   2. Stop the stack and back up the volume (the consistent backup: the image
#      has no shell or sqlite3, and the database is idle once stopped).
#   3. Replace the image with the one under test on the same volume, then check
#      that data, settings and the password survived, the panel assets, the
#      fork's billing features, agent reconnection, install.sh, and the
#      signature-verified agent relay.
#   4. Restart, and check that state persisted.
#   5. Roll back: the official image on the upgraded volume, then the official
#      image on the restored pre-upgrade backup.
#
# Disposable data only, on loopback. Needs docker (with compose), curl, jq and
# sha256sum, plus network access to GitHub for the official agent.
#   scripts/custom-docker-test.sh <image-under-test> [official-image]
set -euo pipefail

IMAGE=$1
OFFICIAL=${2:-ghcr.io/monitor-probe/monitor:1.6.1}
# The hub relays upstream's latest official agent (src/main.rs), so the test
# compares with that release, whichever version it is.
AGENT_RELEASE=https://github.com/monitor-probe/agent/releases/latest/download
# The runner's own architecture: x86_64, or aarch64 on an arm64 runner.
ARCH=$(uname -m)
ASSET=monitor-agent-$ARCH-unknown-linux-musl
PORT=${PORT:-28080}
URL=http://127.0.0.1:$PORT
PROJECT=monitor-custom-test
W=$(mktemp -d)
AGENT_PID=
COOKIE=

cleanup() {
	status=$?
	[ -n "$AGENT_PID" ] && kill "$AGENT_PID" 2>/dev/null || true
	if [ "$status" -ne 0 ]; then
		docker compose -p "$PROJECT" -f "$W/compose.yml" logs --no-color 2>/dev/null | tail -50 >&2 || true
		[ -f "$W/agent.log" ] && tail -20 "$W/agent.log" >&2
	fi
	docker compose -p "$PROJECT" -f "$W/compose.yml" down -v >/dev/null 2>&1 || true
	rm -rf "$W"
}
trap cleanup EXIT

pass() { echo "PASS: $*"; }
fail() {
	echo "FAIL: $*" >&2
	exit 1
}
wait_for() {
	what=$1
	shift
	for _ in $(seq 120); do
		"$@" >/dev/null 2>&1 && return 0
		sleep 0.5
	done
	fail "timed out waiting for $what"
}

# The shape of a typical deployment: the image, a named volume on /data, the
# port and an environment variable. Only `image:` changes between versions.
cat >"$W/compose.yml" <<EOF
services:
  monitor:
    image: \${MONITOR_IMAGE}
    restart: unless-stopped
    ports: ["127.0.0.1:$PORT:28080"]
    environment:
      TZ: Asia/Shanghai
    volumes:
      - monitor-data:/data
volumes:
  monitor-data: {}
EOF
compose() { MONITOR_IMAGE=$1 docker compose -p "$PROJECT" -f "$W/compose.yml" "${@:2}"; }
VOLUME=${PROJECT}_monitor-data

up() {
	compose "$1" up -d --quiet-pull >/dev/null
	wait_for "the hub ($1)" curl -fs "$URL/api/me"
}
login() {
	COOKIE=$(curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$PASSWORD\"}" \
		"$URL/api/auth/login" | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: \(monitor_session=[^;]*\).*/\1/p')
	[ -n "$COOKIE" ] || fail "sign-in refused"
}
# What a browser on an https panel sends with a write.
call() {
	curl -fsS -H "Cookie: $COOKIE" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' "$@"
}
node() { call "$URL/api/nodes" | jq -c --arg n "$1" '.nodes[] | select(.name == $n)'; }
setting() { call "$URL/api/settings" | jq -r --arg k "$1" '.[$k] // ""'; }
online() { node legacy | jq -e '.online' >/dev/null; }
day() { TZ=Asia/Shanghai date -d "$1 days" +%F; }

# ---- the official agent, checked against its release's own checksums ----
curl -fsSL -o "$W/monitor-agent" "$AGENT_RELEASE/$ASSET"
curl -fsSL -o "$W/sha256sums.txt" "$AGENT_RELEASE/sha256sums.txt"
(cd "$W" && grep " $ASSET\$" sha256sums.txt | sed "s/$ASSET/monitor-agent/" | sha256sum -c --quiet) ||
	fail "official agent checksum"
chmod +x "$W/monitor-agent"
AGENT_SHA=$(sha256sum "$W/monitor-agent" | cut -d' ' -f1)

# ---- 1. the official image, as deployed today ----
docker pull -q "$OFFICIAL" >/dev/null
up "$OFFICIAL"
PASSWORD=$(compose "$OFFICIAL" logs --no-color | sed -n 's/.*Emergency password: //p' | head -1)
[ -n "$PASSWORD" ] || fail "no first-run password"
login
call -o /dev/null -X PUT -d '{"site_name":"迁移测试","notify_expiry":"30","notify_webhook_url":"http://127.0.0.1:9/"}' "$URL/api/settings"
# "legacy" runs the agent and is not due, so no quarter-hour pass may roll it
# during the test; "lapsed" has no agent and is three days overdue, and an
# offline node is never rolled.
for spec in "legacy:10" "lapsed:-3"; do
	call -o /dev/null -d "{\"name\":\"${spec%%:*}\"}" "$URL/api/nodes"
	call -o /dev/null -X PUT -d "{\"billing_cycle\":\"monthly\",\"expires_at\":\"$(day "${spec#*:}")\",\"price\":5,\"currency\":\"USD\"}" \
		"$URL/api/nodes/$(node "${spec%%:*}" | jq -r .id)"
done
ID=$(node legacy | jq -r .id)
LAPSED=$(node lapsed | jq -r .id)
LAPSED_EXPIRY=$(day -3)
TOKEN=$(call "$URL/api/nodes/$ID/token" | jq -r .token)
"$W/monitor-agent" --server "$URL" --token "$TOKEN" --interval 2 >"$W/agent.log" 2>&1 &
AGENT_PID=$!
wait_for "the official agent on the official hub" online
state() { call "$URL/api/nodes" | jq -c '[.nodes[] | {name, expires_at, billing_cycle, price, currency}] | sort_by(.name)'; }
BEFORE=$(state)
pass "official image $OFFICIAL with the latest official agent"

# ---- 2. consistent backup: stopped, then the volume copied ----
compose "$OFFICIAL" stop >/dev/null
docker run --rm -v "$VOLUME:/data:ro" -v "$W:/backup" busybox tar -C /data -cf /backup/backup.tar . ||
	fail "backup"
tar -tf "$W/backup.tar" | grep -q 'monitor.db$' || fail "backup has no monitor.db"
pass "volume backed up while stopped ($(du -h "$W/backup.tar" | cut -f1))"

# ---- 3. the image under test on the same volume ----
up "$IMAGE"
login
pass "same password signs in on $IMAGE"
[ "$(state)" = "$BEFORE" ] ||
	fail "node changed across the upgrade"
[ "$(setting site_name)" = "迁移测试" ] && [ "$(setting notify_expiry)" = 30 ] || fail "settings lost"
[ "$(call "$URL/api/settings" | jq -r .notify_webhook_url_set)" = true ] || fail "webhook lost"
[ "$(setting auto_renew)" = "" ] || fail "auto_renew should start unset (upstream behaviour)"
pass "nodes, settings and notification config preserved"

wait_for "the agent to reconnect to $IMAGE" online
pass "the official agent reconnected"

# Panel assets: the fork's pages are in the embedded bundle.
[ "$(curl -s -o /dev/null -w '%{redirect_url}' "$URL/admin")" = "$URL/admin/overview" ] || fail "/admin landing"
HTML=$(curl -fsS "$URL/admin/overview")
JS=$(printf '%s' "$HTML" | grep -o '/admin/assets/[^"]*\.js' | head -1)
[ -n "$JS" ] || fail "no script in the panel page"
curl -fsS --compressed "$URL$JS" >"$W/panel.js"
for text in 续费提醒 异常节点 已过期 在线节点自动顺延到期时间 确认已续费; do
	grep -q "$text" "$W/panel.js" || fail "panel bundle lacks $text"
done
pass "panel assets: /admin -> /admin/overview, dashboard and settings strings present"

# Billing: expired, auto_renew round trip, renewal through the node API.
[ "$(node lapsed | jq .expires_in)" = -3 ] || fail "expires_in"
call -o /dev/null -X PUT -d '{"auto_renew":"off"}' "$URL/api/settings"
[ "$(setting auto_renew)" = off ] || fail "auto_renew not stored"
call -o /dev/null -X PUT -d '{"auto_renew":"maybe"}' "$URL/api/settings" 2>/dev/null && fail "bad auto_renew accepted"
[ "$(state)" = "$BEFORE" ] || fail "toggling changed a date"
NEXT=$(TZ=UTC date -d "$LAPSED_EXPIRY +1 month" +%F)
call -o /dev/null -X PUT -d "{\"expires_at\":\"$NEXT\"}" "$URL/api/nodes/$LAPSED"
[ "$(node lapsed | jq -r .expires_at)" = "$NEXT" ] || fail "renewal write"
call -o /dev/null -X PUT -d "{\"expires_at\":\"$LAPSED_EXPIRY\"}" "$URL/api/nodes/$LAPSED"
pass "auto_renew stored and validated, toggling keeps dates, renewal writes through PUT /api/nodes/{id}"

# Linux install path and the signature-verified relay, untouched.
curl -fsS "$URL/install.sh" | grep -q monitor-agent || fail "install.sh"
curl -fsS -o "$W/relayed" "$URL/agent/$ARCH" || fail "agent relay"
[ "$(sha256sum "$W/relayed" | cut -d' ' -f1)" = "$AGENT_SHA" ] || fail "relayed agent differs from the signed release"
pass "install.sh served; /agent/$ARCH relays the signed official agent byte for byte"

# ---- 4. restart ----
compose "$IMAGE" restart >/dev/null
wait_for "the hub after restart" curl -fs "$URL/api/me"
[ "$(setting auto_renew)" = off ] || fail "session or setting lost on restart"
[ "$(state)" = "$BEFORE" ] || fail "date changed on restart"
wait_for "the agent after restart" online
pass "restart: session, settings, dates and agent connection persist"

# ---- 5. rollback ----
compose "$IMAGE" stop >/dev/null
up "$OFFICIAL"
login
[ "$(state)" = "$BEFORE" ] ||
	fail "official image misreads the upgraded volume"
[ "$(call "$URL/api/settings" | jq -r 'has("auto_renew")')" = false ] || fail "official image exposes auto_renew"
pass "rollback in place: official image opens the upgraded volume; auto_renew is ignored (upstream auto-renew resumes)"

compose "$OFFICIAL" stop >/dev/null
docker run --rm -v "$VOLUME:/data" -v "$W:/backup:ro" busybox sh -c \
	'rm -rf /data/* && tar -C /data -xf /backup/backup.tar && chown -R 65534:65534 /data'
up "$OFFICIAL"
login
[ "$(state)" = "$BEFORE" ] || fail "restore"
wait_for "the agent after restore" online
pass "rollback from backup: official image on the restored pre-upgrade volume"

echo "all container checks passed for $IMAGE on $ARCH"
