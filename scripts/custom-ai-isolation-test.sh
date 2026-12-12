#!/bin/bash
# Enhanced fork (Phase 12, custom.13): the AI listener behind Docker, on a
# disposable Linux host (a CI runner or a throwaway VM). Never on a
# production host: it rewrites /etc/docker/daemon.json, restarts Docker and
# changes the firewall. custom/AI.md, "部署方式".
#
# Two networks are simulated with veths: an overlay (VPN) interface, named
# by AI_IFACE (default ov0, deliberately no real product's name), leading to
# a namespace holding the peer 10.77.0.2; and pub0, leading to an "outside"
# namespace with 198.18.0.2 and 2001:db8:18::2 standing for the Internet.
# Packets from either arrive on the host as they would from a real
# interface, so Docker's DNAT, the example firewall rule and the hub's
# TCP-peer check see what they would see in production. The hub itself knows
# nothing of the overlay: it is only one of the deployments tested.
#
# Every probe is a fresh TCP connection. "no answer" means no HTTP status
# line came back: dropped (timeout), refused, or closed by the hub before
# answering; each is told apart in the output.
#
#   custom-ai-isolation-test.sh setup BACKEND        iptables | nftables
#   custom-ai-isolation-test.sh net up|down|iface-down|iface-up
#   custom-ai-isolation-test.sh hub IMAGE [CIDR|none] [PUBLISH]
#   custom-ai-isolation-test.sh fw apply|verify|remove MODE  nft | docker-user (the optional example rule)
#   custom-ai-isolation-test.sh token                 admin login, a credential, enable
#   custom-ai-isolation-test.sh check LABEL STATE     STATE: isolated | iface-down | hub-layer | unrestricted
#   custom-ai-isolation-test.sh peer-audit            the peer address the hub logged
set -euo pipefail

W=${AI_TEST_DIR:-/var/tmp/monitor-ai-isolation}
NAME=monitor-ai-test
AI=28082
MAIN=28081
IFACE=${AI_IFACE:-ov0}
PEER_NS=ovpeer
OUT_NS=outside
HOST_OV=10.77.0.1 PEER=10.77.0.2
HOST_PUB4=198.18.0.1 OUT4=198.18.0.2
HOST_PUB6=2001:db8:18::1 OUT6=2001:db8:18::2
HERE=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$W"

log() { printf '%s\n' "$*" | tee -a "$W/results.txt" >&2; }

setup() {
	local backend=$1
	sudo mkdir -p /etc/docker
	# IPv6 on, so a missing IPv6 path is shown rather than assumed.
	# ip6tables is an iptables-backend option; the nftables backend manages
	# IPv6 itself.
	jq -n --arg b "$backend" '{ "ipv6": true, "fixed-cidr-v6": "fd00:dead:beef::/64", "live-restore": false }
		+ (if $b == "nftables" then {"firewall-backend": "nftables"} else {"ip6tables": true} end)' |
		sudo tee /etc/docker/daemon.json >/dev/null
	# The nftables backend leaves forwarding to the host and refuses to start
	# without it (measured: "IPv6 global forwarding is disabled"); the
	# iptables backend enables it itself.
	sudo sysctl -qw net.ipv4.ip_forward=1 net.ipv6.conf.all.forwarding=1 net.ipv6.conf.default.forwarding=1
	if [ "$backend" = nftables ]; then
		# A host switched from the iptables backend keeps what that backend
		# left in iptables' filter table, FORWARD policy DROP included, and
		# every forwarded packet must pass both. A host set up for the
		# nftables backend has none of it: reset to that, so the probes test
		# Docker's nftables rules and ours, not the leftovers.
		for t in iptables ip6tables; do
			sudo "$t" -w -P FORWARD ACCEPT
			sudo "$t" -w -F FORWARD
		done
	fi
	log "dockerd $(dockerd --version 2>/dev/null | cut -d, -f1 | awk '{print $3}'): $(tr -d '\n\t' </etc/docker/daemon.json)"
	if ! sudo systemctl restart docker; then
		log "Docker did not start with this configuration:"
		sudo journalctl -u docker --no-pager -n 25 | tee -a "$W/results.txt" >&2
		return 1
	fi
	log "docker $(docker version -f '{{.Server.Version}}'), firewall backend: $(docker info 2>/dev/null | sed -n 's/^ *Firewall Backend: *//p' | head -1)"
	log "iptables: $(iptables -V), nft: $(sudo nft --version 2>/dev/null || echo none), kernel $(uname -r)"
}

iface_up() {
	sudo ip netns add $PEER_NS 2>/dev/null || true
	sudo ip link add "$IFACE" type veth peer name ovp0 netns $PEER_NS
	sudo ip addr add $HOST_OV/16 dev "$IFACE"
	sudo ip link set "$IFACE" up
	sudo ip netns exec $PEER_NS ip addr add $PEER/16 dev ovp0
	sudo ip netns exec $PEER_NS ip link set ovp0 up
	sudo ip netns exec $PEER_NS ip link set lo up
	sudo ip netns exec $PEER_NS ip route add default via $HOST_OV
}

