#!/bin/sh
# Enhanced fork: an OPTIONAL deployment example, not something the hub needs
# or runs (custom/AI.md, "部署方式", scenario 4 "主机防火墙"). For a host that
# publishes the AI port with Docker and wants its own firewall to admit it
# only from one interface, typically a VPN or overlay network. A provider
# firewall, a reverse proxy, a listener on a specific address, or
# --ai-allow-peer are other ways to the same end; use whichever fits.
#
#   AI_IFACE=<interface> monitor-ai-firewall.sh apply|verify|remove|status
#   environment: AI_IFACE (required: the interface that may reach the port),
#                AI_PORT (default 28082),
#                AI_FW_MODE (auto | nft | docker-user; default auto)
#
# Docker publishes ports by DNAT in its own chains, before UFW or the INPUT
# chain see the packet, so neither can close a published port. This drops,
# in the forward path, every NEW connection whose ORIGINAL destination port is
# AI_PORT unless it arrived on AI_IFACE. "Original" is the port the client
# dialled, before Docker rewrote it. TCP and UDP, IPv4 and IPv6.
#
# Two mechanisms, one rule:
#  - nft (preferred, any Docker firewall backend): a table of its own,
#    `inet monitor_ai`, hooked at forward priority filter - 1. Docker never
#    touches it, so it is loaded BEFORE docker.service at boot and no Docker
#    restart removes it. Replaced in one nft transaction: there is no moment
#    without the rule.
#  - docker-user (iptables backends only, where `nft` is missing): a rule at
#    the top of DOCKER-USER for IPv4 and IPv6.
#
# Failures are loud: apply verifies what it loaded and exits non-zero when the
# rule is not in place, so the systemd unit fails and shows in
# `systemctl --failed`; verify exits non-zero too. For a second layer in the
# hub itself, add --ai-allow-peer with the same peers.
#
# The interface down or absent (a VPN not up yet): every connection to the
# port is dropped, since the rule matches "not AI_IFACE"; nothing is reloaded
# when it returns.
set -eu
PORT=${AI_PORT:-28082}
IFACE=${AI_IFACE:-}
MODE=${AI_FW_MODE:-auto}
COMMENT=monitor-ai-only-via-$IFACE

case $PORT in '' | *[!0-9]*) echo "AI_PORT must be a number" >&2; exit 2 ;; esac
# Required for every command: the DOCKER-USER rule is matched by it.
case $IFACE in
'') echo "AI_IFACE is required: the interface that may reach port $PORT (no default)" >&2; exit 2 ;;
*[!A-Za-z0-9_.-]*) echo "AI_IFACE must be an interface name" >&2; exit 2 ;;
esac

if [ "$MODE" = auto ]; then
	if command -v nft >/dev/null 2>&1; then MODE=nft; else MODE=docker-user; fi
fi
case $MODE in nft | docker-user) ;; *) echo "AI_FW_MODE must be auto, nft or docker-user" >&2; exit 2 ;; esac

nft_apply() {
	# One transaction: create (if absent), delete, recreate. Either the new
	# table is in place or the old one still is.
	nft -f - <<NFT
table inet monitor_ai
delete table inet monitor_ai
table inet monitor_ai {
	chain forward {
		type filter hook forward priority filter - 1; policy accept;
		ct state new meta l4proto tcp ct original proto-dst $PORT iifname != "$IFACE" counter drop comment "$COMMENT"
		ct state new meta l4proto udp ct original proto-dst $PORT iifname != "$IFACE" counter drop comment "$COMMENT"
	}
}
NFT
}

nft_ok() {
	nft list table inet monitor_ai 2>/dev/null | grep -q "proto-dst $PORT iifname != \"$IFACE\".*drop"
}

ipt_rule() {
	# $1: iptables or ip6tables; $2: -C, -I or -D
	"$1" -w "$2" DOCKER-USER -p tcp -m conntrack --ctstate NEW --ctorigdstport "$PORT" ! -i "$IFACE" \
		-m comment --comment "$COMMENT" -j DROP
}

du_apply() {
	command -v iptables >/dev/null 2>&1 || { echo "neither nft nor iptables is available" >&2; return 1; }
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

du_ok() {
	ipt_rule iptables -C 2>/dev/null || return 1
	# IPv6: required wherever ip6tables exists.
	if command -v ip6tables >/dev/null 2>&1; then ipt_rule ip6tables -C 2>/dev/null || return 1; fi
}

verify() {
	if [ "$MODE" = nft ]; then nft_ok; else du_ok; fi
}

case ${1:-status} in
apply)
	if [ "$MODE" = nft ]; then nft_apply; else du_apply; fi
	if verify; then
		echo "monitor-ai firewall ($MODE): port $PORT only via $IFACE"
	else
		echo "monitor-ai firewall ($MODE): the rule is NOT in place after apply" >&2
		exit 1
	fi
	;;
verify)
	if verify; then
		echo "OK: port $PORT is dropped unless it arrives on $IFACE ($MODE)"
	else
		echo "FAIL: no monitor-ai rule for port $PORT ($MODE) — the AI port is not protected by the host firewall" >&2
		exit 1
	fi
	;;
remove)
	if command -v nft >/dev/null 2>&1 && nft list table inet monitor_ai >/dev/null 2>&1; then
		nft delete table inet monitor_ai
	fi
	for t in iptables ip6tables; do
		command -v "$t" >/dev/null 2>&1 || continue
		while ipt_rule "$t" -C 2>/dev/null; do ipt_rule "$t" -D; done
	done
	echo "monitor-ai firewall removed"
	;;
status)
	echo "docker firewall backend: $(docker info 2>/dev/null | sed -n 's/^ *Firewall Backend: *//p' | head -1)"
	echo "iptables: $(iptables -V 2>/dev/null || echo none)"
	echo "mode: $MODE, port $PORT, interface $IFACE"
	nft list table inet monitor_ai 2>/dev/null || echo "nft table inet monitor_ai: absent"
	for t in iptables ip6tables; do
		command -v "$t" >/dev/null 2>&1 || continue
		if ipt_rule "$t" -C 2>/dev/null; then echo "$t DOCKER-USER rule: present"; else echo "$t DOCKER-USER rule: absent"; fi
	done
	if verify; then echo "verify: OK"; else echo "verify: FAIL"; fi
	;;
*)
	echo "usage: $0 apply|verify|remove|status" >&2
	exit 2
	;;
esac
