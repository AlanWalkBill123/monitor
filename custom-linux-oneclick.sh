# Linux 增强版 one-command installation (hub, Phase 11.1.2).
#
# The hub renders this file from custom-linux-oneclick.sh in its repository,
# filling in the release it pins (custom-linux-agent.pin: the version and the
# SHA-256 of each architecture's signed manifest, verified against the
# owner's signature and build provenance by custom-build before any hub is
# released). The panel's 「Linux 增强版」 installation command downloads it,
# checks its SHA-256 and runs it with the node's parameter line:
#
#   monitor-enhanced server=… token=… source=hub|github version=… [interval=N] [iface=…] [replace-token] [dry-run]
#
# Trust: like the official agent's install.sh, this trusts the hub that serves
# it. The pinned manifest hash is the anchor for a fresh install or a switch
# from the official agent; a hub that is itself compromised could change it,
# and then the release's own verifier (authenticated only by that hash)
# protects nothing either. Where the Linux 增强版 agent is already installed,
# it verifies the release first, with its own compiled-in keys and downgrade
# rule, before anything downloaded runs. Owners who must not depend on the hub
# keep using their own bootstrap (独立可信安装), which this file does not
# replace.
#
# Order, each step only after the previous one passed; any failure stops here
# with nothing changed, and nothing weaker is ever tried instead:
#   1. parameters checked; only the pinned version; no downgrade of an
#      installed, newer Linux 增强版 agent
#   2. a root-only staging directory under /opt/monitor, which must be
#      root-owned and writable by root alone, as must its parents (or be
#      root-owned with the sticky bit)
#   3. the release downloaded (hub relay or GitHub; TLS as curl verifies it)
#   4. the manifest's SHA-256 against the pinned value (never one from the
#      download source); its layout, name, edition, architecture, version;
#      both files by size and SHA-256; a 64-byte signature
#   5. an installed Linux 增强版 agent verifies the release (signature with
#      its own keys, files, edition, downgrade) -- before any downloaded code
#      runs
#   6. the downloaded agent, now authenticated by the pinned manifest, checks
#      the Ed25519 signature with the release's production keys
#   7. the authenticated installer runs, with the pinned manifest hash as its
#      anchor (--manifest-sha256): it checks all of it again and installs,
#      switches, or leaves an up-to-date machine alone, restoring the previous
#      state on failure.
# Needs: root, curl, sha256sum and the usual system tools. No OpenSSL.
set -eu
umask 077
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export PATH

PIN_VERSION='@PIN_VERSION@'
PIN_X86_64='@PIN_X86_64@'
PIN_AARCH64='@PIN_AARCH64@'
EDITION=custom-linux
NAME=monitor-agent-custom
RELEASES=https://github.com/AlanWalkBill123/agent/releases/download
ROOT=/opt/monitor
INSTALLED_BIN=$ROOT/monitor-agent

D="" MADE_ROOT="" MADE_OPT=""
cleanup() {
    [ -z "$D" ] || rm -rf "$D"
    # Only directories this run created, and only while empty.
    [ -z "$MADE_ROOT" ] || rmdir "$ROOT" 2>/dev/null || true
    [ -z "$MADE_OPT" ] || rmdir /opt 2>/dev/null || true
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
die() {
    echo "monitor-enhanced: $*" >&2
    exit 1
}
[ "$(id -u)" = 0 ] || die "以 root 运行（先 sudo -i）。未做任何更改"
for t in curl sha256sum awk sed mktemp; do
    command -v "$t" >/dev/null 2>&1 || die "需要 $t（Debian/Ubuntu：apt-get install -y curl；Alpine：apk add curl）。未做任何更改"
done

# ---- 1. the parameters: words only, nothing in them is executed ----
[ $# -eq 1 ] || die "用法：粘贴面板「Linux 增强版」页的整条安装命令。未做任何更改"
set -f
# shellcheck disable=SC2086
set -- $1
[ "${1-}" = monitor-enhanced ] || die "这不是「Linux 增强版」的安装参数。未做任何更改"
shift
SERVER="" TOKEN="" SOURCE=hub VERSION="" INTERVAL="" IFACE="" IFACE_SET="" DRY="" REPLACE=""
for w in "$@"; do
    case "$w" in
    server=*) SERVER=${w#server=} ;;
    token=*) TOKEN=${w#token=} ;;
    source=*) SOURCE=${w#source=} ;;
    version=*) VERSION=${w#version=} ;;
    interval=*) INTERVAL=${w#interval=} ;;
    iface=*) IFACE=${w#iface=}; IFACE_SET=1 ;;
    dry-run) DRY=1 ;;
    replace-token) REPLACE=1 ;;
    *) die "不认识的参数：$w。未做任何更改" ;;
    esac
