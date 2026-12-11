#!/bin/sh
# Enhanced fork (Phase 11.1.2), CI only: the node side of the one-command
# end-to-end test. Run as root on a disposable machine -- the GitHub runner VM
# itself, or a container with systemd or OpenRC as its init -- by
# scripts/custom-oneclick-e2e.sh, which runs the hub, a proxy in front of it
# that can corrupt what nodes receive, and headless Chrome for the dialog's
# copied text, and passes everything here in the environment:
#
#   TARGET           what this machine is, for the report
#   URL COOKIE ID    the hub's admin API (loopback), the session, this node
#   TOKEN            this node's token (masked in every transcript)
#   S CTL            the proxy nodes use; its tamper control
#   HUBCMD GHCMD     the panel's 增强版 command for S (Hub 中转 / GitHub),
#                    from web-admin/src/lib/editions.ts
#   COPIED           what the real dialog's 「复制」 copied, for https://hub.test
#   LEGACY LEGACY_SHA  the published custom Linux 1.3.0.1 files for this
#                    architecture, and its manifest's SHA-256 (verified with
#                    OpenSSL 3 on the runner: the "verify elsewhere" route)
#   RELAY            the version the hub pins
#
# Only POSIX sh, curl, jq and strace (harness tools: the product needs curl).
set -eu
BIN=/opt/monitor/monitor-agent
ENVF=/opt/monitor/agent.env
KEEP=/opt/monitor/custom
KEPT=$KEEP/current/install-custom.sh
W=/root/oneclick-node
rm -rf "$W"
mkdir -m 0700 "$W"
if [ -d /run/systemd/system ]; then INIT=systemd; else INIT=openrc; fi
case "$INIT" in
systemd) SVC=/etc/systemd/system/monitor-agent.service ;;
openrc) SVC=/etc/init.d/monitor-agent ;;
esac
ARCH=$(uname -m)
MANIFEST_OK="清单与 hub 固定的发布一致"
SIGNED="签名已校验（密钥 c826f2eb00a37af9）"

