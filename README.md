<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo.svg">
    <img src="docs/media/logo-dark.svg" alt="DiShus logo: a D sending a signal, on a monitor" width="96">
  </picture>
</p>

<h1 align="center">DiShus</h1>

<p align="center">Your Android phone becomes the screen, keyboard and mouse of your own PC, from anywhere.</p>

The phone shows the PC screen live, with the PC's sound. The top half is a touchpad, the bottom
half a full PC keyboard (Ctrl, Alt, Super, Esc, F1 to F12, arrows). The phone connects straight to
your PC: no account, no server of ours, no port forwarding. Free and open source.

<!-- MEDIA (owner supplies): docs/media/hero.gif. The phone typing a command into the PC's
     terminal and the touchpad moving the pointer. GIF under 8 MB, about 800 px wide. -->

<!-- MEDIA (owner supplies): app screenshots in docs/media/, without personal PC names or IDs:
     screen-home.png (PC list), screen-remote.png (picture + keyboard),
     screen-sheet.png (quick settings), screen-file-offer.png (file from the PC).
     Show them side by side, each about 250 px wide. -->

<!-- MEDIA (owner supplies): longer demo videos go on the release page, not in the repo.
     Link them here: "Videos: see the release page." -->

## What it does

- See and use your PC from the phone: picture, keyboard, touchpad mouse.
- Hear the PC on the phone (Linux and Windows PCs). Off until you turn it on.
- Files both ways, **beta**: send files from the phone to the PC, and from the PC to the phone
  with `dishus send`. The receiving side saves them into Downloads/DiShus.
- Screenshot and recording on the phone: a PNG of the PC screen, or an MP4 of the stream.
- Works on home Wi-Fi, on mobile data, and when the phone switches between them.

Tested in this release: everything above with a Linux PC (Hyprland) and a Samsung Galaxy Z Fold7
(Android 16). Files and recording are new and were tested on that one phone only.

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

## Not supported yet

- **No login screen or boot.** DiShus runs inside your logged-in session. After a restart it
  starts only once you log in at the PC.
