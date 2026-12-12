#!/bin/bash
# Enhanced fork (custom.13): upgrade from custom.12 and roll back to it, with
# the published custom.12 image and the image under test on one volume
# (custom/AI.md, "从 custom.12 升级"). Disposable data, loopback and the
# Docker bridge only.
#
# custom.12 served a credential only on a listener with --ai-allow-peer when
# the address was a wildcard. custom.13 keeps every such credential within
# that boundary until an administrator confirms it; credentials issued by
# custom.13 carry the stored reach custom.12 needs, so a rollback serves
# them. Both directions, with the real binaries.
#
#   scripts/custom-ai-upgrade-test.sh NEW_IMAGE OLD_IMAGE
set -euo pipefail
NEW=$1 OLD=$2
NAME=monitor-ai-upgrade
VOL=monitor-ai-upgrade-data
MAIN=127.0.0.1:28095
W=$(mktemp -d)
trap 'docker rm -f $NAME >/dev/null 2>&1 || true; docker volume rm $VOL >/dev/null 2>&1 || true' EXIT
docker volume rm $VOL >/dev/null 2>&1 || true

# run IMAGE [--ai-allow-peer ...]: the AI port is reached on the container's
# bridge address, so the hub's TCP peer is the bridge gateway.
run() {
	local image=$1
	shift
	docker rm -f $NAME >/dev/null 2>&1 || true
	docker run -d --name $NAME -v $VOL:/data -p $MAIN:28080 "$image" --ai-listen 0.0.0.0:28082 "$@" >/dev/null
	for _ in $(seq 60); do curl -fsS -o /dev/null "http://$MAIN/api/me" 2>/dev/null && break; sleep 1; done
	IP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' $NAME)
	GW=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.Gateway}}{{end}}' $NAME)
	local pw
	pw=$(docker logs $NAME 2>&1 | sed -n 's/.*Emergency password: //p' | head -1)
	if [ -n "$pw" ]; then echo "$pw" >"$W/pw"; fi
	curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$(cat "$W/pw")\"}" "http://$MAIN/api/auth/login" |
		tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p' >"$W/cookie"
	sleep 1
}
A() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "http://$MAIN$2"
}
cred() { A POST /api/ai-admin/credentials "{\"name\":\"$1\",\"assistant\":\"script\",\"protocols\":[\"api\"],\"nodes\":{\"mode\":\"all\"},\"scopes\":[\"monitor.status\"],\"days\":7}" | jq -r .secret; }
status() {
	local rc=0 out
	out=$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 -H "Authorization: Bearer $1" "http://$IP:28082/api/ai/v1/" 2>/dev/null) || rc=$?
	case $rc in 0) echo "$out" ;; 7) echo refused ;; 28) echo timeout ;; 52 | 56) echo closed ;; *) echo "error$rc" ;; esac
}
FAILED=0
expect() {
	local label=$1 want=$2 got=$3
	if [ "$got" = "$want" ]; then echo "| $label | $want | $got | ok |"; else echo "| $label | $want | $got | **FAIL** |"; FAILED=1; fi
}
echo "| step | expected | got | |"
echo "|---|---|---|---|"

# 1. custom.12, as deployed: wildcard plus --ai-allow-peer (it needs one).
run "$OLD" --ai-allow-peer 172.16.0.0/12
L=$(cred legacy)
A PUT /api/ai-admin/config '{"enabled":true}' >/dev/null
expect "custom.12: its own credential" 200 "$(status "$L")"

# 2. custom.13 with the same flags: within custom.12's boundary, served.
run "$NEW" --ai-allow-peer 172.16.0.0/12
expect "custom.13, same flags: custom.12 credential" 200 "$(status "$L")"
expect "custom.13: it is listed as awaiting confirmation" true "$(A GET /api/ai-admin/status | jq -r '[.credentials[] | select(.name == "legacy") | .needs_confirmation][0]')"
expect "custom.13: no credential voided by the upgrade" 0 "$(A GET /api/ai-admin/status | jq '[.credentials[] | select(.status != "active")] | length')"

# 3. custom.13 without --ai-allow-peer: wider than custom.12 ever served.
run "$NEW"
expect "custom.13, no allow-peer: listener starts, no token" 401 "$(status "")"
expect "custom.13, no allow-peer: custom.12 credential refused" 403 "$(status "$L")"
expect "  logged as legacy_network" true "$(A GET '/api/ai-admin/audit?limit=50' | jq '[.events[] | select(.reason == "legacy_network")] | length > 0')"
N=$(cred neutral)
expect "custom.13, no allow-peer: credential issued by custom.13" 200 "$(status "$N")"
id=$(A GET /api/ai-admin/status | jq -r '.credentials[] | select(.name == "legacy") | .id')
A POST "/api/ai-admin/credentials/$id/confirm" >/dev/null
expect "custom.13, no allow-peer: custom.12 credential after 确认" 200 "$(status "$L")"

# 4. Roll back to custom.12 (which needs --ai-allow-peer on a wildcard).
run "$OLD"
expect "rollback, custom.12 without allow-peer: no AI listener" refused "$(status "$N")"
expect "rollback, custom.12 without allow-peer: monitoring up" 200 "$(curl -s -o /dev/null -w '%{http_code}' "http://$MAIN/api/me")"
run "$OLD" --ai-allow-peer 172.16.0.0/12
expect "rollback, custom.12: confirmed custom.12 credential" 200 "$(status "$L")"
expect "rollback, custom.12: credential issued by custom.13" 200 "$(status "$N")"

# 5. Forward again: the confirmation survived the rollback.
run "$NEW"
expect "custom.13 again, no allow-peer: confirmed credential" 200 "$(status "$L")"
expect "custom.13 again: credential issued by custom.13" 200 "$(status "$N")"
echo
echo "custom.13 log: $(docker logs $NAME 2>&1 | grep -m1 'AI listener')"
exit $FAILED