fail() {
	echo "FAIL  [$TARGET] $*" >&2
	[ ! -f "$W/out" ] || sed "s/$TOKEN/<token>/g" "$W/out" | tail -n 30 >&2
	case "$INIT" in
	systemd) journalctl -u monitor-agent -n 20 --no-pager >&2 2>/dev/null || true ;;
	openrc) tail -n 20 /var/log/monitor-agent.log >&2 2>/dev/null || true ;;
	esac
	exit 1
}
pass() { echo "PASS  [$TARGET] $*"; }
transcript() {
	echo "----- [$TARGET] $1"
	echo "# $(sed "s/$TOKEN/<token>/g" "$W/cmd")"
	sed "s/$TOKEN/<token>/g" "$W/out"
	echo "----- exit $rc"
}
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
# CODE WHAT COMMAND...: the output kept in $W/out; the last word is the command shown.
expect() {
	want=$1 what=$2
	shift 2
	rc=0
	echo "      … $what"
	eval "printf '%s\n' \"\${$#}\"" >"$W/cmd"
	"$@" >"$W/out" 2>&1 || rc=$?
	[ "$rc" = "$want" ] || fail "$what: exit $rc, expected $want"
}
# GitHub unreachable: every HTTPS request but the hub's goes to a dead proxy.
nogithub() { env https_proxy=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 no_proxy=127.0.0.1,hub.test NO_PROXY=127.0.0.1,hub.test "$@"; }
tamper() { curl -fsS -o /dev/null "$CTL/$1"; }
admin() { curl -fsS -H "Cookie: monitor_session=$COOKIE" "$URL$1"; }
exposure() { admin "/api/exposure/$ID" | jq -r "$1"; }
state_is() { [ "$(exposure .state)" = "$1" ]; }
connected() { admin /api/nodes | jq -e --argjson i "$ID" '.nodes[] | select(.id == $i) | .online' >/dev/null; }
one_node() { [ "$(admin /api/nodes | jq '.nodes | length')" = 1 ] || fail "the hub has more than one node"; }
baseline() { admin "/api/exposure/$ID" | jq -c '[.baseline[].key] | sort'; }
version() { "$BIN" version 2>/dev/null | sed -n 's/^monitor-agent \([0-9.]*\) (\([a-z-]*\) .*/\1 \2/p'; }
agent_pid() { pidof monitor-agent 2>/dev/null || true; }
active() {
	case "$INIT" in
	systemd) systemctl is-active -q monitor-agent ;;
	openrc) [ -n "$(agent_pid)" ] ;;
	esac
}
# Everything a refused run must leave as it was, the running process included.
machine() { { sha256sum "$BIN" "$ENVF" "$SVC" 2>/dev/null; ls -R "$KEEP" 2>/dev/null; agent_pid; } | sha256sum; }
no_token_left() {
	! grep -rlsF "$TOKEN" /tmp /var/tmp >/dev/null || fail "the token was left in a temporary file: $(grep -rlsF "$TOKEN" /tmp /var/tmp)"
	! ls -d /opt/monitor/.custom-oneclick-* >/dev/null 2>&1 || fail "a staging directory was left behind"
	[ "$(stat -c %a "$ENVF" 2>/dev/null || echo 600)" = 600 ] || fail "agent.env is not 0600"
}
uninstall_all() {
	curl -fsS "$S/install.sh" | sh -s -- --uninstall >/dev/null 2>&1 || true
	rm -rf "$KEEP" /opt/monitor/.custom-txn
	[ ! -e "$BIN" ] || fail "uninstall left the agent"
}
official() { curl -fsSL "$S/install.sh" | sh -s -- --server "$S" --token "$TOKEN"; }
# Every program started during a run, from strace: path and arguments.
# Without GitHub, as nogithub (a function strace cannot run). Waits for the
# command alone, then stops strace, which detaches: an agent the command
# started under OpenRC is a descendant, and runs on untraced.
traced() {
	rm -f "$W/traced.rc"
	strace -f -qq -s 256 -e trace=execve -o "$W/trace" env https_proxy=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 \
		no_proxy=127.0.0.1,hub.test NO_PROXY=127.0.0.1,hub.test sh -c '"$@"; echo $? >"$0"' "$W/traced.rc" "$@" &
	sp=$!
	n=0
	while [ ! -s "$W/traced.rc" ] && kill -0 "$sp" 2>/dev/null; do
		n=$((n + 1))
		if [ "$n" -gt 600 ]; then
			echo "traced: no end after 600 s; processes and the trace's tail:" >&2
			ps -o pid,ppid,stat,args 2>/dev/null >&2 || ps >&2
			tail -n 15 "$W/trace" >&2
			kill "$sp" 2>/dev/null || true
			return 98
		fi
		sleep 1
	done
	sleep 1
	# strace detaches on SIGTERM; one still attached to an agent that OpenRC's
	# supervise-daemon started may not, so it is killed after ten seconds, and
	# anything it left stopped is continued.
	kill "$sp" 2>/dev/null || true
	n=0
	while kill -0 "$sp" 2>/dev/null && [ "$n" -lt 10 ]; do n=$((n + 1)); sleep 1; done
	kill -9 "$sp" 2>/dev/null || true
	wait "$sp" 2>/dev/null || true
	# shellcheck disable=SC2046
	kill -CONT $(pidof monitor-agent supervise-daemon 2>/dev/null) 2>/dev/null || true
	return "$(cat "$W/traced.rc" 2>/dev/null || echo 99)"
}
ran() { grep -E 'execve\(' "$W/trace" | grep -v 'ENOENT' | grep -E "$1"; }
line_of() { grep -nE 'execve\(' "$W/trace" | grep -v ENOENT | grep -E "$1" | head -n 1 | cut -d: -f1; }
# curl fetching a release file into a staging directory (not the script itself).
FETCHED='execve\("[^"]*/curl", .*/\.custom-oneclick-'
# A shell running an installer (curl writing one, or sha256sum reading it, is not running it).
INSTALLER_RUN='execve\("[^"]*", \["sh", "[^"]*/install-custom\.sh"'
# Nothing downloaded was executed: no program from a staging directory, and no
# downloaded installer.
nothing_downloaded_ran() {
	! ran 'execve\("[^"]*/\.custom-(oneclick|stage|dl)-' >/dev/null || fail "a downloaded program ran: $(ran 'execve\("[^"]*/\.custom-(oneclick|stage|dl)-')"
	! ran "$INSTALLER_RUN" >/dev/null || fail "a downloaded installer ran: $(ran "$INSTALLER_RUN")"
}

echo "== [$TARGET] $(. /etc/os-release && echo "$PRETTY_NAME"), $(uname -m), init $INIT, openssl: $(openssl version 2>/dev/null || echo 'not installed')"
[ ! -e "$BIN" ] || fail "this machine already has an agent"
for t in sh curl sha256sum awk sed mktemp; do command -v "$t" >/dev/null || fail "no $t"; done

# 0. Where OpenSSL is older than 3, custom.10's command (the owner's bootstrap,
#    still served unchanged) stops at once: the failure this phase removes.
case "$(openssl version 2>/dev/null || true)" in
"OpenSSL 1."*)
	expect 1 "custom.10's command" nogithub sh -c "curl -fsSL '$S/agent/custom/bootstrap.sh' | sed '1d;\$d' | sh -s -- 'monitor-enhanced server=$S token=$TOKEN source=hub version=$RELAY'"
	grep -q '需要 OpenSSL 3 或更新' "$W/out" || fail "custom.10's bootstrap did not stop on OpenSSL 1"
	[ ! -e "$BIN" ] || fail "custom.10's bootstrap changed the machine"
	transcript "custom.10's command on $(openssl version)"
	pass "custom.10's command refuses here ($(openssl version | cut -d' ' -f1-2)), as on azlinux2; nothing changed"
	;;
