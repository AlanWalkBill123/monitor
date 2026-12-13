#!/bin/bash
# Enhanced fork: upgrade from the previous published custom release to the
# image under test, and roll back to it, on one volume, with the fork's own
# data in it. custom-docker-test.sh covers the official image; this covers the
# custom release a production hub actually runs, including a new upstream
# baseline (custom.13 on v1.6.0 to v1.6.1-custom.1: rusqlite 0.44, SQLite
# 3.55.0). Disposable data, loopback and the Docker bridge only.
#
#   scripts/custom-release-upgrade-test.sh NEW_IMAGE OLD_IMAGE
#
# 1. OLD: a node with billing, settings, an asset record, a recovery project
#    with one payment, finance and analysis settings, 外部接入 on with one
#    credential.
# 2. A consistent volume backup while stopped (DEPLOYMENT.md §1).
# 3. NEW on the same volume: everything read back unchanged, the credential
#    still served; then a change made by NEW and a panel backup taken by NEW.
# 4. Roll back in place to OLD: NEW's change and both credentials read back.
# 5. OLD restores NEW's panel backup (數據 → 恢复): the data comes back and every
#    credential is voided, as for any restore (AI.md, "备份与恢复").
# 6. OLD on the volume backup from step 2, then NEW again on it.
set -euo pipefail
NEW=$1 OLD=$2
NAME=custom-upgrade-test VOL=custom-upgrade-test MAIN=127.0.0.1:28120
W=$(mktemp -d)
cleanup() { docker rm -f $NAME >/dev/null 2>&1 || true; docker volume rm $VOL >/dev/null 2>&1 || true; rm -rf "$W"; }
trap cleanup EXIT
cleanup
W=$(mktemp -d)

run() {
	docker rm -f $NAME >/dev/null 2>&1 || true
	docker run -d --name $NAME -v $VOL:/data -p $MAIN:28080 "$1" --ai-listen 0.0.0.0:28082 >/dev/null
	for _ in $(seq 60); do curl -fsS -o /dev/null "http://$MAIN/api/me" 2>/dev/null && break; sleep 1; done
	IP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' $NAME)
	local pw
	pw=$(docker logs $NAME 2>&1 | sed -n 's/.*Emergency password: //p' | head -1)
	if [ -n "$pw" ]; then echo "$pw" >"$W/pw"; fi
	curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$(cat "$W/pw")\"}" "http://$MAIN/api/auth/login" |
		tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p' >"$W/cookie"
	sleep 1
}
stop() { docker stop -t 10 $NAME >/dev/null; }
A() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "http://$MAIN$2"
}
cred() { A POST /api/ai-admin/credentials "{\"name\":\"$1\",\"assistant\":\"script\",\"protocols\":[\"api\"],\"nodes\":{\"mode\":\"all\"},\"scopes\":[\"monitor.status\",\"monitor.assets\"],\"days\":7}" | jq -r .secret; }
ai() {
	curl -sS -o /dev/null -w '%{http_code}' --max-time 5 -H "Authorization: Bearer $1" "http://$IP:28082/api/ai/v1/" 2>/dev/null || echo unreachable
}
# The fork's stored state as the panel reads it; volatile fields left out.
# Payments are listed for a bounded window around today.
FROM=$(date -u -d '-40 days' +%F) TO=$(date -u -d '+40 days' +%F)
snap() {
	A GET /api/nodes | jq -c '[.nodes[] | {name, expires_at, billing_cycle, price, currency}] | sort_by(.name)'
	A GET /api/settings | jq -c '{site_name, auto_renew, notify_expiry}'
	A GET "/api/assets/$ID" | jq -c .asset
	A GET "/api/assets/$ID/recovery" | jq -c '[.book.projects[] | {id, name, amount, currency, cycle, due, last_paid, status}]'
	A GET "/api/assets/payments?from=$FROM&to=$TO" | jq -c '[.payments[] | {id, project, amount, currency, paid_on}]'
	A GET /api/assets/config | jq -c .config
	A GET /api/analysis/config | jq -c .config
}
creds() { A GET /api/ai-admin/status | jq -c '[.credentials[] | {name, status}] | sort_by(.name)'; }
FAILED=0
expect() {
	local label=$1 want=$2 got=$3
	if [ "$got" = "$want" ]; then echo "| $label | ok |"; else echo "| $label | **FAIL**: expected \`$want\`, got \`$got\` |"; FAILED=1; fi
}
echo "| step | |"
echo "|---|---|"

