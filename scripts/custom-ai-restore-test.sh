#!/bin/bash
# Enhanced fork (Phase 12): every supported restore voids every AI
# credential, run against the container image in the deployment shape (named
# volume on /data), with the commands of custom/DEPLOYMENT.md verbatim.
#
# Each case takes a backup while two credentials work (A and B), revokes A,
# restores the backup, re-enables the integration, and requires both A and B
# to be refused: the backup predates the revocation and was made by this very
# installation, so its generation matches.
#
#   1. panel: 数据 → 备份 downloaded, then uploaded to 数据 → 恢复;
#   2. volume, current procedure: tar without the state file, rm -rf + tar -x
#      + rm -f the state file;
#   3. volume, a tar from the older procedure (state file inside) restored
#      with the older command (state file kept): caught by the new inode.
#
# Disposable data on loopback only. Needs docker, curl, jq.
#   scripts/custom-ai-restore-test.sh <image>
set -euo pipefail
IMAGE=$1
NAME=monitor-ai-restore
VOL=monitor-ai-restore-data
MAIN=127.0.0.1:28091 AI=127.0.0.1:28092
W=$(mktemp -d)
trap 'docker rm -f $NAME >/dev/null 2>&1 || true; docker volume rm $VOL >/dev/null 2>&1 || true' EXIT

start() {
	docker rm -f $NAME >/dev/null 2>&1 || true
	docker run -d --name $NAME -v $VOL:/data -p $MAIN:28080 -p $AI:28082 "$IMAGE" --ai-listen 0.0.0.0:28082 --ai-allow-peer 0.0.0.0/0 >/dev/null
	for _ in $(seq 60); do curl -fsS -o /dev/null "http://$MAIN/api/me" 2>/dev/null && return; sleep 1; done
	docker logs $NAME | tail -20
	return 1
}
stop() { docker stop $NAME >/dev/null; }
login() {
	local pw
	pw=$(docker logs $NAME 2>&1 | sed -n 's/.*Emergency password: //p' | head -1)
	[ -n "$pw" ] && echo "$pw" >"$W/pw"
	curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$(cat "$W/pw")\"}" "http://$MAIN/api/auth/login" |
		tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p' >"$W/cookie"
}
A() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
		-H 'content-type: application/json' ${3:+-d "$3"} "http://$MAIN$2"
}
cred() { A POST /api/ai-admin/credentials "{\"name\":\"$1\",\"assistant\":\"script\",\"protocols\":[\"api\"],\"nodes\":{\"mode\":\"all\"},\"scopes\":[\"monitor.status\"],\"days\":7}"; }
enable() { A PUT /api/ai-admin/config '{"enabled":true}' >/dev/null; }
status() { curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $1" "http://$AI/api/ai/v1/"; }
expect() {
	local label=$1 want=$2 tok=$3 got
	got=$(status "$tok")
	if [ "$got" = "$want" ]; then echo "| $label | $want | $got | ok |"; else echo "| $label | $want | $got | **FAIL** |"; FAILED=1; fi
}
FAILED=0
echo "| step | expected | got | |"
echo "|---|---|---|---|"

# Prepare: two working credentials, A and B.
prepare() {
	docker rm -f $NAME >/dev/null 2>&1 || true
	docker volume rm $VOL >/dev/null 2>&1 || true
	start
	login
	local a b
	a=$(cred A) b=$(cred B)
	echo "$a" | jq -r .secret >"$W/A"
	echo "$a" | jq -r .id >"$W/A.id"
	echo "$b" | jq -r .secret >"$W/B"
	enable
	expect "$1: A before backup" 200 "$(cat "$W/A")"
	expect "$1: B before backup" 200 "$(cat "$W/B")"
}
revoke_a() {
	A POST "/api/ai-admin/credentials/$(cat "$W/A.id")/revoke" >/dev/null
	expect "$1: A revoked" 401 "$(cat "$W/A")"
	expect "$1: B still works" 200 "$(cat "$W/B")"
}
after() {
	login
	local on
	on=$(A GET /api/ai-admin/status | jq -r .enabled)
	echo "| $1: integration enabled after restore | false | $on | $([ "$on" = false ] && echo ok || { FAILED=1; echo '**FAIL**'; }) |"
	enable
	expect "$1: A after restore + re-enable" 401 "$(cat "$W/A")"
	expect "$1: B after restore + re-enable" 401 "$(cat "$W/B")"
	echo "| $1: credential states | void | $(A GET /api/ai-admin/status | jq -r '[.credentials[] | .status + "/" + .void_reason] | unique | join(",")') | |"
	local fresh
	fresh=$(cred C | jq -r .secret)
	expect "$1: a newly issued credential" 200 "$fresh"
}

# 1. The panel.
prepare panel
curl -fsS -H "Cookie: monitor_session=$(cat "$W/cookie")" "http://$MAIN/api/db/backup" -o "$W/panel.db"
revoke_a panel
size=$(stat -c %s "$W/panel.db")
curl -fsS -X POST -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' -H 'Sec-Fetch-Site: same-origin' \
	-H 'content-type: application/octet-stream' --data-binary "@$W/panel.db" "http://$MAIN/api/db/restore?offset=0&total=$size" >/dev/null
after panel

# 2. The volume, current procedure (custom/DEPLOYMENT.md, verbatim but for paths).
prepare "volume (current)"
stop
docker run --rm -v $VOL:/data:ro -v "$W":/backup busybox \
	tar -C /data --exclude ./monitor-ai.state -cf /backup/monitor-data-new.tar .
tar -tf "$W/monitor-data-new.tar" | grep -q monitor-ai.state && { echo "| backup excludes the state file | yes | no | **FAIL** |"; FAILED=1; } ||
	echo "| volume (current): backup excludes the state file | yes | yes | ok |"
docker start $NAME >/dev/null && sleep 2
revoke_a "volume (current)"
stop
docker run --rm -v $VOL:/data -v "$W":/backup busybox \
	sh -c 'rm -rf /data/* && tar -C /data -xf /backup/monitor-data-new.tar && rm -f /data/monitor-ai.state && chown -R 65534:65534 /data'
docker start $NAME >/dev/null && sleep 2
after "volume (current)"

# 3. A tar from the older procedure, state file inside, restored the old way.
prepare "volume (old tar, state kept)"
stop
docker run --rm -v $VOL:/data:ro -v "$W":/backup busybox tar -C /data -cf /backup/monitor-data-old.tar .
tar -tf "$W/monitor-data-old.tar" | grep -q monitor-ai.state && echo "| old tar contains the state file | yes | yes | ok |"
docker start $NAME >/dev/null && sleep 2
revoke_a "volume (old tar, state kept)"
stop
docker run --rm -v $VOL:/data -v "$W":/backup busybox \
	sh -c 'rm -rf /data/* && tar -C /data -xf /backup/monitor-data-old.tar && chown -R 65534:65534 /data'
docker start $NAME >/dev/null && sleep 2
after "volume (old tar, state kept)"
docker logs $NAME 2>&1 | grep -i "AI integration" | sed 's/\x1b\[[0-9;]*m//g' | tail -3

exit $FAILED