done
set +f
SERVER=${SERVER%/}
echo "$SERVER" | grep -Eqx 'https?://[A-Za-z0-9.-]+(:[0-9]{1,5})?|https?://\[[0-9A-Fa-f:.]+\](:[0-9]{1,5})?' ||
    die "server 不是 hub 地址：$SERVER。未做任何更改"
# A plain class and a length test: BusyBox grep refuses bounds above 255.
echo "$TOKEN" | grep -Eqx '[A-Za-z0-9_-]+' && [ "${#TOKEN}" -ge 8 ] && [ "${#TOKEN}" -le 256 ] || die "token 无效。未做任何更改"
echo "$VERSION" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+' || die "version 无效：$VERSION。未做任何更改"
[ "$VERSION" = "$PIN_VERSION" ] ||
    die "这条命令只安装 hub 固定的 v$PIN_VERSION（参数是 v$VERSION）。请从面板重新复制命令。未做任何更改"
case "$SOURCE" in
hub) BASE="$SERVER/agent/custom" ;;
github) BASE="$RELEASES/custom-linux-v$PIN_VERSION" ;;
*) die "source 只能是 hub 或 github。未做任何更改" ;;
esac
[ -z "$INTERVAL" ] || { echo "$INTERVAL" | grep -Eqx '[0-9]{1,4}' && [ "$INTERVAL" -ge 1 ] && [ "$INTERVAL" -le 3600 ]; } ||
    die "interval 应为 1–3600。未做任何更改"
case ",$IFACE," in *[!A-Za-z0-9._,-]* | *,-,* | *,--*) die "iface 无效：$IFACE。未做任何更改" ;; esac

case "$(uname -m)" in
x86_64 | amd64) ARCH=x86_64 PIN=$PIN_X86_64 ;;
aarch64 | arm64) ARCH=aarch64 PIN=$PIN_AARCH64 ;;
*) die "不支持的架构 $(uname -m)。未做任何更改" ;;
esac
echo "$PIN" | grep -Eqx '[0-9a-f]{64}' || die "这个 hub 没有固定可安装的发布。未做任何更改"

# A machine already holding another node's token is moved only when asked to.
CUR=$(sed -n 's/^MONITOR_TOKEN=//p' "$ROOT/agent.env" 2>/dev/null | tail -n 1)
if [ -n "$CUR" ] && [ "$CUR" != "$TOKEN" ] && [ -z "$REPLACE" ]; then
    die "本机已持有另一个节点凭证；确认改用新凭证时在参数末尾加 replace-token。未做任何更改"
fi

# The edition in place, as the installed (already trusted) agent reports it.
# The official agent has no `version` command and prints nothing here.
INSTALLED="" INSTALLED_VERSION=""
if [ -f "$INSTALLED_BIN" ]; then
    case "$("$INSTALLED_BIN" version 2>/dev/null || true)" in
    "monitor-agent "*" (custom-linux"*)
        INSTALLED=1
        INSTALLED_VERSION=$("$INSTALLED_BIN" version 2>/dev/null | sed -n 's/^monitor-agent \([0-9][0-9.]*\) (custom-linux.*/\1/p')
        ;;
    esac
