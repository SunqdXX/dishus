# DiShus — plan, milestones, decisions

## Milestones

| | Milestone | Scope |
|---|---|---|
| a | Local prototype | Portal/PipeWire capture → GStreamer H.264 (NVENC → VA → x264 → openh264) → frames; uinput keyboard + mouse; a desktop test client that pipes video into `ffplay` |
| b | iroh remote | QUIC via iroh 1.4, dial by EndpointId, hole-punching, configurable relays, no listening TCP port |
| c | Trust | Pairing window + one-time token, allowlist gate in `after_handshake`, expiry/renew, local IPC, `dishus` CLI, lockdown (`kill`) |
| d | Android | Kotlin + Compose app, Rust core via UniFFI, MediaCodec decode, 60/40 screen/keyboard UI, encrypted key store |
| e | Ship | systemd hardening, AUR PKGBUILD, CI (`cargo-audit`, `cargo-deny`), README, manual test checklist |
| f | Windows | Desktop Duplication + Media Foundation H.264, SendInput, per-user install (by yasinlol). Released in 0.1.3 |
| g | Windows test VM | Unattended Windows 11 VM under user-mode libvirt, `scripts/vm-*.sh`, `docs/WINDOWS-TESTING.md` |

## Status (2026-11-15)

Released: 0.1.0 to 0.1.4 (Linux, Android; Windows since 0.1.3). 0.1.4 turns Caps/Num/Scroll
Lock back off when a phone session ends.
0.31 (2026-11-14): PC sound on the phone (Linux PCs), steadier stream on weak links, phone
screen height as the default resolution.
0.32 (released 2026-11-15, latest; the owner picks each version number): X11/XFCE capture fix,
sound capture restart when it delivers too few packets, `install.sh` restarts the service on
update, README rewrite. Checked before publishing, with the files from the release: the APK
installed over 0.31 on the owner's phone (pairings kept); the tarball's `install.sh` on the
owner's PC (Hyprland) restarted the service, and the phone showed picture, keyboard, mouse and
sound; the exe in the Windows VM installed, paired and typed (no video there, as known).
Windows on real hardware (owner, reported 2026-12-02): tested by the owner on real hardware,
including sound. No numbers were recorded. Windows sound was only on branch `windows-sound`
(not in 0.32); merged into `next` on 2026-12-02 by the owner's decision.
Untested in 0.32: `pair`/`setup-capture` on a real X11
desktop, multi-monitor X11, LightDM/GDM, keyboard/mouse on X11.

Open: file send (branch `file-send`, needs the phone test), the audio capture glitch (the restart is a
workaround; the PC capture still drops to ~37 packets/s now and then), back-to-back sessions
on Windows (below). Login mode is parked (branch `login-mode`).

Tested on Windows in the VM with 0.1.4: install, firewall prompt, pairing, keyboard, mouse,
Caps Lock undo, auto-start, `status`, `doctor`, and a standard (non-admin) user keeping the same
PC id after a restart. The phone's part was played by the `desktop_client` example. Not tested:
a real phone against Windows, video.

Windows VM with the 0.32 exe (2026-11-15): installs, pairs with `desktop_client`, typed keys
arrive; video fails as known. A key session started right after the previous one sometimes
gets nothing through (0.32: 1 of 1; the 0.31 exe, same test: 2 of 3 lost, every first session
arrived); a few seconds later it works. Same in 0.31 and the Windows session code didn't change,
so not a regression. Cause not looked into; in the VM the failing video start keeps the earlier
session open for ~9 s, which may play a part (unverified). Not tried on a real Windows PC.

Known broken: video on Windows PCs whose graphics adapter has no video processor (the VM;
probably also PCs without a GPU driver). Windows' software renderer can't create a device with
`D3D11_CREATE_DEVICE_VIDEO_SUPPORT`, and the pipeline needs the video processor for BGRA to
NV12. Measured in the VM: without that flag, Desktop Duplication delivers frames.

## Stream quality (released in 0.31)

Local commits after 0.1.4: per-second stats on the phone (`DishusVideo` log) and the PC (DEBUG);
adaptive fps waits 5 s, then 10, 20, up to 30 s before going back to 60 after each failure;
frames behind a keyframe get twice the in-flight limit (fewer keyframe storms); the bitrate also
backs off on QUIC packet loss (over 2 %) and an RTT rise (over 2x normal + 40 ms); the phone's
default resolution is its screen height ("Phone"), "Native" one tap away. Reconnect unchanged
(a Wi-Fi to mobile data switch measured about 1 s).

Mobile data, direct path, same video and settings (Native, Adaptive, Medium), RTT ~44 ms:

| | before (3 min) | after (60 s) |
|---|---|---|
| 30/60 fps flips per minute | 5.8 | 4.0 |
| time at 60 fps | 34 % | 48 % |
| frames dropped on the PC per minute | 27 | 22 |
| keyframes per minute | 5 | 4 |
| worst delay growth | 750 ms | 336 ms |
| longest freeze (gap between stats) | 1.8 s | 1.2 s |
| median bitrate | 1239 kbit/s | 1853 kbit/s |

One short run on a live mobile network, so this is noisy. Still bad: about 22 dropped frames
and 4 keyframes a minute, and fps still changes 4 times a minute.

## Sound (released in 0.31; Linux PC + Android)

