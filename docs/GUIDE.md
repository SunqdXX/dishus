# Using DiShus

## The remote screen

- Touchpad: one finger moves, tap clicks, two-finger tap or long-press right-clicks, double-tap
  and hold drags, two fingers scroll, pinch zooms the picture.
- Ctrl/Alt/Shift/Super: tap for the next key, long-press to hold. Keys follow your PC's layout;
  the labels are US.
- Turn the phone sideways for a fullscreen picture. The keyboard then sits behind a handle at
  the bottom: tap it, or drag it up.
- The gear opens quick settings: frame rate, quality, resolution, monitor, sound volume, files,
  capture, renew, direct or relay.
- Several monitors: pick one in quick settings, or tap the monitor button on the remote screen
  to go to the next. The pointer stays on the monitor you see, and the app remembers the
  monitor for each PC. If one is missing, see
  [Troubleshooting](TROUBLESHOOTING.md#the-phone-shows-only-one-of-my-monitors-linux).
- Sound: the speaker button plays the PC's sound on the phone. While it's off, the PC records
  nothing. About 0.1 s behind the picture.
- Lock screen: if your session locks, the phone shows the lock screen and you can type your
  password from it. Tested only with Caelestia's lock on Hyprland.

### Files (beta)

- Phone to PC: quick settings → **Send files to the PC**. They land in the PC's
  Downloads/DiShus. Up to 2 GB per file by default.
- PC to phone: `dishus send FILE...` on the PC. The phone asks first, then saves into its
  Downloads/DiShus. Up to 4 GB, and only if at least 1 GB stays free.
- Both ways show progress and can be cancelled. A file that's there already is never replaced
  (the new one gets " (1)"), DiShus never opens a file, and an unfinished file is deleted.
- Keep the remote screen open while sending.
- Tested on one phone: 50 MB each way arrived intact, about 10 MB/s from PC to phone at home.
  Not tested: Windows PCs, large files over mobile data.

On by default: only phones you paired can send, and they can already type on your PC. To refuse
files from the phone, set `enabled = false` under `[files]` (see [Settings](#settings)).

### Screenshot and recording

Quick settings → **Capture**. Screenshot saves a PNG of the PC screen at the stream's size.
Record saves an MP4 of the stream as it arrives: the picture isn't re-encoded, and the PC's sound
is converted to AAC on the phone. The phone's buttons are never in the picture. Files stay in the
app until you tap **Save to gallery**, right after the capture or later under **Capture → Not in the
gallery yet**. Saving moves them out of the app. If the picture size changes while recording, the recording
goes on in a new file.

Tested on one phone (Galaxy Z Fold7). Not measured: how well sound and picture stay in sync in a
recording.

## SSH terminal

A terminal on the PC, on the phone. It is off by default: with the PC's login a phone can then do
anything that account can. To allow it, on the PC:

1. Run an SSH server.
   - **Linux:** package `openssh` or `openssh-server`, then `sudo systemctl enable --now sshd`
     (`ssh` on Debian and Ubuntu).
   - **Windows:** Settings → System → Optional features → add **OpenSSH Server**, then start
     "OpenSSH SSH Server" in Services and set it to Automatic.
2. Put `enabled = true` under `[ssh]` in `config.toml` and restart DiShus (see
   [Settings](#settings)). `dishus status` shows whether it is on.

DiShus reaches the SSH server on `127.0.0.1`, so it doesn't need an open port 22. Windows opens
that port when it installs the server; if you only use SSH through DiShus, turn off the "OpenSSH
SSH Server" rule in the Windows firewall.

On the phone: Home → the `>_` icon (SSH). Pick a paired PC (through DiShus: no IP, works away from home) and
type the PC's username and password. On Windows that is the account password, not the PIN.
**Remember on this phone** keeps the login, encrypted with a key that stays in the Android Keystore.
"Other computer" connects to an address you type instead, without DiShus in between. The first time
it shows that computer's key and asks; if the key is a different one later, it warns you.

When the session runs through a paired PC, **SPLIT** puts the PC's screen on top and the terminal
under it (side by side in landscape). In the split, **KEYS** shows or hides the keyboard,
**FULL** is the terminal alone, **HIDE** is the screen alone (the `>_` button brings the terminal
back) and ✕ closes SSH. The session ends when you close it, lock the app or go to the home screen.

`dishus kill`, `dishus revoke` and an expired pairing close the terminal at once. A program you left
running on the PC in the background (`nohup`, `tmux`) goes on, as with any SSH.

Limits: on Windows a program started over SSH runs outside your desktop, so a window won't appear
on the PC's screen.

## Pairing and expiry

- A pairing code works once, for 60 seconds.
- A pairing lasts **180 days** (set `expiry_days`, 1 to 180, in the PC's config).
- Renew it while connected: quick settings → **Renew 30 days** or **Renew 6 months**, or on the
  PC with `dishus renew <phone>` (180 days, or `--days 1` to `180`).
- `dishus list` shows each phone's expiry. `dishus revoke <phone>` removes one. `dishus kill` cuts
  every connection and refuses new ones until `dishus unlock`.

## Updates

- **Phone:** at most once a day, when the app starts, it looks for a newer release. If there is
  one, "Update available" shows on the home screen with the release notes. Download and install
  checks the APK against the release's SHA256SUMS and makes sure it's DiShus, newer, and signed
  with the same key as your app. Then Android's own dialog asks you to tap Install, and your
  pairings stay. The first time, Android asks you to allow "Install unknown apps" for DiShus.
  Settings → Updates: Check for updates (on), Beta updates (off), Check now.
- **Linux:** the daemon shows a desktop notification once per new version, and `dishus doctor`
  says whether one exists. Update with your package manager or the new tarball's `./install.sh`.
  DiShus never replaces itself.
- **Windows:** the same notification and doctor line. Download the new installer from the
  release page. DiShus doesn't replace itself.
- Pre-releases (betas) only if you turn on beta updates (phone) or set `beta = true` (PC).

**No telemetry.** The only request is
`GET https://api.github.com/repos/SunqdXX/dishus/releases`, at most once a day (and each time
you run `dishus doctor`). No account, ID or cookie is sent, only the User-Agent `DiShus/<version>`.
GitHub sees your IP address and that version. The phone downloads the update from GitHub only
when you tap Download. To turn it all off: app Settings → Updates → Check for updates, and on the
PC `check = false` under `[updates]`.

To update the PC by hand, run the new `./install.sh`, or install the new .deb and run
`systemctl --user restart dishus`. A connected phone drops for a few seconds and reconnects.

## Settings

Optional `config.toml` in `~/.config/dishus/` (Linux) or `%APPDATA%\dishus\` (Windows):

```toml
pc_name = "my-desktop"        # name shown on the phone
relays = []                   # empty = iroh's public relays, or ["https://relay.example.org/"]
disable_relays = false        # true = direct connections only
expiry_days = 180             # pairing lifetime, 1 to 180
pairing_ttl_secs = 60         # pairing code lifetime, 10 to 60
udp_port = 0                  # 0 = random

[video]
encoder = "auto"              # Linux: auto, nvenc, vaapi, vaapi-lp, x264, openh264
                              # Windows: auto, nvenc, qsv, amf, hardware, software
max_bitrate_kbps = 20000
show_cursor = true

[files]
enabled = true                # false = refuse files from the phone
max_file_mb = 2048            # largest file accepted from the phone

[ssh]
enabled = false               # true = paired phones may reach this PC's SSH server
port = 22                     # where that server listens

[updates]
check = true                  # false = never ask GitHub for new releases
beta = false                  # true = also tell about pre-releases
```

Restart after editing: `systemctl --user restart dishus`, or on Windows open the installer again.

## Uninstall

- Windows: `dishus uninstall`.
- Linux tarball: `./install.sh --uninstall`. The .deb: `sudo apt remove dishus`.
- If you ran `dishus setup-input`: `sudo rm /etc/udev/rules.d/70-dishus-uinput.rules
  /etc/modules-load.d/uinput.conf`.

Pairings stay in `~/.config/dishus` / `%APPDATA%\dishus` until you delete them.

## What works where

| | Status |
|---|---|
| Linux, Hyprland (Wayland) | tested by us: picture, keyboard, mouse, sound, files both ways |
| Linux, X11 (XFCE) | picture tested by us (keyboard and mouse there not checked) |
| Linux, KDE Plasma | reported working by friends (older versions) |
| Windows (the exe) | tested by us on a real PC: picture, keyboard, mouse, sound. Files not tested on Windows yet |
| Android | Android 9 or newer. Tested on Samsung Galaxy phones with Android 16; older versions untested |
| Graphics | NVIDIA, Intel, and no graphics card (CPU encoding) reported working |
| Networks | home Wi-Fi, mobile data, and a switch between them (back in 1 to 3 s in our tests) |
| Several monitors | tested by us on Hyprland with two monitors (one rotated): switching, and the pointer staying on the monitor you see. Should work the same on GNOME and KDE (one dialog, tick every monitor); not tried there yet. Windows: the pointer math checked in a VM with one monitor; two monitors not tried yet |

Not tested: GNOME, AMD graphics, other phone brands, multi-monitor X11, X11 with LightDM or GDM.
If you try one, please open an issue.

### Weak connections

When the link gets slow, DiShus lowers the frame rate first, then the bitrate, then the picture
size (never below 720p), and goes back up once the link recovers. Numbers below are **lab only**
(a shaped link on one PC with a test client, not a phone):

| Link | 0.32 | 0.69 |
|---|---|---|
| 3 Mbit/s, 40 ms | 2.2 fps, frozen 37 of 44 s | 30.7 fps, no freezes, stayed 1440p |
| 10 to 1.5 to 10 Mbit/s, 0.5 % loss | frozen 24.7 s, longest 11.3 s | frozen 6.7 to 8.0 s, longest 3.4 s |

Not measured yet: the same on a real phone over a slow network, over a relay, battery use.