fi
# Whether version $1 is newer than $2 (four numbers each).
newer() {
    awk -v a="$1" -v b="$2" 'BEGIN { split(a, x, "."); split(b, y, ".")
        for (i = 1; i <= 4; i++) { if (x[i] + 0 > y[i] + 0) exit 0; if (x[i] + 0 < y[i] + 0) exit 1 }
        exit 1 }'
}
if [ -n "$INSTALLED_VERSION" ] && newer "$INSTALLED_VERSION" "$PIN_VERSION"; then
    die "本机已是更新的 Linux 增强版 v$INSTALLED_VERSION，这个 hub 固定的是 v$PIN_VERSION，不降级。请用节点「更新」里「Linux 增强版」页的命令更新。未做任何更改"
fi

# ---- 2. a root-only staging directory ----
# Each directory on the way must be a real directory owned by root, which no
# one else can write to -- or, above /opt/monitor, one with the sticky bit
# (as /tmp has), in which no one else can rename or replace root's entries:
# nobody but root can swap what is downloaded or run.
safe_dir() {
    [ -d "$1" ] && [ ! -L "$1" ] &&
        [ -n "$(find "$1" -maxdepth 0 -type d -user 0 ! -perm -0020 ! -perm -0002 2>/dev/null)" ]
}
safe_parent() {
    safe_dir "$1" || { [ -d "$1" ] && [ ! -L "$1" ] &&
        [ -n "$(find "$1" -maxdepth 0 -type d -user 0 -perm -1000 2>/dev/null)" ]; }
}
perms() { ls -ld "$1" 2>/dev/null | awk '{ print $1, $3 }'; }
for p in / /opt; do
    [ -e "$p" ] || continue
    # /opt may be a root-owned link (to /var/opt, say): its target is checked.
    q=$(cd -P "$p" 2>/dev/null && pwd -P) || die "$p 无法访问。未做任何更改"
    while :; do
        safe_parent "$q" || die "$q（$(perms "$q")）不是只有 root 可写的目录，不在其下安装。未做任何更改"
        [ "$q" = / ] && break
        q=$(dirname "$q")
    done
done
if [ ! -e /opt ]; then
    mkdir -m 0755 /opt
    MADE_OPT=1
fi
if [ ! -e "$ROOT" ] && [ ! -L "$ROOT" ]; then
    mkdir -m 0755 "$ROOT"
    MADE_ROOT=1
fi
safe_dir "$ROOT" || die "$ROOT（$(perms "$ROOT")）不是只有 root 可写的目录（或是符号链接），不在其下安装。未做任何更改"
D=$(mktemp -d "$ROOT/.custom-oneclick-XXXXXX") || die "无法创建临时目录。未做任何更改"
[ -n "$(find "$D" -maxdepth 0 -type d -user 0 -perm 0700 2>/dev/null)" ] && [ ! -L "$D" ] ||
    die "临时目录 $D 不是 root 独占的目录。未做任何更改"

# ---- 3. the release ----
M=$NAME-$ARCH.manifest
B=$NAME-$ARCH-unknown-linux-musl
echo "下载 Linux 增强版 v$PIN_VERSION（$ARCH）：$BASE"
for f in "$M" "$M.sig" "$B" install-custom.sh; do
    curl -fsSL --proto '=https,http' --connect-timeout 20 --max-time 300 --retry 2 -o "$D/$f" "$BASE/$f" ||
        die "下载 $f 失败（$BASE）。未做任何更改"
done

# ---- 4. the pinned manifest, then everything it names ----
[ "$(sha256sum "$D/$M" | cut -d' ' -f1)" = "$PIN" ] ||
    die "清单与 hub 固定的发布不符（SHA-256 不同）。拒绝，未做任何更改"
