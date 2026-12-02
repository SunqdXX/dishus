#!/bin/bash
# phone.sh BINDIR DIR — a throwaway DiShus daemon for a real-phone test: temp absolute config
# and state under DIR, the lab's busy 1440p test picture (no screen capture), phone input only
# recorded to DIR/input.log (never applied to the desktop). Runs until killed. Pair the phone
# from another terminal with the command it prints (the QR shows only there).
set -u
BIN=$(readlink -f "$1"); D=$(readlink -f "$2"); mkdir -p "$D/cfg" "$D/state" "$D/r"; chmod 700 "$D"
cd "$D"
export XDG_CONFIG_HOME="$D/cfg" XDG_STATE_HOME="$D/state" XDG_RUNTIME_DIR=r
# files from the phone land here, never in the real ~/Downloads
export XDG_DOWNLOAD_DIR="$D/downloads"
export DISHUS_TEST_SOURCE=1 DISHUS_INPUT="record:$D/input.log"
export DISHUS_TEST_SOURCE_DESC="videotestsrc num-buffers=1 pattern=zone-plate kx2=40 ky2=24 ! video/x-raw,width=2560,height=1440 ! imagefreeze is-live=true ! video/x-raw,framerate=60/1 ! m. videotestsrc is-live=true pattern=smpte horizontal-speed=8 ! video/x-raw,width=1280,height=720,framerate=60/1 ! m. compositor name=m ! video/x-raw,width=2560,height=1440,framerate=60/1"
export DISHUS_LOG="info,dishus_daemon::session=debug,dishus_daemon::abr=debug"
echo "pair with: cd $D && XDG_CONFIG_HOME=$D/cfg XDG_STATE_HOME=$D/state XDG_RUNTIME_DIR=r $BIN/dishus pair --skip-capture-setup"
exec "$BIN/dishus-daemon" >"$D/daemon.log" 2>&1
