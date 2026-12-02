#!/bin/sh
# Enhanced fork: places the Windows agent this hub bundles in
# target/windows-agent/, where build.rs embeds it. Two ways in:
#
#   scripts/windows-agent.sh
#       Per windows-agent.pin (`<version> <release tag> <sha256>`): downloads
#       that release asset of AlanWalkBill123/agent and refuses it unless it
#       hashes to the pinned value. Without a pin file the hub is built with no
#       Windows agent, and /install.ps1 answers that none is bundled. This is
#       the only path release builds take.
#
#   scripts/windows-agent.sh --artifact <exe> <version>
#       A CI-built executable, for integration tests before an agent release
#       exists. Marked `test`, which the panel and /api/version show; a release
#       build starts from a clean checkout and never runs this.
set -eu

cd "$(dirname "$0")/.."
DEST=target/windows-agent
REPO=AlanWalkBill123/agent
ASSET=monitor-agent-x86_64-pc-windows-msvc.exe

valid_version() { echo "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$'; }
# "MZ", then the PE header's machine field: x86-64 (0x8664, little-endian).
is_x64_pe() {
  [ "$(head -c 2 "$1")" = MZ ] || return 1
  off=$(od -An -t u4 -j 60 -N 4 "$1" | tr -d ' ')
  [ "$(od -An -t x1 -j $((off + 4)) -N 2 "$1" | tr -d ' ')" = 6486 ]
}
place() { # <file> <version> <sha256> <source>
  is_x64_pe "$1" || { echo "$1 is not an x86-64 Windows executable" >&2; exit 1; }
  rm -rf "$DEST"
  mkdir -p "$DEST"
  cp "$1" "$DEST/monitor-agent.exe"
  printf '%s %s %s\n' "$2" "$3" "$4" >"$DEST/pin"
  echo "Windows agent $2 ($4, sha256 $3) placed in $DEST"
}

if [ "${1:-}" = --artifact ]; then
  [ $# -eq 3 ] || { echo "usage: $0 --artifact <exe> <version>" >&2; exit 2; }
  valid_version "$3" || { echo "version must be four numbers, e.g. 1.3.0.1" >&2; exit 2; }
  place "$2" "$3" "$(sha256sum "$2" | cut -d' ' -f1)" test
  exit 0
fi

# A test build placed on purpose for a compatibility test of an unreleased
# agent (custom-windows-e2e with agent_branch). Release builds never set this.
if [ "${WINDOWS_AGENT_TEST_BUILD:-0}" = 1 ] && [ -f "$DEST/pin" ] && [ "$(cut -d' ' -f3 "$DEST/pin")" = test ]; then
  echo "keeping the test build of the Windows agent in $DEST (WINDOWS_AGENT_TEST_BUILD=1)"
  exit 0
fi

if [ ! -f windows-agent.pin ]; then
  # No pin, no bundle. A test artifact placed on purpose is kept; a release
  # one left over from an earlier pin is not.
  if [ -f "$DEST/pin" ] && [ "$(cut -d' ' -f3 "$DEST/pin")" != test ]; then
    rm -rf "$DEST"
  fi
  exit 0
fi

# read returns 1 at EOF without a newline; the fields are set either way.
grep -v '^#' windows-agent.pin | grep . | head -1 | { read -r VERSION TAG SHA || true
  [ -n "${VERSION:-}" ] && [ -n "${TAG:-}" ] && [ -n "${SHA:-}" ] ||
    { echo "windows-agent.pin must hold '<version> <tag> <sha256>'" >&2; exit 1; }
  valid_version "$VERSION" || { echo "windows-agent.pin: bad version $VERSION" >&2; exit 1; }
  echo "$SHA" | grep -Eq '^[0-9a-f]{64}$' || { echo "windows-agent.pin: bad sha256" >&2; exit 1; }

  if [ -f "$DEST/pin" ] && [ "$(cat "$DEST/pin")" = "$VERSION $SHA release" ] &&
    [ "$(sha256sum "$DEST/monitor-agent.exe" | cut -d' ' -f1)" = "$SHA" ]; then
    exit 0
  fi

  mkdir -p target
  curl -fsSL --retry 3 -o target/windows-agent.download "https://github.com/$REPO/releases/download/$TAG/$ASSET"
  GOT=$(sha256sum target/windows-agent.download | cut -d' ' -f1)
  if [ "$GOT" != "$SHA" ]; then
    echo "Windows agent $TAG hashes to $GOT, not the $SHA that windows-agent.pin names" >&2
    echo "the release asset was replaced or the pin is wrong; neither is safe to bundle" >&2
    rm -f target/windows-agent.download
    exit 1
  fi
  place target/windows-agent.download "$VERSION" "$SHA" release
  rm -f target/windows-agent.download
}