field() { sed -n "s/^$1 //p" "$D/$M"; }
# The canonical layout, line by line: ten lines, one binary entry for this
# machine, then one installer entry; no duplicate, missing or extra line.
awk -v b="$B" '
    { n++; split($0, w, " ") }
    n == 1 && $0 != "monitor-agent-manifest 1" { bad = 1 }
    n == 2 && w[1] != "name" { bad = 1 }
    n == 3 && w[1] != "edition" { bad = 1 }
    n == 4 && w[1] != "version" { bad = 1 }
    n == 5 && w[1] != "arch" { bad = 1 }
    n == 6 && !(w[1] == "file" && w[2] == b && NF == 4) { bad = 1 }
    n == 7 && !(w[1] == "file" && w[2] == "install-custom.sh" && NF == 4) { bad = 1 }
    n == 8 && w[1] != "commit" { bad = 1 }
    n == 9 && w[1] != "built" { bad = 1 }
    n == 10 && w[1] != "key" { bad = 1 }
    END { exit (bad || n != 10) }' "$D/$M" || die "清单格式不符。拒绝，未做任何更改"
[ "$(field name)" = "$NAME" ] && [ "$(field edition)" = "$EDITION" ] &&
    [ "$(field arch)" = "$ARCH" ] && [ "$(field version)" = "$PIN_VERSION" ] ||
    die "清单不符：$(field name) $(field edition) $(field version) $(field arch)。拒绝，未做任何更改"
n=0
while read -r name size hash; do
    case "$name" in "$B" | install-custom.sh) ;; *) die "清单列出了意外的文件 $name。拒绝，未做任何更改" ;; esac
    [ "$(wc -c <"$D/$name" | tr -d ' ')" = "$size" ] && [ "$(sha256sum "$D/$name" | cut -d' ' -f1)" = "$hash" ] ||
        die "$name 与清单不符。拒绝，未做任何更改"
    n=$((n + 1))
done <<EOF
$(sed -n 's/^file //p' "$D/$M")
EOF
[ "$n" = 2 ] || die "清单应列出 2 个文件，实际 $n 个。拒绝，未做任何更改"
[ "$(wc -c <"$D/$M.sig" | tr -d ' ')" = 64 ] || die "签名文件不是 64 字节。拒绝，未做任何更改"
echo "清单与 hub 固定的发布一致（SHA-256 ${PIN%"${PIN#????????????????}"}…），两个文件均已核对"

# ---- 5. the installed Linux 增强版 agent first ----
if [ -n "$INSTALLED" ]; then
    "$INSTALLED_BIN" verify-release "$D/$M" >/dev/null ||
        die "本机已安装的增强版 agent 拒绝了这个发布（见上）。未运行下载的任何程序，未做任何更改"
    echo "本机已安装的增强版 agent${INSTALLED_VERSION:+ v$INSTALLED_VERSION} 已校验此发布"
fi

# ---- 6. the release's own verifier: the Ed25519 signature ----
chmod 0700 "$D/$B"
"$D/$B" verify-release "$D/$M" --installed-version "${INSTALLED_VERSION:-0.0.0.0}" >"$D/verified" ||
    die "发布的签名校验失败。拒绝，未做任何更改"
echo "签名已校验（$(sed -n 's/^verified .* signed by /密钥 /p' "$D/verified")）；运行已校验的安装器"

# ---- 7. the verified installer ----
printf '%s\n' "$TOKEN" >"$D/token"
set -- --bundle "$D" --first-install --manifest-sha256 "$PIN" --server "$SERVER" --token-file "$D/token"
[ -z "$INTERVAL" ] || set -- "$@" --interval "$INTERVAL"
[ -z "$IFACE_SET" ] || set -- "$@" --iface "$IFACE"
[ -z "$REPLACE" ] || set -- "$@" --replace-token
[ -z "$DRY" ] || set -- "$@" --dry-run
rc=0
sh "$D/install-custom.sh" "$@" </dev/null || rc=$?
exit "$rc"