esac

# 0b. Only root-owned directories that no one else can write to: a
#     world-writable /opt (GitHub's runner images ship one), and an
#     /opt/monitor that is a symbolic link, are refused before anything is
#     created or downloaded. /opt is then left 0755.
[ -d /opt ] || mkdir -m 0755 /opt
chmod 0777 /opt
expect 1 "world-writable /opt" nogithub sh -c "$HUBCMD"
grep -q '/opt（drwxrwxrwx' "$W/out" || fail "a world-writable /opt was not refused"
[ ! -e /opt/monitor ] || fail "something was created under a world-writable /opt"
chmod 0755 /opt
mkdir -m 0700 "$W/elsewhere"
ln -s "$W/elsewhere" /opt/monitor
expect 1 "symlinked /opt/monitor" nogithub sh -c "$HUBCMD"
grep -q '/opt/monitor（' "$W/out" || fail "a symlinked /opt/monitor was not refused"
[ -z "$(ls -A "$W/elsewhere")" ] || fail "something was written through the link"
rm /opt/monitor
transcript "a symbolic link at /opt/monitor"
pass "a world-writable /opt and a symlinked /opt/monitor are refused before anything is created or downloaded"

# 1. A fresh machine without GitHub: the hub relays everything.
expect 0 "fresh install" nogithub sh -c "$HUBCMD"
grep -q "$MANIFEST_OK" "$W/out" && grep -q "$SIGNED" "$W/out" || fail "no verification reported"
grep -q 'connected to the hub' "$W/out" || fail "connection not confirmed by the installer"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
wait_for "the node online in the hub" 60 connected
wait_for "the first collection" 90 state_is ok
[ "$(exposure .collector.edition)" = custom-linux ] || fail "edition $(exposure .collector.edition)"
one_node
no_token_left
BASE=$(baseline)
transcript "fresh machine, GitHub unreachable, the 增强版 command pasted once"
pass "fresh install, GitHub unreachable: pinned $RELAY verified, installed, online in the hub, exposure collected"

