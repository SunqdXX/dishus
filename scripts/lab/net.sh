#!/bin/bash
# net.sh BINDIR SECONDS "NETEM" ["T2 NETEM2" ["T3 NETEM3"]] — video quality lab: smoke.sh in a
# private user+network namespace whose loopback is shaped by netem (no sudo; nothing outside
# the namespace changes). Source: busy 1440p desktop (detailed still background + a moving
# 720p area). Example, a link that drops from 10 to 1.5 Mbit/s at 15 s and comes back at 30 s:
#   net.sh target/release 45 "delay 30ms rate 10mbit loss 0.5% limit 300" \
#     "15 delay 30ms rate 1500kbit loss 0.5% limit 300" "30 delay 30ms rate 10mbit loss 0.5% limit 300"
set -u
BIN=$(readlink -f "$1"); SECS=$2; N1=$3; C2=${4:-}; C3=${5:-}
HERE=$(dirname "$(readlink -f "$0")")
export DISHUS_TEST_SOURCE_DESC="videotestsrc num-buffers=1 pattern=zone-plate kx2=40 ky2=24 ! video/x-raw,width=2560,height=1440 ! imagefreeze is-live=true ! video/x-raw,framerate=60/1 ! m. videotestsrc is-live=true pattern=smpte horizontal-speed=8 ! video/x-raw,width=1280,height=720,framerate=60/1 ! m. compositor name=m ! video/x-raw,width=2560,height=1440,framerate=60/1"
export DLOG="info,dishus_daemon::session=debug,dishus_daemon::abr=debug"
# iroh doesn't advertise loopback addresses: a dummy interface gives it one to pair over.
unshare --user --map-root-user --net bash -c '
  ip link set lo up
  ip link add d0 type dummy && ip addr add 10.77.0.1/24 dev d0 && ip link set d0 up
  [ -n "$0" ] && tc qdisc add dev lo root netem $0
  ( if [ -n "$1" ]; then set -- $1; sleep ${1}; shift; tc qdisc change dev lo root netem "$@"; fi ) &
  ( if [ -n "$2" ]; then set -- $2; sleep ${1}; shift; tc qdisc change dev lo root netem "$@"; fi ) &
  exec "$3" "$4" "$5"
' "$N1" "$C2" "$C3" "$HERE/smoke.sh" "$BIN" "$SECS"