iface_down() {
	sudo ip link del "$IFACE" 2>/dev/null || true
	sudo ip netns del $PEER_NS 2>/dev/null || true
}

net() {
	case $1 in
	up)
		iface_up
		sudo ip netns add $OUT_NS
		sudo ip link add pub0 type veth peer name out0 netns $OUT_NS
		sudo ip addr add $HOST_PUB4/24 dev pub0
		sudo ip -6 addr add $HOST_PUB6/64 dev pub0 nodad
		sudo ip link set pub0 up
		sudo ip netns exec $OUT_NS ip addr add $OUT4/24 dev out0
		sudo ip netns exec $OUT_NS ip -6 addr add $OUT6/64 dev out0 nodad
		sudo ip netns exec $OUT_NS ip link set out0 up
		sudo ip netns exec $OUT_NS ip link set lo up
		sudo ip netns exec $OUT_NS ip route add default via $HOST_PUB4
		sudo ip netns exec $OUT_NS ip -6 route add default via $HOST_PUB6
		sudo sysctl -qw net.ipv4.ip_forward=1 net.ipv6.conf.all.forwarding=1
		;;
	down)
		iface_down
		sudo ip link del pub0 2>/dev/null || true
		sudo ip netns del $OUT_NS 2>/dev/null || true
		;;
	iface-down) iface_down ;;
	iface-up) iface_up ;;
	esac
}

hub() {
	local image=$1 allow=${2:-10.77.0.0/16} publish=${3:-0.0.0.0:$AI:$AI}
	docker rm -f $NAME >/dev/null 2>&1 || true
	docker volume create monitor-ai-test-data >/dev/null
	# none: no --ai-allow-peer at all, which custom.13 serves (authentication
	# still required).
	local extra=()
	case $allow in
	none) ;;
	*) extra=(--ai-allow-peer "$allow") ;;
	esac
	docker run -d --name $NAME --restart unless-stopped \
		-v monitor-ai-test-data:/data -p 0.0.0.0:$MAIN:28080 -p "$publish" \
		"$image" --ai-listen 0.0.0.0:$AI "${extra[@]}" >/dev/null
	for _ in $(seq 60); do
		curl -fsS -o /dev/null "http://127.0.0.1:$MAIN/api/me" 2>/dev/null && break
		sleep 1
	done
	# The first container on the volume prints the emergency password once;
	# kept here, since the next stage replaces the container.
	local pw
	pw=$(docker logs $NAME 2>&1 | sed -n 's/.*Emergency password: //p' | tail -1)
	if [ -n "$pw" ]; then echo "$pw" >"$W/password"; fi
	log "hub: publish $publish, --ai-allow-peer ${allow}, $(docker inspect -f '{{.State.Status}} restarts={{.RestartCount}}' $NAME)"
}

admin() {
	curl -fsS -X "$1" -H "Cookie: monitor_session=$(cat "$W/cookie")" -H 'Origin: https://hub.example.com' \
		-H 'Sec-Fetch-Site: same-origin' -H 'content-type: application/json' ${3:+-d "$3"} "http://127.0.0.1:$MAIN$2"
}

token() {
	curl -fsS -D - -o /dev/null -H 'content-type: application/json' -d "{\"password\":\"$(cat "$W/password")\"}" \
		"http://127.0.0.1:$MAIN/api/auth/login" | tr -d '\r' | sed -n 's/^[Ss]et-[Cc]ookie: monitor_session=\([^;]*\).*/\1/p' >"$W/cookie"
	if [ ! -s "$W/token" ] || [ "$(probe_status "$PEER_NS" "http://$HOST_OV:$AI/api/ai/v1/" "$(cat "$W/token")")" = 401 ]; then
		admin POST /api/ai-admin/credentials '{"name":"isolation","assistant":"script","protocols":["api","mcp"],"nodes":{"mode":"all"},"scopes":["monitor.status"],"days":1,"rate":600}' |
			jq -r .secret >"$W/token"
	fi
	admin PUT /api/ai-admin/config '{"enabled":true,"global_per_min":3000}' >/dev/null
}

# The HTTP status, or why there was none: timeout (dropped), refused, closed
# (connected, then closed with no answer: the hub's peer check), unreachable.
probe_status() {
	local ns=$1 url=$2 tok=${3:-} hdr=${4:-}
	local args=(-sS -o /dev/null -w '%{http_code}' --connect-timeout 4 --max-time 6)
	[ -n "$tok" ] && args+=(-H "Authorization: Bearer $tok")
	[ -n "$hdr" ] && args+=(-H "$hdr")
	local out rc=0
	if [ "$ns" = host ]; then
		out=$(curl "${args[@]}" "$url" 2>/dev/null) || rc=$?
	else
		out=$(sudo ip netns exec "$ns" curl "${args[@]}" "$url" 2>/dev/null) || rc=$?
	fi
	case $rc in
	0) echo "$out" ;;
	28) echo timeout ;;
	7) echo refused ;;
	52 | 56) echo closed ;;
	*) echo "error$rc" ;;
	esac
}

