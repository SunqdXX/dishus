#!/bin/bash
# smoke.sh BINDIR SECONDS [extra daemon env...] — a throwaway DiShus daemon (temp absolute
# XDG config/state, test pattern, input recorded to a file) paired with desktop_client, which
# views for SECONDS. Never prints the pairing link. Leaves $D/daemon.log for the caller (path
# printed at the end) unless KEEP=0.
set -u
BIN=$1; SECS=$2; shift 2
D=$(mktemp -d "${LAB_TMP:-${TMPDIR:-/tmp}}/dishus-lab.XXXX"); chmod 700 "$D"; mkdir -p "$D/cfg" "$D/state" "$D/r" "$D/client"
REAL=$HOME/.config/dishus/devices.toml; M0=$(stat -c %Y "$REAL" 2>/dev/null)
cd "$D"
export XDG_CONFIG_HOME="$D/cfg" XDG_STATE_HOME="$D/state" XDG_RUNTIME_DIR=r DISHUS_CLIENT_DIR="$D/client"
[ "$(readlink -f "$XDG_CONFIG_HOME")" = "$D/cfg" ] || { echo "ABORT: config dir"; exit 1; }
cleanup() { kill "${DP:-}" "${PP:-}" 2>/dev/null; wait 2>/dev/null; M1=$(stat -c %Y "$REAL" 2>/dev/null); [ "$M0" = "$M1" ] || echo "WARNING: real devices.toml changed!"; [ "${KEEP:-1}" = 0 ] && rm -rf "$D"; }
trap cleanup EXIT
env DISHUS_TEST_SOURCE=1 DISHUS_INPUT="record:$D/input.log" DISHUS_LOG="${DLOG:-info,dishus_daemon::session=debug}" "$@" "$BIN/dishus-daemon" >"$D/daemon.log" 2>&1 & DP=$!
for _ in $(seq 100); do [ -S r/dishus/ipc.sock ] || ls r/dishus/*.sock >/dev/null 2>&1 && break; sleep 0.1; done
umask 077; "$BIN/dishus" pair --skip-capture-setup >"$D/pair.out" 2>&1 & PP=$!
for _ in $(seq 100); do grep -q 'dishus://pair' "$D/pair.out" && break; sleep 0.1; done
LINK=$(grep -o 'dishus://pair[^ ]*' "$D/pair.out" | head -1); rm -f "$D/pair.out"
[ -n "$LINK" ] || { echo "no pairing link"; tail -5 "$D/daemon.log"; exit 1; }
"$BIN/examples/desktop_client" pair "$LINK" >"$D/client-pair.log" 2>&1 || { echo "client pair failed"; exit 1; }
unset LINK; wait "$PP" 2>/dev/null; PP=
"$BIN/examples/desktop_client" view --seconds "$SECS" >"$D/video.h264" 2>"$D/client.log"
echo "client exit $?; video bytes $(stat -c %s "$D/video.h264")"
sleep 1
echo "LOGDIR $D"
