#!/bin/sh
# Enhanced fork (Phase 12): keeps the Docker-published AI port reachable only
# through the NetBird interface (custom/AI.md, "Docker 与防火墙").
#
#   monitor-ai-firewall.sh apply|remove|status
#   environment: AI_PORT (default 28082), AI_IFACE (default wt0),
#                AI_FW_MODE (auto | nft | docker-user; default auto)
#
# Docker publishes ports by DNAT in its own chains, before UFW or the INPUT
# chain see the packet, so neither can close a published port. This drops,
# in the forward path, every NEW connection whose ORIGINAL destination port is
# AI_PORT unless it arrived on AI_IFACE. "Original" matters: it is the port
# the client dialled, before Docker rewrote it.
#
# Two mechanisms, one rule:
#  - nft (preferred, any Docker firewall backend): a table of its own,
#    `inet monitor_ai`, hooked at forward priority filter - 1. Docker never
#    touches it, so it can be loaded BEFORE docker.service at boot and no
#    restart of Docker removes it.
#  - docker-user (iptables backends only, where `nft` is missing): a rule
#    at the top of DOCKER-USER for IPv4 and IPv6. Docker keeps DOCKER-USER
#    across its restarts but creates it only when it starts.
#
# NetBird down: wt0 absent, so every connection to the port is dropped (the
# rule matches "not wt0"); nothing has to be reloaded when it returns.
set -eu
PORT=${AI_PORT:-28082}
IFACE=${AI_IFACE:-wt0}
MODE=${AI_FW_MODE:-auto}
COMMENT=monitor-ai-only-via-$IFACE

case $PORT in '' | *[!0-9]*) echo "AI_PORT must be a number" >&2; exit 2 ;; esac
case $IFACE in '' | *[!A-Za-z0-9_.-]*) echo "AI_IFACE must be an interface name" >&2; exit 2 ;; esac

if [ "$MODE" = auto ]; then
	if command -v nft >/dev/null 2>&1; then MODE=nft; else MODE=docker-user; fi
fi

nft_apply() {
	# Replaced as a whole, so a second apply leaves one copy.
	nft list table inet monitor_ai >/dev/null 2>&1 && nft delete table inet monitor_ai
	nft -f - <<NFT
table inet monitor_ai {
	chain forward {
		type filter hook forward priority filter - 1; policy accept;
		ct state new meta l4proto tcp ct original proto-dst $PORT iifname != "$IFACE" counter drop comment "$COMMENT"
		ct state new meta l4proto udp ct original proto-dst $PORT iifname != "$IFACE" counter drop comment "$COMMENT"
	}
}
NFT
}

ipt_rule() {
	# $1: iptables or ip6tables; $2: -C, -I or -D
	"$1" -w "$2" DOCKER-USER -p tcp -m conntrack --ctstate NEW --ctorigdstport "$PORT" ! -i "$IFACE" \
		-m comment --comment "$COMMENT" -j DROP
}

du_apply() {
	for t in iptables ip6tables; do
		command -v "$t" >/dev/null 2>&1 || continue
		# Created here when Docker has not yet: Docker adopts an existing chain.
		"$t" -w -n -L DOCKER-USER >/dev/null 2>&1 || {
			"$t" -w -N DOCKER-USER
			"$t" -w -C FORWARD -j DOCKER-USER 2>/dev/null || "$t" -w -I FORWARD -j DOCKER-USER
		}
		ipt_rule "$t" -C 2>/dev/null || ipt_rule "$t" -I
	done
}

case ${1:-status} in
apply)
	if [ "$MODE" = nft ]; then nft_apply; else du_apply; fi
	echo "monitor-ai firewall ($MODE): TCP $PORT only via $IFACE"
	;;
remove)
	nft list table inet monitor_ai >/dev/null 2>&1 && nft delete table inet monitor_ai
	for t in iptables ip6tables; do
		command -v "$t" >/dev/null 2>&1 || continue
		while ipt_rule "$t" -C 2>/dev/null; do ipt_rule "$t" -D; done
	done
	echo "monitor-ai firewall removed"
	;;
status)
	echo "docker firewall backend: $(docker info 2>/dev/null | sed -n 's/^ *Firewall Backend: *//p' | head -1)"
	echo "iptables: $(iptables -V 2>/dev/null || echo none)"
	nft list table inet monitor_ai 2>/dev/null || echo "nft table inet monitor_ai: absent"
	for t in iptables ip6tables; do
		command -v "$t" >/dev/null 2>&1 || continue
		if ipt_rule "$t" -C 2>/dev/null; then echo "$t DOCKER-USER rule: present"; else echo "$t DOCKER-USER rule: absent"; fi
	done
	;;
*)
	echo "usage: $0 apply|remove|status" >&2
	exit 2
	;;
esac