# probe NAME NS URL EXPECT... [-- TOKEN [HEADER]]: one row of the table, and
# a failure unless the outcome is one of EXPECT.
FAILED=0
probe() {
	local label=$1 name=$2 ns=$3 url=$4 expect=$5 tok=${6:-} hdr=${7:-}
	local got
	got=$(probe_status "$ns" "$url" "$tok" "$hdr")
	if [[ " $expect " == *" $got "* ]]; then
		log "| $label | $name | $got | ok |"
	else
		log "| $label | $name | $got | **FAIL** (expected $expect) |"
		FAILED=1
	fi
}

check() {
	local label=$1 state=$2 tok
	tok=$(cat "$W/token" 2>/dev/null || true)
	local none="timeout refused closed"
	case $state in
	isolated)
		probe "$label" "overlay peer via $IFACE, token" $PEER_NS "http://$HOST_OV:$AI/api/ai/v1/" 200 "$tok"
		probe "$label" "overlay peer via $IFACE, no token" $PEER_NS "http://$HOST_OV:$AI/api/ai/v1/" 401
		probe "$label" "outside IPv4 :$AI" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" "$none" "$tok"
		probe "$label" "outside IPv4 :$AI, X-Forwarded-For: peer" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" "$none" "$tok" "X-Forwarded-For: $PEER"
		probe "$label" "outside IPv6 :$AI" $OUT_NS "http://[$HOST_PUB6]:$AI/api/ai/v1/" "$none" "$tok"
		probe "$label" "outside IPv4 main :$MAIN (control)" $OUT_NS "http://$HOST_PUB4:$MAIN/api/me" 200
		probe "$label" "host loopback :$AI (docker-proxy, bridge gateway)" host "http://127.0.0.1:$AI/api/ai/v1/" "$none" "$tok"
		;;
	iface-down)
		probe "$label" "outside IPv4 :$AI ($IFACE down)" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" "$none" "$tok"
		probe "$label" "outside IPv6 :$AI ($IFACE down)" $OUT_NS "http://[$HOST_PUB6]:$AI/api/ai/v1/" "$none" "$tok"
		probe "$label" "outside IPv4 main :$MAIN (monitoring up)" $OUT_NS "http://$HOST_PUB4:$MAIN/api/me" 200
		;;
	hub-layer)
		# No firewall rule: the hub's --ai-allow-peer alone. A connection is
		# accepted by the kernel and closed by the hub without an answer.
		probe "$label" "overlay peer, token" $PEER_NS "http://$HOST_OV:$AI/api/ai/v1/" 200 "$tok"
		probe "$label" "outside IPv4 :$AI, no rule" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" closed "$tok"
		probe "$label" "outside IPv4 :$AI, no rule, X-Forwarded-For/X-Real-IP: peer" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" closed "$tok" "X-Real-IP: $PEER"
		;;
	unrestricted)
		# custom.13: a wildcard listener without --ai-allow-peer and no host
		# rule, as behind a provider firewall. Every network reaches the hub;
		# the hub's own checks decide. Also the control proving the outside
		# path works, so the no-answer results elsewhere are the layers'.
		probe "$label" "outside IPv4 :$AI, token" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" 200 "$tok"
		probe "$label" "outside IPv4 :$AI, no token" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" 401
		probe "$label" "outside IPv4 :$AI, wrong token" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" 401 "mai_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
		probe "$label" "outside IPv4 :$AI, token, Host: attacker.example" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" 403 "$tok" "Host: attacker.example"
		probe "$label" "outside IPv4 :$AI, token, Origin set" $OUT_NS "http://$HOST_PUB4:$AI/api/ai/v1/" 403 "$tok" "Origin: https://attacker.example"
		probe "$label" "overlay peer, token" $PEER_NS "http://$HOST_OV:$AI/api/ai/v1/" 200 "$tok"
		probe "$label" "outside IPv4 main :$MAIN (control)" $OUT_NS "http://$HOST_PUB4:$MAIN/api/me" 200
		;;
	esac
	return $FAILED
}

peer_audit() {
	admin GET '/api/ai-admin/audit?limit=50' | jq -r '[.events[] | select(.reason == "") | .ip] | unique | join(",")'
}

fw() {
	sudo AI_IFACE="$IFACE" AI_FW_MODE="$2" "$HERE/custom/examples/ai-firewall/monitor-ai-firewall.sh" "$1" 2>&1 | tee -a "$W/results.txt" >&2
}

cmd=$1
shift
case $cmd in
setup) setup "$@" ;;
net) net "$@" ;;
hub) hub "$@" ;;
fw) fw "$@" ;;
token) token ;;
check) check "$@" ;;
peer-audit) peer_audit ;;
*) echo "unknown command $cmd" >&2; exit 2 ;;
esac