# 2. The same command again: nothing changes, the agent keeps running.
before=$(machine)
expect 0 "repeat" nogithub sh -c "$HUBCMD"
[ "$(machine)" = "$before" ] || fail "a repeated install changed the machine"
grep -q '本机已安装的增强版 agent v'"$RELAY"' 已校验此发布' "$W/out" || fail "the installed agent did not verify first"
pass "repeated: verified by the installed agent first, nothing changed, the agent not restarted"

# 3. Collection switched off on the node survives the command.
sh "$KEPT" --exposure off >"$W/out" 2>&1 || fail "exposure off"
wait_for "未开启" 90 state_is disabled
expect 0 "reinstall with collection off" nogithub sh -c "$HUBCMD"
! grep -q '^MONITOR_EXPOSURE=1' "$ENVF" || fail "the command switched collection back on"
state_is disabled || fail "state $(exposure .state)"
sh "$KEPT" --exposure on >"$W/out" 2>&1 || fail "exposure on"
wait_for "collection again" 90 state_is ok
pass "collection off kept by the command (hub: 未开启)"

# 4. Corrupted or missing downloads on a 增强版 machine: refused, untouched.
for mode in script gone-script manifest sig binary installer gone-binary; do
	tamper "$mode"
	before=$(machine)
	expect 1 "tampered $mode" nogithub sh -c "$HUBCMD"
	tamper none
	[ "$(machine)" = "$before" ] || fail "$mode: the machine changed"
	connected || fail "$mode: the agent is offline"
	echo "      $mode: $(grep -m1 'monitor-enhanced:' "$W/out")"
done
no_token_left
pass "altered script, manifest, signature, binary or installer, and missing files: refused, machine and agent untouched"

# 5. The 「Linux」 tab's command: back to the official agent, same node.
expect 0 "增强版 -> official" official
"$BIN" version >/dev/null 2>&1 && fail "still the custom binary"
wait_for "不支持" 90 state_is unsupported
admin "/api/exposure/$ID" | jq -e '[.history[].change.kind] | index("gone") == null' >/dev/null || fail "something read as closed"
[ "$(baseline)" = "$BASE" ] || fail "baseline changed"
one_node
pass "「Linux」 command on 增强版: official agent, same node, 不支持, baseline kept, nothing closed"

# 6. On the official agent nothing vouches for a release but the pinned
#    manifest: a signature that does not verify stops at the release's own
#    verifier, a changed binary before it; nothing weaker is tried.
wait_for "the official agent online" 60 connected
for mode in sig binary; do
	tamper "$mode"
	before=$(machine)
	expect 1 "official, tampered $mode" nogithub sh -c "$HUBCMD"
	tamper none
	[ "$(machine)" = "$before" ] || fail "$mode: the machine changed"
	echo "      $mode: $(grep -m1 'monitor-enhanced:' "$W/out")"
done
grep -q '发布的签名校验失败' "$W/out" && fail "binary: refused only at the signature"
tamper sig
expect 1 "official, bad signature" nogithub sh -c "$HUBCMD"
tamper none
grep -q '发布的签名校验失败' "$W/out" || fail "a bad signature was not refused by the release's verifier"
grep -q 'install-custom:' "$W/out" && fail "the installer ran after a bad signature"
transcript "official agent, a 64-byte signature that does not verify"
pass "official agent: bad signature refused by the release's verifier, altered binary by its hash; installer never ran"