PC audio to the phone, off until the phone turns it on (then remembered). Protocol version is
the ALPN: `dishus/session/2` adds audio, released builds keep `session/1` and still work both
ways (e2e test; the new client against the released 0.1.3 daemon fell back to session/1).
Linux: a separate worker (`--capture-worker audio`) records the default output's monitor via
PipeWire, Opus 48 kHz stereo 20 ms, 64 kbit/s, one QUIC datagram per packet; it restarts the
capture when PipeWire drops it (seen twice in the first test, "target not found"). Under
congestion Opus drops to 24 kbit/s; with video at its minimum, or more than ~100 ms queued,
audio packets are dropped. Phone: MediaCodec Opus, low-latency AudioTrack, buffer trimmed to
~60-80 ms (hard cap 120), speaker button, volume slider, silent during calls.

Measured on the owner's phone: Wi-Fi 30 s, 0 lost, 0 dropped, mute/volume work, sound
116-126 ms behind the picture (log only, no correction; the owner found it fine by ear).
"Mobile data" 60 s with sound on: 2854 packets, 2 lost, 6 dropped, 7 underruns, buffer
median 68 ms; video fps median 31, 17 PC drops, 3 keyframes, longest gap 2.9 s (a reconnect
during the run). The app RTT median was 5 ms, so most of that run was probably on Wi-Fi:
it does not prove video is unaffected on a real mobile link.

Not done: following a changed default output on Linux is untested.

### Sound check and fix (2026-11-14)

Owner's phone, music playing, 30 s each (phone counters):

| | packets/s | lost | underruns | buffer |
|---|---|---|---|---|
| DiShus alone | 50 | 0 | 0 | 84 ms |
| + PC screen recorder | 50 | 0 | 1 | 76 ms |
| + scrcpy recording the phone with its sound | 30 | 0 | 31 | 36 ms |

A second scrcpy run was clean, so scrcpy is not the cause by itself. The owner heard glitches
after reopening the app, after a long run, and after toggling the sound; toggling again fixed
it. In every bad stretch the phone got 27-39 packets/s, numbered without gaps, and the delay
did not grow: the PC handed over too few packets before numbering them (a phone or network
problem would show gaps or growing delay). Not reproduced on demand: 2 app reopens and 6
toggles by adb were clean. Fix: the PC counts packets per second from its capture;
3 seconds in a row with 1-39 (0 = idle output) restart the capture, at most once per 20 s, and
log a warning with the timestamp jumps. Packet numbers carry on. e2e test with a capture slowed
to 30/s (fails without the fix). In real use on the owner's PC the warning fired ("only 37-38
packets ... restarting it"), which confirms the PC capture as the cause, but it came back about
20 s after each restart: the restart is a workaround, the cause inside the capture is still open.

### Windows sound (branch windows-sound, merged into `next` 2026-12-02)

