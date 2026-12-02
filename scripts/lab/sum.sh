#!/bin/bash
# sum.sh LOGDIR — receiver SUMMARY + sender stats (from the daemon's "video 1s" lines)
D=$1
grep -h 'SUMMARY' "$D/client.log" | sed 's/^/  receiver: /'
python3 - "$D/daemon.log" <<'PY'
import re,sys,statistics
hs=[];t=[];k=0;d=0;st=0;sent=0;fps=[]
for l in open(sys.argv[1],errors='replace'):
    m=re.search(r'video 1s: target (\d+) kbps (\d+) fps(?: (\d+)p)?, sent (\d+) kbps (\d+) frames \((\d+) key\),(?: delivered \d+ kbps,)? (\d+) dropped,(?: \d+ skipped,)? (\d+) stalled',l)
    if m:
        a=[int(x) if x else 0 for x in m.groups()]; t.append(a[0]); fps.append(a[1]); hs.append(a[2]); sent+=a[4]; k+=a[5]; d+=a[6]; st+=a[7]
if t:
    print(f"  sender: {len(t)} s, target kbps median {int(statistics.median(t))} min {min(t)}, at floor {sum(1 for x in t if x<=500)} s, "
          f"60fps {sum(1 for f in fps if f==60)} s, frames {sent}, keyframes {k}, dropped {d}, stalled {st}"
          +(f", heights {sorted(set(hs))}" if any(hs) else ""))
PY
grep -h 'picture size' "$D/daemon.log" | sed -E 's/\x1b\[[0-9;]*m//g; s/^.*picture size/  picture size/'
grep -oE 'session ended \([A-Za-z]+\)' "$D/daemon.log" | head -1 | sed 's/^/  daemon: /'
