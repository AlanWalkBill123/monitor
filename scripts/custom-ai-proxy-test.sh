#!/bin/bash
# Enhanced fork (custom.13): the AI listener behind HTTPS reverse proxies, on a
# disposable Docker host (a CI runner). Never on a production host. Uses the
# example configurations in custom/examples/ai-proxy/ as shipped, with only
# the host name and certificate paths substituted (custom/AI.md, "部署方式",
# scenario 3).
#
#   custom-ai-proxy-test.sh IMAGE
#
# One Docker network, fixed addresses: the hub 172.30.77.10 (AI port not
# published), nginx .20 (https://monitor.example.test:8443), Caddy .21
# (:9443), another container .30. A throwaway CA signs the test certificate.
# Prints a Markdown table; exits non-zero on any unexpected outcome.
set -euo pipefail

IMAGE=$1
HERE=$(cd "$(dirname "$0")/.." && pwd)
W=${AI_TEST_DIR:-/var/tmp/monitor-ai-proxy}
NET=monitor-ai-proxy
HUB=172.30.77.10 NGINX=172.30.77.20 CADDY=172.30.77.21 OTHER=172.30.77.30
NAME=monitor.example.test
# Pinned by version: test fixtures only, never shipped.
NGINX_IMAGE=nginx:1.27.5-alpine
CADDY_IMAGE=caddy:2.10.0-alpine
CURL_IMAGE=curlimages/curl:8.14.1
FAILED=0

rm -rf "$W" && mkdir -p "$W/certs"
log() { printf '%s\n' "$*" | tee -a "$W/results.txt" >&2; }
row() {
	local what=$1 got=$2 want=$3
	if [[ " $want " == *" $got "* ]]; then log "| $what | $got | ok |"; else log "| $what | $got | **FAIL** (expected $want) |"; FAILED=1; fi
}

cleanup() {
	docker rm -f monitor ai-nginx ai-caddy >/dev/null 2>&1 || true
	docker network rm $NET >/dev/null 2>&1 || true
	docker volume rm monitor-ai-proxy-data >/dev/null 2>&1 || true
}
cleanup
trap cleanup EXIT

# --- certificates ---
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=monitor-ai test CA" \
	-keyout "$W/ca.key" -out "$W/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=$NAME" -keyout "$W/certs/privkey.pem" -out "$W/leaf.csr" 2>/dev/null
printf 'subjectAltName=DNS:%s\nextendedKeyUsage=serverAuth\n' "$NAME" >"$W/ext"
openssl x509 -req -in "$W/leaf.csr" -CA "$W/ca.pem" -CAkey "$W/ca.key" -CAcreateserial -days 2 \
	-extfile "$W/ext" -out "$W/certs/fullchain.pem" 2>/dev/null
chmod 0644 "$W/certs/"*

# --- the example configurations, host name and certificates substituted ---
sed "s/monitor\.example\.com/$NAME/" "$HERE/custom/examples/ai-proxy/nginx.conf" >"$W/nginx.conf"
sed -e "s/^monitor\.example\.com {/$NAME {\n\ttls \/certs\/fullchain.pem \/certs\/privkey.pem/" \
	"$HERE/custom/examples/ai-proxy/Caddyfile" >"$W/Caddyfile"

docker network create --subnet 172.30.77.0/24 $NET >/dev/null
docker volume create monitor-ai-proxy-data >/dev/null

hub() {
	docker rm -f monitor >/dev/null 2>&1 || true
	docker run -d --name monitor --network $NET --ip $HUB -v monitor-ai-proxy-data:/data \
		-p 127.0.0.1:28081:28080 "$IMAGE" --ai-listen 0.0.0.0:28082 "$@" >/dev/null
	for _ in $(seq 60); do curl -fsS -o /dev/null http://127.0.0.1:28081/api/me 2>/dev/null && break; sleep 1; done
	local pw
	pw=$(docker logs monitor 2>&1 | sed -n 's/.*Emergency password: //p' | tail -1)
	if [ -n "$pw" ]; then echo "$pw" >"$W/password"; fi
	curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$(cat "$W/password")\"}" \
		http://127.0.0.1:28081/api/auth/login | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p' >"$W/cookie"
}
admin() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' \
		-H 'Sec-Fetch-Site: same-origin' -H 'content-type: application/json' ${3:+-d "$3"} "http://127.0.0.1:28081$2"
}
config() { admin PUT /api/ai-admin/config "{\"enabled\":true,\"global_per_min\":3000,\"allowed_hosts\":$1}" >/dev/null; }

# status PORT PATH [curl args...]: the HTTP status through a proxy, or why none.
status() {
	local port=$1 path=$2
	shift 2
	local rc=0 out
	out=$(curl -sS -o "$W/body" -w '%{http_code}' --max-time 10 --cacert "$W/ca.pem" \
		--resolve "$NAME:$port:127.0.0.1" "$@" "https://$NAME:$port$path" 2>/dev/null) || rc=$?
	case $rc in 0) echo "$out" ;; 28) echo timeout ;; 7) echo refused ;; 52 | 56) echo closed ;; *) echo "error$rc" ;; esac
}
mcp() {
	local port=$1 body=$2
	shift 2
	status "$port" /mcp -X POST -H "Authorization: Bearer $TOK" -H 'content-type: application/json' \
		-H 'accept: application/json, text/event-stream' -H 'mcp-protocol-version: 2025-11-25' --data-binary "$body" "$@"
}