The Windows worker has an "audio" mode: WASAPI loopback of the default output, converted by
Windows to 48 kHz 16-bit stereo (fallback: the device's 48 kHz float mix format), 20 ms
frames, libopus from the `opus` crate (built from source; Windows has no Opus encoder; about
0.4 MB, BSD-3). A changed or removed default output restarts the capture on the new default.
The restart loop is now shared by Linux and Windows (capture/audio_worker.rs); the Linux worker
was rerun on it (test tone, 2 forced restarts, clean exit). The PCM framing is unit-tested on
Linux. CI on the branch: all four jobs green on the first try (Windows build, clippy, tests).
In the Windows VM (with a virtual sound card, `scripts/vm-add-sound.sh`), `desktop_client` as
the phone: a continuous tone played in Windows arrived at 50.0 packets/s, 0 missing, 53 kbit/s;
the built-in test tone 49.9/s, 0 missing; nothing playing about 3 packets/s. Windows accepted
the 48 kHz stereo conversion, so the float fallback is untested. Not tested: the output device
going away or the default changing (Windows refused to disable the VM's card), a real phone,
real hardware (since then: tested by the owner on real hardware, see "Windows" above; no
numbers recorded). Known gap: on
Windows the audio and video timestamps use different clocks, so the phone's av_offset log is
meaningless there (playback is not affected).

## X11 / XFCE capture fix (2026-11-14; released in 0.32)

Bug: on an X11 session (XFCE under SDDM) every stream failed with "Element failed to change
its state". Causes and fixes:
- `dishus.service` had `PrivateTmp=yes`, which hid the session's X auth cookie (SDDM keeps it
  in `/tmp`), so X refused the capture ("Authorization required"). The unit no longer uses
  it; temp files go to `$XDG_RUNTIME_DIR/dishus` (`TMPDIR`).
- The service can start before the X session exports `DISPLAY` to systemd, and then never
  had one ("no X11 display" until a restart). Each capture now reads `DISPLAY`/`XAUTHORITY`
  from the systemd user manager, only for X11 sessions (nothing changes when the manager has
  a Wayland display). The same goes for `dishus setup-capture` / `dishus pair`.
- A pipeline that can't start now names the element and its error instead of the generic
  GStreamer message; an unreadable auth file is reported as such.

Tested: Xvfb tests with an auth cookie (stream, missing cookie, wrong cookie), also in CI.
On a real XFCE desktop (X11, one monitor, SDDM), with the dev build in the new unit's
sandbox and no `DISPLAY` of its own, after a log out / log in: the phone streamed via NVENC
(checked in the log only) and via x264 with the GPU hidden from the service (seen on the phone).
On Hyprland, with the dev build in the shipped unit's sandbox: portal stream at native size
via NVENC with no errors and no X11 lookup in the log; sound and keyboard/mouse confirmed by
the owner. The phone did not try a lower resolution there (GPU scaling ran only in a hand-made
pipeline in the same sandbox on XFCE).
Not tested: the setup-capture / pair change on a real X11 session (tests and CI only),
multi-monitor X11, other display managers (LightDM, GDM on X11), X sessions that don't export
`DISPLAY` to systemd. Installed users get the new unit only when they reinstall.
`install.sh` now restarts a running service, so an update takes effect at once.
Tarball test in an Arch VM (SDDM, Openbox X11 session, cookie in `/tmp`; the `desktop_client`
example played the phone): fresh install streams; `--uninstall` removes binaries, unit and
enable link and keeps pairings; the 0.31 tarball reproduces the bug ("Authorization required",
no video); installing the main tarball over it restarts the service, drops `PrivateTmp`, and
streams; after a reboot (service started without `DISPLAY`) it streams with no manual restart.
Not tested there: keyboard/mouse (no uinput rule in the VM), a real phone reconnecting after
the restart.

## Lock screen of a logged-in session (tested 2026-11-14)

When an already-logged-in session locks, the daemon keeps running and the phone sees and uses the
lock screen, so the password can be typed from the phone. Tested only with caelestia's lock on
Hyprland (`loginctl lock-session`); hyprlock, KDE, GNOME and other lockers are untested. No
boot or login-screen support in main: login mode and an autologin + lock-at-start recipe were
tried on branches and are parked, not installed, not recommended.

## DiShus Desk: parked (owner, 2026-12-02)

The PC-to-PC remote desktop prototype stays on local branch `desk` as it is (phases 1a to 2
done there, see that branch's PLAN). Not merged, not shipped, no more work on it for now.
Only the capture-time fix was ported to DiShus (below).

## Next release (branch `next`, from 0.32)

Owner's order (2026-12-02): 1 small fixes, 2 stream quality (diagnose first), 3 landscape
mode on the phone, 4 file send as beta, 5 easier install and AUR prep. Report after 2 and 5.
The lean dev profile and the RUSTSEC-2026-0543 ignore (chrono, Windows only, recheck
2027-02-20) were taken over from `desk` so the CI audit passes.

1a. Frame times. The `pts_us` the phone gets was when the encoded frame left the GStreamer
pipeline: the encoder base class shifts PTS by (1000 h - first input PTS), and the conversion
to CLOCK_MONOTONIC then saw a future time and returned "now". Fixed with the unit-tested
function from `desk` (undo the shift with the first PTS into the encoder). Wire format and
field unchanged, so the current phone app works as is; its delay and A/V numbers now include
capture and encode time. The PC's per-second DEBUG line now shows capture-to-send. Measured
(loopback, nvenc, test pattern, `desktop_client`): 0 ms before (the stamp was taken at the
end), 2 ms avg / 2 to 5 ms max after. Windows frame times are untouched (other clock).

1b. NVENC without `cudascale`. GStreamer's nvcodec registers `cudascale` / `cudaconvert`
only when NVIDIA's NVRTC library loads; that is part of the CUDA toolkit, not the driver
(Arch: `cuda`; Debian/Kali: `libnvrtc12`, non-free). Without it every NVENC stream below
native size failed (`no element "cudascale"`) and DiShus fell back to x264; since 0.31 the
phone's default resolution is its screen height, so that hit most sessions. Now NVENC scales
on the CPU (`videoscale`) in that case. Reproduced here by hiding /opt/cuda in a user + mount
namespace with a fresh GStreamer registry: doctor showed the Kali error before; after, its
720p test encode passes, a note explains the missing GPU scaling and names the package, and
the daemon streams 1280x720 via nvenc (358 frames decoded by ffprobe). Not tested on Kali
itself yet.

1c. Windows on real hardware: see "Windows" at the top. `windows-sound` merged (owner, 2026-12-02).

2. Stream quality (approved by the owner 2026-12-02). Symptom: when away from home the picture
fell to the lowest quality and froze. The owner's service log (24 sessions since 2026-11-15):
the size never changed (always 2560x1440), the bitrate sat at the 500 kbps floor in bad
stretches, keyframe storms ("58 frames sent (20 key), 92 dropped, 43 stalled"), 10 of 25
sessions ended in a timeout right after such bursts, 3 relay rate-limit warnings.
Root causes, reproduced in the lab:
- A frame dropped on a full link broke the reference chain and forced a keyframe, about 60x a
  P-frame at 1440p (measured ~130 KB vs ~2 KB at 500 kbps). On 3 Mbit/s the PC sent 14 to 17
  Mbit/s, nearly all keyframes that didn't fit.
- The in-flight limit grew with the measured RTT, which includes our own queue: both grew
  (80 ms link, 3.2 s RTT).
- The bitrate fell 30 % per 500 ms and rose 15 % per 2 s, so it stayed at the floor.
Fixes (`pacing.rs`, `abr.rs`, `session.rs`): the queue is bounded in bytes (base RTT = lowest
RTT of 10 s); a keyframe is asked for only when the queue has room (re-asked every 250 ms);
on congestion fps goes 60 -> 30 first, then the bitrate goes to what the link delivered (held
while the queue drains); it probes up +15 %/s far below the rate where trouble started and
+4 %/s near it (forgotten after 10 s clean); picture size steps 1440 -> 1080 -> 720, never
lower, only after 5 s below the size's minimum bitrate with fps already lowered, and back up
after 8 s clean (doubling after a failed try), with no step down in a stream's first 8 s; a frame is given up after 2 s (outage), not
1 s; a size change keeps the sender and its queue. The per-second DEBUG line shows size,
delivered rate, queue, base RTT and relay/direct.
Numbers, LAB ONLY (loopback in a private user + network namespace shaped by `tc netem`, no
sudo, nothing outside changed; busy 1440p test picture: detailed still + moving 720p area;
`desktop_client` as the phone; `scripts/lab/net.sh`, 45 s each). Not measured on a phone,
LAN, mobile data or relay yet.

| Test | Before | After |
|---|---|---|
| 3 Mbit/s, 40 ms ("away") | 2.2 fps, 33 keyframes, frozen 37.2 of 44 s, at 500 kbps floor 44 s | 30.7 fps, 1 keyframe, 0 freezes, never at the floor, stayed 1440p |
| 10 -> 1.5 Mbit/s at 15 s -> 10 at 30 s, 0.5 % loss, 30 ms | 11.6 fps, 44 keyframes, 19 freezes, frozen 24.7 s, longest 11.3 s | 2 runs: 25.1 / 25.3 fps, 6 / 6 keyframes, 5 / 6 freezes, frozen 6.7 / 8.0 s, longest 3.4 / 3.4 s |
| no limit | 44.1 fps, 0 freezes | 48.7 to 49.3 fps, 0 freezes |

(A freeze = no frame for 500 ms or more.) Left: a sudden drop still costs one freeze of about
3.4 s while the video already in the network buffer drains. Earlier "after" runs varied (one
had 3 freezes, 5.2 s); the table shows the final code.

Unexplained log noise, checked read-only: 1,310 "Ignoring connection: accepting failed: ...
authentication failed" warnings since 2026-11-15. They come from the QUIC library: the first
(Initial) packet of a new connection fails its integrity check, before TLS and before the
gate, and nothing is kept. 1,308 were not within 60 s of a session, so not the owner's phone
(the app has no background connect); bursts of 1 to 3, median gap ~2 min, only while the PC
is on. The gate refused no device in that time. The daemon keeps a fixed UDP port and uses
port mapping (UPnP/NAT-PMP), so random internet probes are the likely source (unproven: the
line has no address). No hardening needed for safety; the log level is the only issue.

Phone test, real network (2026-12-02; the owner's Fold7 on a temporary test daemon with its
own config, test picture, real `dishus.service` untouched; one sample per case, mobile link
quality varied). Wi-Fi: direct, delay 26 to 32 ms, decode ~8 ms. Wi-Fi off mid-stream ->
mobile data: direct path again, RTT 45 to 60 ms, ~8 Mbit/s.
- First run: reconnect ~3 s, then the size fell 1440 -> 1080 -> 720 within 11 s (the new
  path stalls for a few seconds after a switch and looked like a slow link) and took ~53 s to
  get back to 1440p60.
- Fix (65f5e44): no size step down in a stream's first 8 s; step up after 8 s clean (was 20 s).
- Second run: reconnect 2 s, back at 1440p after 36 s; over the mobile part 1440p for 57 s,
  1080p 26 s, 720p 8 s; phone delay avg 59 ms, decode 8.4 ms. Back to Wi-Fi: ~1 s reconnect.

3. Landscape on the phone (aeaf056). Turning the phone makes the PC screen fullscreen
(immersive: system bars hidden, an edge swipe shows them for a moment); the keyboard hides
behind a small handle at the bottom: tap toggles it, drag up shows it, drag down hides it.
Portrait unchanged. Tested on the Fold7 over adb: handle tap and drags work; mouse swipes
near the bottom edge moved the pointer (68 move events) and never opened the keyboard;
rotating back and forth caused no reconnect and no stream restart; portrait unchanged.

App look (owner's request, 2026-12-02). New design: black, warm white and greys, one muted
clay colour for warnings and destructive actions only, no green; one typeface (Geist, OFL,
bundled, 165 KB, licence in the app's assets); new logo (a "D" sending a signal on a monitor)
as the adaptive launcher icon (with a themed-icon layer) and on the lock and first-run
screens. Screens: home (brand, title, PC rows with a PC symbol; a second line only for a
pairing that expires within 7 days or for two PCs with the same name; Forget behind the row
menu with undo), first run (one button: scan the code), settings as a full page (grouped,
fewer words), stream sheet (one status line, segmented controls, renew 30 days / 6 months),
glass status pill over the picture, monochrome keyboard with even label sizes, lock screen.
Dark only now (it followed nothing before either). Checked on the Fold7 with the owner's
font size 130 % and Bold text on: home, settings, remote screen, stream sheet. Not checked
in screenshots: the lock screen (always screenshot-protected), landscape after the restyle,
the PC symbol (installed, needs one look after unlock).

Log noise (owner's answer, 2026-12-02): the "authentication failed" warning is no longer printed
line by line; `lognoise.rs` counts it and logs one INFO line per hour when it isn't zero ("N
unauthenticated packets dropped in the last 60 min ..."), so a spike still shows. Same words at
another level or from another target still print (unit test).

4. File send, both directions (beta). Phone to PC came from the `file-send` branch; PC to
phone is new: `dishus send FILE...` on the PC (progress line, Ctrl-C cancels on both sides),
the phone asks (name, size, 60 s, then declined), saves into Downloads/DiShus through
MediaStore (no storage permission; hidden until complete; MediaStore numbers a taken name, so
nothing is overwritten), refuses with a reason above 4 GB or when less than 1 GB would stay
free, and offers Open. A glass bar over the picture shows either direction with Cancel; both
sides say "beta". Tested (temp daemon, test picture, Fold7, 2026-12-02/03): PC to phone 50 MB
at ~10 MB/s, same sha256 on both sides; the same name again became "test-50mb (1).bin";
Cancel on the phone, Ctrl-C on the PC and Decline each ended cleanly with no file and no
hidden pending entry left; phone to PC 50 MB, same sha256, again became "(1)", Cancel left no
partial file. Found and fixed on the phone: the picker is another app, Android paused DiShus
while it was open and the PC ended the session after ~30 s ("session ended (Timeout)"); the
send then failed at once with "Not connected". It now waits up to 20 s for the reconnect (one
retest: session dropped in the picker, reconnected, file arrived intact). Plus e2e tests for
PC to phone, decline, cancel and Ctrl-C (all workspace tests pass).

4b. Capture for demo videos (owner's addition). In the stream sheet: Screenshot (PNG of the
decoded frame at the stream's size, read from the picture's TextureView, so no status pill,
keyboard or other phone UI) and Record (H.264 straight into MP4 with MediaMuxer, no
re-encode; starts at a keyframe, asking the PC for one; REC dot, timer and Stop over the
picture). Files stay in the app's own folder; the result dialog offers "Save to gallery"
(MediaStore: Pictures/DiShus, Movies/DiShus). Size change while recording: the file is closed
and the next one starts at the new size's first keyframe ("...-2.mp4"), because an MP4 video
track has one size and players handle a change inside one file badly. Background, disconnect
or storage under 300 MB stop and finish the file; the writer queue is bounded (900 samples)
so a slow phone stops the recording instead of growing in memory. Tested on the Fold7:
screenshot 2560x1440 (dialog and gallery entry: width 2560, height 1440); "Save to gallery"
created Pictures/DiShus/...png; a 54 s recording in portrait and landscape with the keyboard
shown and hidden, stopped by going to the background (no crash, file finished, 44 MB);
1440p -> 720p -> 1440p while recording gave 3 files, matching the PC's 3 stream restarts.
PC sound: this phone's MP4 writer refuses Opus ("Failed to add the track"), so the first build
saved video only and said so; the recorder now converts the PC's sound to AAC on the phone
(its own codecs; the video is still not re-encoded). Checked on the PC with ffprobe after
sending the file there with DiShus itself (adb file pulls broke this phone's USB link twice):
20.8 s recording, H.264 Constrained Baseline 2560x1440, 1144 frames (~55 fps), first packet a
keyframe at 0.000; AAC-LC 48 kHz stereo, 20.69 s, mean -23.1 dB (not silence); full decode
with no errors; same sha256 on phone and PC. The screenshot sent the same way: PNG 2560x1440,
only the PC picture. A/V sync not measured (needs a test signal). The 3 files of the size
change test were not ffprobed (they had no sound and were deleted in the cleanup). The REC
pill now sits under the status pill in portrait (checked: no overlap).
Cleanup 2026-12-03: test PC forgotten on the phone, test files deleted from the phone
(Downloads, gallery, app folder), "Allow screenshots" off (app screenshots now black), temp
daemon stopped and target/lab/phone deleted; the owner's dishus.service untouched.
Small thing seen: "Forget sunqd?" doesn't say which one when two PCs share a name. Lab note: the lab's test
picture is 2560x1440 but the test source reports 1920x1080 (`capture/worker.rs`), so "1080p"
doesn't scale it in the lab; real screens report their real size.

5. Easier install. `dishus setup-input` (Linux): when /dev/uinput isn't writable it shows a
short script (udev rule with `uaccess`, `uinput` in modules-load.d, udev reload, `modprobe
uinput`, re-trigger of the uinput device only), asks once and runs it with one `sudo`, then
checks the device and says either "works now" (the daemon retries uinput by itself, no
restart) or "log out and back in". `--print` only prints it, `--yes` skips the question; it
refuses to run as root and refuses to guess without a terminal. `doctor` and `install.sh`
point to it; README updated. Tests: 2 unit + 4 end-to-end with stand-in sudo/udevadm/modprobe
and a temp root (one sudo, files and modes, the re-login message, "already set up" runs
nothing, --print, no terminal). On this PC (uinput already works) it said "already set up"
and changed nothing; the real sudo path has not run on a machine that needs it.
AUR prep: `packaging/aur/dishus/` (stable, from the release tarball; pkgver and checksum to
set at the next release) and `packaging/aur/dishus-git/` (version from `git describe`), both
with a post-install message. Fixed a missing dependency: PC sound needs `opusenc`, which is in
`gst-plugins-base`, not `-libs`. `check()` also runs the CLI tests. Tested: `makepkg` of the stable
PKGBUILD on a `git archive` of HEAD (in target/lab, deleted after): built in 6 min 23 s, all
138 tests in check() passed, the package holds dishus, dishus-daemon, dishus-share-picker, the
user unit, the rule (not active), docs and licences, 17.6 MB installed. `namcap` isn't
installed here, so no lint yet. Not installed with pacman (it would replace nothing, but it's
the owner's system). .deb:
`packaging/deb/build-deb.sh` (dpkg-deb only) plus a CI job that builds it on Ubuntu 24.04,
installs it with apt and runs it; the binaries need glibc 2.39 (Ubuntu 24.04+, Debian 13+).

Release number (owner, 2026-12-03): 0.69 (crate 0.69.0, APK versionCode 8), not 0.4.0.
Branch `readme-0.4` is the release line (version, README, logo); merged into main on 2026-12-03.

Bug found by the owner on their PC (2026-12-03), before the release: a picture from the phone
was refused with "the PC could not save the file". The systemd unit's sandbox
(`ProtectHome=read-only`) let the service write only in its own folders, not in
Downloads/DiShus; the lab daemon and the e2e tests don't run under systemd, so no test saw it.
Fix: `ReadWritePaths=-%h/Downloads` in the unit (the rest of home stays read-only), and the log
line for a read-only save now says how to allow another Downloads folder (unit test). Checked
with a transient systemd unit with the same sandbox (write refused without the line, works
with it), then on the owner's PC with the owner's OK (unit backed up as dishus.service.bak): the same
3,046,484-byte picture arrived intact. Translated Downloads folder: needs a drop-in (README).

AUR: not submitted. AUR account registration is closed for everyone (2026-12-03); the owner
will create an account and upload `packaging/aur/dishus` and `dishus-git` when it reopens.
Both names were free on 2026-12-03.

Files from the phone are on by default (owner, 2026-12-03): before, the PC refused them until
`[files] enabled = true`, so the app's "Send files" row only said "off on this PC" for
everyone. Only paired phones (which already control the keyboard) can send; files only go into
Downloads/DiShus, are never opened or executable and never replace anything; `enabled = false`
turns it off. Tests: config default and explicit off, and the two "turned off" e2e tests now
set it off explicitly.

## After 0.69 (owner's order, 2026-12-04)

`readme-0.4` was fast-forwarded into main on 2026-12-03 and 0.69 is published as a pre-release.

1. File send path safety. The name cleaning moved from the daemon to `dishus-proto/src/filename.rs`
   and the phone now uses it too, through the core (`clean_file_name`); before, the app had its own
   weaker copy (fewer invisible characters, a length cut that could split a character, no
   extension kept). Look-alike slashes (U+2044, U+2215, U+29F8, U+FF0F, U+FF3C) and the line and
   paragraph separators are dropped too. Found and fixed on the phone: the app turned the offered
   size into a Kotlin Long, so a size above 2^63 became negative and passed both the 4 GB and the
   free-space check; the check is now `check_incoming_file` in the core, in 64-bit numbers.
   Tests: hostile-name table (../, absolute, C:\, C:x, \\server, \\?\, :streams, ., .., hidden
   names, device names incl. COM¹, RLO, zero width, look-alike slashes, NUL, ESC, CR/LF,
   combining marks, empty), long names (199 to 10,000 units of 1 to 4-byte characters), 50,000
   random hostile names, all checked against the same promises (one plain name in the folder,
   Linux and Windows rules, numbered and .part names too); on disk: hostile names leave nothing
   outside the folder; links in the folder (to a file, dangling, as the .part, to a folder) are
   never written through and stay as they were; sizes up to 2^64-1 refused without overflow on
   both sides; e2e over QUIC with a hostile raw phone. The tests were checked by breaking the
   cleaner twice (no dot trimming: 4 failed; no device rename: 3 failed). CI now also runs the
   core's tests with its app bindings (`--features ffi`), which `--workspace` never compiled.
   README: threat model section. SECURITY.md: received files section and threat rows for files;
   corrected: it claimed `PrivateTmp` (not set, see the unit) and an Android path "never run on a
   device".

2. Update notifications (owner's decisions 2026-12-04: no signed checksums yet, Windows only
   notifies, Linux notification on by default, versions 1.31, 1.69, 2.31... compared per part).
   Shared choice in `dishus-proto/src/update.rs`; PC `[updates] check/beta`, daily check plus a
   notification once per version, doctor line; app: check on start at most once a day,
   Settings → Updates, download on tap, SHA256SUMS + package + newer versionCode + same signing
   certificate, then PackageInstaller. Phone test 2026-12-05 on the owner's Fold7 (fake release
   list through adb reverse; test build A = 0.69 vc 8 with `-Pdishus.updateUrl`): one list
   request on start, downloads only after taps, headers Accept / Accept-Encoding / Connection /
   Host / User-Agent `DiShus/0.69` only; wrong checksum refused; APK signed with another key
   (correct checksum) refused; the real release-signed 1.31-test (vc 9) installed through
   Android's dialog, first-install date kept (data and pairing kept, owner confirmed). The test
   build stays on the phone, so the real 1.31 needs versionCode 10+. Found: a release list cached
   before a release's files change gives "larger than the release says" until Check now (fine for
   real releases, whose files don't change). Owner's remark: Play Protect / Samsung scan screens
   on sideloaded installs look scary; options given (Play, developer verification, F-Droid),
   owner to decide. Not tested: the daily limit on the phone across restarts (the 1.31-test
   build talks to real GitHub, which can't be watched; the rule is the same `due()` the first
   start used), Windows (no local Windows build; CI builds it on push).

## File send, phone to PC (branch file-send 2026-11-14; merged into `next` 2026-12-02)

Built on `audio-watchdog` (main plus the sound restart fix), nothing from `windows-sound`.
Not pushed, not released.

- Protocol: new ALPN `dishus/session/3` (session/2 plus files). The phone offers 3, 2 and 1; old
  PCs keep working without the button. Feature checks compare versions (>= 2 for sound), so
  sound works on session/3 too. After Welcome the PC sends `FilesInfo` (on/off, max size).
  One QUIC stream per file: offer (name, size), the PC accepts or refuses with a reason, the
  bytes, then the PC answers with the name it really used.
- PC rules: off by default (`[files] enabled = false`), 2048 MB per file, refuses when the disk
  would have under 1 GB left, one file at a time. Only `Downloads/DiShus` (`XDG_DOWNLOAD_DIR`
  or user-dirs.dirs on Linux, the Downloads known folder on Windows). Names keep only the last
  path part, lose control, invisible (RTL override) and Windows-forbidden characters and
  leading or trailing dots; Windows device names get a `_` on every OS; max 200 bytes. Data
  goes to a new `.part` (O_EXCL, never executable) and is moved with a no-replace rename, so a
  taken name becomes `name (1).ext` and nothing is overwritten, even a file created during the
  transfer. Exactly the announced size or nothing; cancel, stalls (30 s), revoke, kill or the
  session ending delete the `.part`. Never opened. Windows adds the internet zone mark. Log
  line, desktop notification, and a `files` line in `dishus status`.
- App: paperclip button (session/3 only), "file sending is off on this PC" with how to turn it
  on, a one-time warning, Android's picker (several files), progress with speed and Cancel,
  a summary with the saved names. The open picker gets at most 60 s before it counts as leaving the app
  (it used to end the session and could lock the app).
- Proof: 12 unit tests (names, numbering, limits, no overwrite, leftover `.part` kept, not
  executable), 11 e2e tests (off, bytes and no overwrite, hostile names incl. `../../x`,
  `..\..\y`, `CON.txt`, cancel halfway, wrong sizes, busy, revoke mid-transfer, nothing on
  session/2, sound on session/3, phone core send and cancel). Each was seen failing first.
  A real daemon (temp dirs) with `desktop_client send-file`: 3.5 MB saved byte for byte,
  `big (1).bin`, `../../escape.txt` -> `escape.txt` in the folder, `CON.txt` -> `_CON.txt`,
  too big refused, cancel left nothing. Release APK builds with the same signing key.
- Not tested: a real phone (picker, grace, progress bar, cancel), anything on Windows (the
  Windows code is not even compiled yet: no Windows target here; CI would compile it on a
  push), a real slow network. Files come out 0600 in a 0700 folder on Linux (the daemon's
  private umask), which is safe but stricter than a browser download.

## Login-screen mode, plan only (2026-11-14, not started; waiting for the owner's OK)

Goal: after boot, at the login screen, type the password from an already paired phone.

Facts on the owner's PC (read only): SDDM 0.21 with an X11 greeter (no `DisplayServer`
set, X11 is the default); the network is up before login; `/dev/uinput` is `root:input 0660` plus a
logind ACL for whoever has the active session (at the greeter that is the sddm user, not
the owner); the screen lock is caelestia's own (ext-session-lock, PAM `passwd` with
pam_faillock); SDDM's PAM also uses pam_faillock (defaults: 3 failures, 10 minutes locked).

1. A second daemon, `dishus-daemon --boot`, as a system unit `dishus-boot.service`
   (`Before=display-manager.service`), user `dishus-boot` (sysusers.d, no shell, no home),
   state in `/var/lib/dishus-boot` (0700). Own iroh identity, so it never clashes with the
   owner's daemon. It is idle (no input device, no capture, endpoint closed) whenever a
   graphical session is active on seat0, and comes back on logout.
2. Input: `/dev/uinput` only. Not the `input` group (that also reads the real keyboard). Either
   systemd `OpenFile=/dev/uinput` (the unit passes an open fd, no group at all; needs a check
   that the evdev crate can use an fd) or one udev line giving the `dishus-boot` group an ACL
   on `/dev/uinput` only.
3. Video: the greeter is an X11 server. SDDM runs `Xsetup` as root when it starts; one line
   (`xhost +SI:localuser:dishus-boot`) lets only that user read the greeter's screen, with
   GStreamer's `ximagesrc` (already a dependency). NVENC if the NVIDIA nodes are usable by
   the user, else x264. No picture, no login mode (owner's rule): a password is never typed
   unseen. A password typed into the user name field would end up in the journal.
4. Root is needed only to install: the unit, the user, the uinput rule, the Xsetup line.
   At run time nothing runs as root. Sandbox: ProtectSystem=strict, ProtectHome=yes,
   NoNewPrivileges, empty CapabilityBoundingSet, DevicePolicy=closed with DeviceAllow for
   uinput and the GPU nodes, RestrictAddressFamilies (inet, unix, netlink),
   SystemCallFilter=@system-service, RestrictNamespaces, LockPersonality, PrivateTmp with
   the X socket bound in.
5. Allowlist: its own `/var/lib/dishus-boot/devices.toml`, only phones turned on for login mode
   with `sudo dishus boot allow <phone>` from a logged-in session. No pairing ALPN at all:
   pairing is impossible at boot. The phone learns the login-mode address from the normal
   daemon during a normal session. `dishus revoke`, `dishus kill` and expiry reach the boot
   daemon through its control socket (owner-only, can remove but never add). Login-mode
   pairings last 30 days, renewed only from inside a session.
6. Brute force: the phone's key only exists while the app is unlocked, and the app asks its
   password again before every login-mode connection. On the PC: pam_faillock already locks
   after 3 failures (checked: SDDM's PAM includes system-login, then system-auth). The boot
   daemon adds limits a phone can't dodge (counting Enter presses can be, by clicking the
   login button): each login-mode session lasts at most 3 minutes, at most 3 sessions per hour
   per phone, and after 5 sessions in a day with no login following, login mode is off for
   that phone until re-allowed from a session. Every use is logged and shown as a notification
   at the next login.
7. Same Wi-Fi: nothing changes from today. QUIC with keys, unknown phones are dropped after
   the handshake before any data, no TCP port, nothing shown without a paired key. Optional
   `boot.direct_only`.
8. Off by default: nothing is installed until `sudo dishus boot enable`; `sudo dishus boot
   disable` removes all of it.
9. Not possible: a disk-encryption (LUKS) prompt (it runs before the system and its network
   start), the UEFI boot menu.

Lock screen while logged in (the normal daemon, today): input should already work (the
virtual keyboard is a normal keyboard to Hyprland, and the logind ACL stays with the owner
while locked). Whether the portal picture shows the lock screen on Hyprland is not known; it
needs a 2-minute test with the owner (lock, connect, look). Note: this means a stolen,
unlocked, paired phone can already try passwords on the lock screen today; pam_faillock limits
that to 3 tries per 10 minutes.

Windows (later, maybe): a SYSTEM service that starts a helper in the console session on the
Winlogon desktop (DXGI duplication and SendInput work there only as SYSTEM), plus SendSAS for
Ctrl+Alt+Del. This is how RustDesk does it. It would also fix UAC prompts. It is a network
service running as SYSTEM: a big risk and a lot of code. Only worth it if friends really ask.

Unknowns, all untested: the Xsetup grant, passing a uinput fd to the service, NVENC as a
system user, telling the greeter apart from a user session in logind, and whether the lock
screen shows in the picture on Hyprland.

## Next (none started; each needs the owner's go)

1. Later (the owner postponed it on 2026-11-14): Windows video without a video processor, a
   CPU BGRA to NV12 fallback for the software encoder. GPU path stays the default. About 150
   lines in `capture/win/`, the converter testable on Linux. Needs a test on a real Windows PC
   with a GPU afterwards (the owner or a friend), to show the GPU path is unchanged.
2. `dishus doctor` on Windows blames hybrid graphics for that failure, and the daemon logs
   "encoders: software" right after its capture check failed. Both messages are wrong.
3. A real phone against the Windows VM (needs the owner and a phone, about 5 minutes).
4. Turning the PC on from the phone (Wake-on-LAN). The owner's request was "the PC opener";
   that reading is not confirmed yet. Needs Wake-on-LAN enabled in the BIOS by the owner, and
   only works from the same network unless the router or another device can send the packet.
5. Controlling the login screen, to type the password from the phone (tried on branch
   `login-mode`, now parked; see the lock-screen note above). Windows: a system service
   that captures the Winlogon desktop (would also cover UAC prompts). Linux: a root helper for
   the greeter, which the portal can't capture. Big and security-sensitive. The boot menu
   itself can't be done in software.
6. iOS: still blocked by Apple's $99/year. Free sideloading expires every 7 days and needs a
   Mac or AltStore.
7. Parked: the setup-capture token-reuse bug, the zero-install plan.

## Decisions (made without asking; revisit freely)

1. **Video transport = one QUIC uni-stream per encoded frame** (the "drop-old-frames stream"
   option), not datagrams. QUIC fragments and retransmits inside a frame, so the receiver
   never sees a half frame. Congestion is handled on the *sender*: if more than N frames are
   un-acked, new frames are dropped until the next IDR, and an IDR is forced. Lost frames
   therefore never reach the decoder as corruption. The phone can still request a keyframe
   (decoder error, resume from background).
2. **Wire format = `postcard` (serde) inside u32 length-prefixed frames**, 64 KiB cap on the
   control stream, 8 MiB cap per video frame. Every decoded message runs `validate()`.
3. **Two ALPNs**: `dishus/session/1` and `dishus/pair/1`. An `EndpointHooks::after_handshake`
   gate rejects a session connection whose TLS-proven EndpointId is not on the allowlist (or is
   expired, or the daemon is in lockdown), and rejects every pairing connection while the
   pairing window is closed. No application bytes are read before the gate.
4. **Pointer = touchpad (relative) mode.** Absolute positioning through uinput gets classified as
   a tablet/touchscreen by libinput and is mapped differently per compositor and monitor
   layout. Relative mode works everywhere. Tap = click at the cursor, as on a laptop touchpad.
5. **`dishus kill` = cut all sessions + persistent lockdown** until `dishus unlock`. A panic
   button that the next reconnect undoes is not a panic button.
6. **Capture permission is obtained while the user is at the PC.** `dishus pair` (and
   `dishus setup-capture`) runs the portal once with `persist_mode = until revoked` and stores the
   restore token, so remote sessions don't hit a dialog nobody is there to click. All monitors
   are selected at once so the phone can switch monitors without another dialog.
7. **Capture only runs while a session is active.**
8. **Power/sleep/wake keycodes are rejected** by the daemon (KEY_POWER, KEY_SLEEP, KEY_WAKEUP,
   KEY_SUSPEND). Everything else in 1..=248 plus mouse buttons is allowed.
9. **One active session at a time.** A newer authenticated session replaces the older one (this
   makes reconnects after a network change seamless); both events are notified.
10. **Keycodes follow the PC's XKB layout.** The phone sends evdev keycodes; the keyboard UI is
    labelled US-QWERTY.
11. **GStreamer** over ffmpeg bindings: it already has the PipeWire source and NVENC/VA/x264
    encoders as plugins, and the Rust bindings are mature. The daemon links only `gstreamer`,
    `gstreamer-app`, `gstreamer-video`.
12. **Capture/encode runs in a per-session worker process** (`dishus-daemon --capture-worker`).
    Measured on RTX 5070 Ti: any process that loads NVENC carries ~300 MB RSS (NVIDIA userspace
    driver mappings; ~90 MB anonymous), and GStreamer keeps the CUDA context alive after the
    pipeline stops. Splitting it out keeps the network-facing daemon at ~26 MB, means nothing
    GPU-related is resident between sessions, and isolates media-stack crashes from the process
    that owns the input devices.
13. **No CUDA colour conversion unless downscaling.** NVENC takes BGRx from system memory directly;
    `cudaconvertscale` would pull in NVRTC (~100 MB). With `max_height` set, `cudascale` is used.
14. **Zero-copy DMA-BUF capture is not implemented yet.** PipeWire is forced to SHM buffers; one
    memcpy per frame. A DMA-BUF → CUDA import path is future work.