# 7. A release whose agent does not start: the official agent is put back.
case "$INIT" in
systemd)
	mkdir -p /etc/systemd/system/monitor-agent.service.d
	printf '[Service]\nExecStartPre=/bin/sh -c "! %s version 2>/dev/null | grep -q custom-linux"\n' "$BIN" \
		>/etc/systemd/system/monitor-agent.service.d/zz-oneclick-e2e.conf
	systemctl daemon-reload
	;;
openrc)
	# Read on every start; the service sets no working directory of its own.
	printf 'if %s version 2>/dev/null | grep -q custom-linux; then directory=/nonexistent-oneclick-e2e; fi\n' "$BIN" \
		>/etc/conf.d/monitor-agent
	;;
esac
official=$(sha256sum "$BIN")
expect 1 "增强版 that cannot start" nogithub sh -c "$HUBCMD"
grep -q 'previous agent and its configuration are back in place' "$W/out" || fail "no rollback reported"
[ "$(sha256sum "$BIN")" = "$official" ] || fail "the official binary is not back"
! grep -q '^MONITOR_EXPOSURE=' "$ENVF" || fail "exposure line left"
wait_for "the official agent again" 60 connected
rm -f /etc/systemd/system/monitor-agent.service.d/zz-oneclick-e2e.conf /etc/conf.d/monitor-agent
[ "$INIT" != systemd ] || systemctl daemon-reload
transcript "official agent, the 增强版 command, its agent cannot start"
pass "official -> 增强版 whose agent cannot start: official agent and configuration restored, online again"

# 8. The 「Linux 增强版」 command on the official agent: replaced, same node.
expect 0 "official -> 增强版" nogithub sh -c "$HUBCMD"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
wait_for "online after the switch" 60 connected
wait_for "collection after the switch" 90 state_is ok
[ "$(baseline)" = "$BASE" ] || fail "baseline changed"
one_node
transcript "official agent, the 增强版 command pasted once"
pass "「Linux 增强版」 command on the official agent: replaced, online, collection on, same baseline"

# 9. The GitHub source: the same pinned release, from GitHub.
expect 0 "GitHub source" sh -c "$GHCMD"
grep -q "github.com/AlanWalkBill123/agent/releases/download/custom-linux-v$RELAY" "$W/out" || fail "not downloaded from GitHub"
grep -q "$MANIFEST_OK" "$W/out" || fail "not checked against the pin"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
connected || fail "offline"
pass "GitHub source: the pinned $RELAY from GitHub, checked against the hub's pin"

# 10. A custom Linux 1.3.0.1 node (installed by its own published installer,
#     anchored by its manifest hash), then the command: the installed agent
#     verifies before any downloaded program runs.
uninstall_all
expect 0 "official install" official
expect 0 "1.3.0.1 installer" sh "$LEGACY/install-custom.sh" --first-install --manifest-sha256 "$LEGACY_SHA" --exposure on
[ "$(version)" = "1.3.0.1 custom-linux" ] || fail "installed $(version)"
wait_for "1.3.0.1 online" 60 connected
expect 0 "1.3.0.1 -> $RELAY" traced sh -c "$HUBCMD"
grep -q '本机已安装的增强版 agent v1.3.0.1 已校验此发布' "$W/out" || fail "the installed 1.3.0.1 agent did not verify"
a=$(line_of "execve\\(\"$BIN\", \\[\"$BIN\", \"verify-release\"")
b=$(line_of 'execve\("[^"]*/\.custom-oneclick-[^"]*/monitor-agent-custom-[^"]*", \[[^]]*"verify-release"')
c=$(line_of "$INSTALLER_RUN")
[ -n "$a" ] && [ -n "$b" ] && [ -n "$c" ] && [ "$a" -lt "$b" ] && [ "$b" -lt "$c" ] ||
	fail "order: installed agent's verify-release at ${a:-never}, downloaded verifier at ${b:-never}, installer at ${c:-never}"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure changed"