hub
TOK=$(admin POST /api/ai-admin/credentials '{"name":"proxy","assistant":"grok_bot","protocols":["api","mcp"],"nodes":{"mode":"all"},"scopes":["monitor.status"],"days":1,"rate":600}' | jq -r .secret)
config '[]'

docker run -d --name ai-nginx --network $NET --ip $NGINX -p 127.0.0.1:8443:443 \
	-v "$W/nginx.conf:/etc/nginx/conf.d/default.conf:ro" -v "$W/certs:/etc/nginx/certs:ro" $NGINX_IMAGE >/dev/null
docker run -d --name ai-caddy --network $NET --ip $CADDY -p 127.0.0.1:9443:443 \
	-v "$W/Caddyfile:/etc/caddy/Caddyfile:ro" -v "$W/certs:/certs:ro" $CADDY_IMAGE >/dev/null
for _ in $(seq 30); do
	[ "$(status 8443 /openapi.json)" != refused ] && [ "$(status 9443 /openapi.json)" != refused ] && break
	sleep 1
done

log "nginx $(docker exec ai-nginx nginx -v 2>&1 | sed 's/.*\///'), caddy $(docker exec ai-caddy caddy version | cut -d' ' -f1)"
log ""
log "| probe | outcome | |"
log "|---|---|---|"
for p in 8443 9443; do
	via=$([ $p = 8443 ] && echo nginx || echo Caddy)
	row "$via: token, host name not yet allowed" "$(status $p /api/ai/v1/ -H "Authorization: Bearer $TOK")" 403
done
config "[\"$NAME\"]"
for p in 8443 9443; do
	via=$([ $p = 8443 ] && echo nginx || echo Caddy)
	row "$via: token, name allowed" "$(status $p /api/ai/v1/ -H "Authorization: Bearer $TOK")" 200
	row "$via: no token" "$(status $p /api/ai/v1/)" 401
	row "$via: token in the query string" "$(status $p "/api/ai/v1/?access_token=$TOK")" 400
	row "$via: browser Origin" "$(status $p /api/ai/v1/ -H "Authorization: Bearer $TOK" -H 'Origin: https://attacker.example')" 403
	row "$via: client X-Forwarded-For/X-Real-IP/Forwarded spoofed" "$(status $p /api/ai/v1/ -H "Authorization: Bearer $TOK" -H 'X-Forwarded-For: 203.0.113.9' -H 'X-Real-IP: 203.0.113.9' -H 'Forwarded: for=203.0.113.9')" 200
	row "$via: HTTP/2 from the client" "$(status $p /api/ai/v1/ --http2 -H "Authorization: Bearer $TOK")" 200
	row "$via: MCP initialize" "$(mcp $p '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"proxy-test","version":"1"}}}')" 200
	row "$via: MCP tools/list" "$(mcp $p '{"jsonrpc":"2.0","id":2,"method":"tools/list"}')" 200
	grep -q get_overview "$W/body" || { log "| $via: tools/list lists get_overview | no | **FAIL** |"; FAILED=1; }
	row "$via: MCP tools/call get_overview" "$(mcp $p '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_overview","arguments":{}}}')" 200
	row "$via: MCP body over 64 KiB" "$(mcp $p "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\",\"params\":{\"x\":\"$(head -c 70000 /dev/zero | tr '\0' a)\"}}")" 413
	row "$via: a path outside the AI routes" "$(status $p /api/me)" 404
done

# The hub logs the proxy as the peer, never a forwarded address.
admin GET '/api/ai-admin/audit?limit=300' >"$W/audit.json"
peers=$(jq -r '[.events[] | select(.ip != "") | .ip] | unique | join(",")' "$W/audit.json")
row "peers in the access log" "$peers" "$NGINX,$CADDY"
row "203.0.113.9 anywhere in the access log" "$(grep -c 203.0.113.9 "$W/audit.json" || true)" 0

# --ai-allow-peer naming the proxies: served through them; another container
# on the same network is closed without an answer.
hub --ai-allow-peer $NGINX/32 --ai-allow-peer $CADDY/32
for p in 8443 9443; do
	via=$([ $p = 8443 ] && echo nginx || echo Caddy)
	row "$via, --ai-allow-peer = the proxies" "$(status $p /api/ai/v1/ -H "Authorization: Bearer $TOK")" 200
done
rc=0
docker run --rm --network $NET --ip $OTHER $CURL_IMAGE -sS -o /dev/null --max-time 5 \
	-H "Authorization: Bearer $TOK" "http://$HUB:28082/api/ai/v1/" 2>/dev/null || rc=$?
row "direct from another container, not an allowed peer" "$([ $rc = 52 ] || [ $rc = 56 ] && echo closed || echo "rc$rc")" closed

# Unknown tokens through one proxy lock that proxy's address for unknown
# tokens only: a valid credential through it is still served.
for _ in $(seq 21); do status 8443 /api/ai/v1/ -H "Authorization: Bearer mai_$(head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=' | head -c 43)" >/dev/null; done
row "nginx: unknown token after 21 tries (lockout)" "$(status 8443 /api/ai/v1/ -H 'Authorization: Bearer mai_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA')" 429
row "nginx: valid token during the lockout" "$(status 8443 /api/ai/v1/ -H "Authorization: Bearer $TOK")" 200
row "Caddy: unaffected by nginx's lockout" "$(status 9443 /api/ai/v1/ -H 'Authorization: Bearer mai_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA')" 401

log ""
log "hub log:"
docker logs monitor 2>&1 | grep -i 'AI listener' | tail -3 | tee -a "$W/results.txt" >&2
exit $FAILED