- **No iPhone.** Apple needs a $99/year developer account to install apps.
- No Mac PC.
- Windows: no video on PCs whose graphics have no video processor (for example without a GPU
  driver). The Windows lock screen, Ctrl+Alt+Del screen and UAC prompts can't be seen or used
  (Windows doesn't let apps do that).

## Install

Get the files from the [latest release](https://github.com/SunqdXX/dishus/releases/latest): one for
the PC, plus the APK for the phone. Each release has a `SHA256SUMS` file to check them.

### Linux

The binaries need glibc 2.39 or newer (Arch, Ubuntu 24.04+, Debian 13+, Fedora 40+). Older
distros: [build it yourself](#building-from-source).

Arch: an AUR package is coming. Until then use the tarball, or build it with
`packaging/aur/dishus/PKGBUILD`.

Ubuntu 24.04+ and Debian 13+:

```sh
sudo apt install ./dishus_*_amd64.deb
systemctl --user enable --now dishus
dishus setup-input
dishus pair
```

Any other distro, into your home folder:

```sh
tar xf dishus-*-linux-x86_64.tar.gz
cd dishus-*-linux-x86_64
./install.sh
dishus setup-input
dishus pair
```

`install.sh` checks which video encoders work and prints the one command to install anything
missing. `dishus setup-input` lets the phone type and click (see [Keyboard and mouse
access](#keyboard-and-mouse-access)). On Wayland, `dishus pair` first asks which screen to share:
pick the **whole screen** and tick "remember" (Hyprland: "Allow a restore token"). Then it shows a
QR code for the phone.

Updating: run the new `./install.sh` (or install the new .deb and run `systemctl --user restart
dishus`). A connected phone drops for a few seconds and reconnects by itself.

### Windows

Run `DiShus-<version>-windows-x86_64.exe`. No admin rights needed. It isn't signed, so click
**More info → Run anyway**, then **Allow** at the firewall prompt. It installs for your user,
starts when you sign in, and shows a QR code.

### Phone

Install the APK, open DiShus and choose an app password. It locks the app and encrypts your
pairings, and it can't be recovered. Tap **Scan QR**, scan the PC's code, then tap your PC.

<!-- MEDIA (owner supplies): docs/media/pairing.gif. Scanning the PC's QR code and the PC
     appearing in the app. Blur or crop the QR code: it holds the PC's IP addresses.
     GIF under 8 MB. -->

## Using it

- Touchpad: one finger moves, tap clicks, two-finger tap or long-press right-clicks, double-tap
  and hold drags, two fingers scroll, pinch zooms the picture.
- Ctrl/Alt/Shift/Super: tap for the next key, long-press to hold. Keys follow your PC's layout;
  the labels are US.
- Turn the phone sideways for a fullscreen picture. The keyboard then sits behind a handle at
  the bottom: tap it, or drag it up.
- The gear opens quick settings: frame rate, quality, resolution, monitor, sound volume, files,
  capture, renew, direct or relay.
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
app until you tap **Save to gallery**. If the picture size changes while recording, the recording
goes on in a new file.

Tested on one phone (Galaxy Z Fold7). Not measured: how well sound and picture stay in sync in a
recording.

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

## Security

- **Never share your pairing QR code or `dishus://pair` link.** Whoever uses it first within
  60 seconds controls your PC until you revoke them.
- No account and no server of ours. The phone and the PC talk over QUIC with TLS 1.3, encrypted
  end to end. Each phone has its own key, and the PC lets in only keys it paired. It checks this
  before it reads anything a phone sends.
- When a direct connection isn't possible, the data goes through a relay (iroh's public ones by
  default, or your own). A relay can't read the data, but it sees which keys talk, when and how
  much. `disable_relays = true` allows direct connections only.
- The PC has one UDP port for QUIC (random unless you set `udp_port`) and may ask your router to
  forward it (UPnP/NAT-PMP). It opens no TCP port.
- The app is locked with your password. Your pairings are encrypted with it and with an Android
  Keystore key.
- Power, sleep and wake keys from the phone are refused.
- Files from the phone only go into Downloads/DiShus, are never opened and never replace a file.
- Update check: one request a day to GitHub's release list, no telemetry (see [Updates](#updates)).
- There has been no external security audit.
- Lost your phone? `dishus kill`, then `dishus revoke <phone>`.

Details and known weak spots: [docs/SECURITY.md](docs/SECURITY.md).

### Threat model

**A phone you paired**, or anyone holding it while the app is unlocked, can do what you can do
at the PC: see the screen, hear the sound, type, click, and send files into Downloads/DiShus.
It can't:

- power off, suspend or wake the PC with keys;
- save a file anywhere but Downloads/DiShus, overwrite a file, or make the PC open or run one
  (names with `../`, absolute or `C:\` paths, links or Windows device names become plain names
  in that folder; tested);
- keep access after `dishus revoke` or `dishus kill`.

**A PC you paired** can offer files to the phone. You accept each one; it's saved only in the
phone's Downloads/DiShus with the same name rules, at most 4 GB, and only if 1 GB would stay free.

**A stranger on the network or the internet** can reach the PC's UDP port and start a QUIC
handshake. They can't get any further without a paired key: unknown keys are dropped right
after the handshake, before any DiShus message is read. They can't read or change your traffic
(TLS 1.3 end to end, relays included) or reuse a pairing code (one use, 60 seconds, closed after
three wrong codes). A relay sees which keys talk, when and how much, but not what.

**Another user on the same PC** can't use the DiShus control socket or read its keys. If you ran
`dishus setup-input`, whoever sits at the PC can create virtual keyboards and mice.

**Whoever controls the GitHub releases** could publish a release, and PCs would then show its
notification. A phone still installs only APKs signed with the same key as the installed app,
and PCs never download or replace themselves. Files you download by hand are only covered by
SHA256SUMS from the same release; signed checksums are planned.

**Not audited yet:** nobody outside the project has reviewed DiShus: not the protocol, the PC
side, the app, nor how it uses iroh. File send is beta. How the PC holds up against a flood of
packets hasn't been measured.

## When something goes wrong

Start with `dishus doctor` (checks what's missing) and `dishus status`. Logs: `journalctl --user
-u dishus -e` on Linux, `%LOCALAPPDATA%\dishus\logs` on Windows. Please open an issue with them.

### Keyboard and mouse access

The phone shows the picture but can't type or click. On Linux, DiShus types through a virtual
keyboard and mouse (`/dev/uinput`), which most distros let only root create. Run once:

```sh
dishus setup-input
```

It shows the steps (a udev rule, `uinput` in modules-load.d, a udev reload), asks, then runs them
with `sudo` and checks the result. `dishus setup-input --print` only shows them, to run by hand.
No restart is needed. If it says so, log out and back in.

The rule gives access to whoever sits at the PC. The packages ship it but never turn it on by
themselves: on a PC shared by several people it lets one user type into another's session.

On Windows: the window you're typing into runs as admin, and Windows blocks that.

### No picture: "portal ScreenCast unavailable"

If the log says `portal ScreenCast unavailable`, the desktop portal started without its screen
sharing part. This happens when the portal starts before your desktop's own portal backend. Check:

```sh
busctl --user introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop | grep ScreenCast
```

No output means it's missing. Restart the portal, then connect again:

```sh
systemctl --user restart xdg-desktop-portal
```

### Files from the phone: "the PC could not save the file"

On Linux the DiShus service may write only in `~/Downloads` (and its own folders). If your
Downloads folder has another name, for example a translated one, allow it once:

```sh
systemctl --user edit dishus
```

Add these two lines, save, then `systemctl --user restart dishus`:

```
[Service]
ReadWritePaths=/home/YOU/YourDownloadsFolder
```

### Wrong screen remembered (Linux)

```sh
rm -f ~/.local/state/dishus/portal-restore-token*
dishus setup-capture
```

### Hyprland: a screen-share popup on the PC

Hyprland may show its "pick a screen" popup when the phone connects, with nobody there to click
it. The packages include a helper that answers it for DiShus only. Add to
`~/.config/hypr/xdph.conf` (with your own home path for the tarball, or `/usr/bin/` for the
packages):

```
screencopy {
    allow_token_by_default = true
    custom_picker_binary = /home/YOU/.local/bin/dishus-share-picker
}
```

then `systemctl --user restart xdg-desktop-portal-hyprland`. Already have a custom picker? Put
its path on the first line of `~/.config/dishus/share-picker-fallback`. The helper answers only
while DiShus waits on a phone (20 s at most) and logs to `journalctl -t dishus-share-picker`.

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

## Building from source

**Linux** (Rust 1.89+, GStreamer 1.24+ development files):

```sh
cargo build --release -p dishus-daemon -p dishus-cli
install -Dm755 -t ~/.local/bin/ target/release/dishus-daemon target/release/dishus
mkdir -p ~/.config/systemd/user
sed 's|^ExecStart=.*|ExecStart=%h/.local/bin/dishus-daemon|' packaging/systemd/dishus.service \
  > ~/.config/systemd/user/dishus.service
systemctl --user daemon-reload && systemctl --user enable --now dishus
```

At runtime: GStreamer with its PipeWire plugin, `h264parse`, `opusenc` and one H.264 encoder;
`dishus doctor` checks them. Packages: `packaging/aur/` (Arch) and `packaging/deb/build-deb.sh`.

**Windows** (Rust MSVC, VS Build Tools "Desktop development with C++"):
`packaging\windows\build.ps1` builds the installer into `dist\`.

**Phone** (Android SDK 35, NDK 27, `cargo-ndk`): `./android/build-rust.sh`, then
`cd android && gradle assembleDebug`.

Tests: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`. CI runs them on Linux and Windows, builds the app and the .deb, and
installs the .deb on Ubuntu 24.04. Design notes: [docs/PLAN.md](docs/PLAN.md).

## Credits

- Windows support was built by [yasinlol](https://github.com/yasinlol).
- Built on [iroh](https://github.com/n0-computer/iroh) (connections) and
  [GStreamer](https://gstreamer.freedesktop.org/) (capture and encoding on Linux).
- The app uses the [Geist](https://github.com/vercel/geist-font) font (SIL OFL 1.1) and speaker
  icon paths from Material Icons (Apache 2.0).

## Licence

DiShus is MIT or Apache-2.0, your choice. See [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE). Third-party material and its licences:
[THIRD-PARTY.md](THIRD-PARTY.md).