[ "$(sed -n 's/^version //p' "$KEEP/previous/monitor-agent-custom-$ARCH.manifest")" = 1.3.0.1 ] || fail "1.3.0.1 not kept for rollback"
wait_for "the upgraded agent online" 60 connected
transcript "custom Linux 1.3.0.1 node, the 增强版 command pasted once"
pass "1.3.0.1 -> $RELAY: traced order installed agent's verify-release (line $a) < downloaded verifier ($b) < installer ($c); exposure kept, 1.3.0.1 kept"

# 11. The installed agent refuses the release: nothing downloaded runs. A
#     stand-in for the installed binary reports this edition and refuses, as
#     an agent that no longer trusts the release's key would.
cp -p "$BIN" "$W/agent.real"
cat >"$W/stand-in" <<EOF
#!/bin/sh
case "\$1" in
version) echo "monitor-agent $RELAY (custom-linux build 2 of upstream agent; stand-in)" ;;
verify-release) echo "stand-in: release key not trusted by the installed agent" >&2; exit 1 ;;
*) exec "$W/agent.real" "\$@" ;;
esac
EOF
chmod 0755 "$W/stand-in"
cp "$W/stand-in" "$BIN.e2e" && mv -f "$BIN.e2e" "$BIN"
expect 1 "installed agent refuses" traced sh -c "$HUBCMD"
grep -q '本机已安装的增强版 agent 拒绝了这个发布' "$W/out" || fail "no refusal reported"
ran "execve\\(\"$BIN\", \\[\"$BIN\", \"verify-release\"" >/dev/null || fail "the installed agent was not asked"
ran "$FETCHED" >/dev/null || fail "nothing was downloaded (the refusal must follow the download checks)"
nothing_downloaded_ran
transcript "增强版 node whose installed agent refuses the release (stand-in)"
pass "installed agent refuses: no downloaded verifier, binary or installer executed (strace)"

# 12. An installed 增强版 newer than the pin: refused before any download.
sed -i "s/^version) echo \"monitor-agent $RELAY/version) echo \"monitor-agent 9.9.9.9/" "$W/stand-in"
cp "$W/stand-in" "$BIN.e2e" && mv -f "$BIN.e2e" "$BIN"
expect 1 "installed is newer" traced sh -c "$HUBCMD"
grep -q '本机已是更新的 Linux 增强版 v9.9.9.9' "$W/out" && grep -q '「更新」里「Linux 增强版」页的命令' "$W/out" || fail "no downgrade refusal"
! ran "$FETCHED" >/dev/null || fail "downloaded a release although it would be a downgrade"
nothing_downloaded_ran
cp -p "$W/agent.real" "$BIN.e2e" && mv -f "$BIN.e2e" "$BIN"
transcript "增强版 node newer than the hub's pin"
pass "installed 增强版 newer than the pin: refused before downloading, pointed to the update command"

# 13. The text the real dialog's 「复制」 copied, pasted as is on a fresh machine.
uninstall_all
grep -q ' hub.test$' /etc/hosts || echo '127.0.0.1 hub.test' >>/etc/hosts
expect 3 "the dialog's command, verbatim" nogithub sh -c "$COPIED"
grep -q "$MANIFEST_OK" "$W/out" && grep -q "$SIGNED" "$W/out" || fail "no verification reported"
[ "$(version)" = "$RELAY custom-linux" ] || fail "installed $(version)"
grep -qx 'MONITOR_EXPOSURE=1' "$ENVF" || fail "exposure not on"
grep -qx 'MONITOR_SERVER=https://hub.test' "$ENVF" || fail "server not recorded"
active || fail "not running"
no_token_left
transcript "fresh machine: the text the dialog's 复制 put on the clipboard, pasted as is"
pass "the dialog's copied command, verbatim: verified, installed, running (exit 3: the agent's compiled-in roots do not hold the test CA)"
uninstall_all
echo "PASS  [$TARGET] all node checks"