# ---- 1. the previous release, with the fork's data ----
run "$OLD"
A POST /api/nodes '{"name":"upgrade-node"}' >/dev/null
ID=$(A GET /api/nodes | jq -r '.nodes[] | select(.name == "upgrade-node") | .id')
EXPIRES=$(date -u -d '+20 days' +%F)
A PUT "/api/nodes/$ID" "{\"billing_cycle\":\"monthly\",\"expires_at\":\"$EXPIRES\",\"price\":7,\"currency\":\"EUR\"}" >/dev/null
A PUT /api/settings '{"site_name":"升级测试","auto_renew":"off","notify_expiry":"30"}' >/dev/null
A PUT "/api/assets/$ID" '{"purposes":["出租"],"important":true,"intent":"keep","provider":"Example","notes":"升级前","services":[{"name":"web","note":""}]}' >/dev/null
# A project five days overdue, then paid today.
DUE=$(date -u -d '-5 days' +%F)
VERSION=$(A GET "/api/assets/$ID/recovery" | jq -c .book.version)
A PUT "/api/assets/$ID/recovery" "{\"version\":$VERSION,\"projects\":[{\"name\":\"rent\",\"amount\":5,\"currency\":\"USD\",\"cycle\":\"monthly\",\"due\":\"$DUE\"}]}" >/dev/null
PID=$(A GET "/api/assets/$ID/recovery" | jq -r '.book.projects[0].id')
NEXT=$(date -u -d "$DUE +1 month" +%F)
A POST "/api/assets/$ID/recovery/$PID/payments" "{\"request\":\"req-upgrade-1\",\"expect_due\":\"$DUE\",\"amount\":5,\"currency\":\"USD\",\"paid_on\":\"$(date -u +%F)\",\"period_from\":\"$DUE\",\"period_to\":\"$NEXT\",\"next_due\":\"$NEXT\"}" >/dev/null
A PUT /api/ai-admin/config '{"enabled":true}' >/dev/null
OLDCRED=$(cred before)
expect "old: credential served" 200 "$(ai "$OLDCRED")"
expect "old: one payment recorded" 1 "$(A GET "/api/assets/payments?from=$FROM&to=$TO" | jq '.payments | length')"
S0=$(snap)
[ -n "$S0" ] || { echo "no state read"; exit 1; }

# ---- 2. consistent backup, stopped ----
stop
docker run --rm -v $VOL:/data:ro -v "$W:/backup" busybox tar -C /data -cf /backup/volume.tar .
expect "volume backup holds monitor.db" yes "$(tar -tf "$W/volume.tar" | grep -q 'monitor.db$' && echo yes || echo no)"

# ---- 3. the image under test ----
run "$NEW"
expect "new: fork data unchanged" "$S0" "$(snap)"
expect "new: credential from the old release served" 200 "$(ai "$OLDCRED")"
expect "new: no credential voided by the upgrade" '[{"name":"before","status":"active"}]' "$(creds)"
A PUT "/api/assets/$ID" '{"purposes":["出租"],"important":true,"intent":"keep","provider":"Example","notes":"升级后","services":[{"name":"web","note":""}]}' >/dev/null
NEWCRED=$(cred after)
expect "new: credential it issued served" 200 "$(ai "$NEWCRED")"
S1=$(snap)
curl -fsS -H "Cookie: monitor_session=$(cat "$W/cookie")" "http://$MAIN/api/db/backup" -o "$W/panel.db"
expect "new: panel backup is a SQLite database" "SQLite format 3" "$(head -c 15 "$W/panel.db")"
docker restart -t 10 $NAME >/dev/null
for _ in $(seq 60); do curl -fsS -o /dev/null "http://$MAIN/api/me" 2>/dev/null && break; sleep 1; done
sleep 1
expect "new: state survives a restart" "$S1" "$(snap)"

# ---- 4. roll back in place ----
stop
run "$OLD"
expect "rollback: data written by the new release read back" "$S1" "$(snap)"
expect "rollback: old credential served" 200 "$(ai "$OLDCRED")"
expect "rollback: credential issued by the new release served" 200 "$(ai "$NEWCRED")"

# ---- 5. the old release restores the new release's panel backup ----
size=$(stat -c %s "$W/panel.db")
curl -fsS -X POST -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
	-H 'content-type: application/octet-stream' --data-binary "@$W/panel.db" "http://$MAIN/api/db/restore?offset=0&total=$size" >/dev/null
for _ in $(seq 60); do curl -fsS -o /dev/null "http://$MAIN/api/me" 2>/dev/null && break; sleep 1; done
run "$OLD"
expect "old restores the new panel backup: data" "$S1" "$(snap)"
expect "old restores the new panel backup: every credential voided" true "$(A GET /api/ai-admin/status | jq '[.credentials[] | .status != "active"] | all')"
expect "old restores the new panel backup: the credential is refused" refused "$(ai "$NEWCRED" | sed 's/^[45][0-9][0-9]$/refused/')"

# ---- 6. the pre-upgrade volume backup, then forward again ----
stop
docker run --rm -v $VOL:/data -v "$W:/backup:ro" busybox sh -c 'rm -rf /data/* && tar -C /data -xf /backup/volume.tar && chown -R 65534:65534 /data'
run "$OLD"
expect "old on the pre-upgrade volume backup" "$S0" "$(snap)"
run "$NEW"
expect "new on the pre-upgrade volume backup" "$S0" "$(snap)"
echo
echo "old: $OLD"
echo "new: $NEW"
exit $FAILED
