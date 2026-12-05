<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo.svg">
    <img src="docs/media/logo-dark.svg" alt="DiShus logo: a D sending a signal, on a monitor" width="96">
  </picture>
</p>

<h1 align="center">DiShus</h1>

<p align="center">Use your PC from your Android phone, from anywhere.</p>

The phone shows the PC's screen and plays its sound. The top half is a touchpad, the bottom half
a full PC keyboard. It connects straight to your own PC, without an account, a server of ours or
port forwarding. Free and open source.

<!-- MEDIA (owner supplies): docs/media/hero.gif. The phone typing a command into the PC's
     terminal and the touchpad moving the pointer. GIF under 8 MB, about 800 px wide. -->

<!-- MEDIA (owner supplies): app screenshots in docs/media/, without personal PC names or IDs:
     screen-home.png (PC list), screen-remote.png (picture + keyboard),
     screen-sheet.png (quick settings), screen-file-offer.png (file from the PC).
     Side by side, each about 250 px wide. -->

## Features

- Picture, keyboard and touchpad mouse, on Wi-Fi or mobile data, and across a switch between them.
- The PC's sound on the phone, off until you turn it on.
- Files both ways (beta), saved into Downloads/DiShus on the other side.
- Screenshots and recordings of the PC screen on the phone.
- Several monitors: switch between them from the phone; the pointer stays on the one you see.
- Update notifications. DiShus makes no other requests and has no telemetry: once a day it reads
  GitHub's release list, sending only its version. You can turn that off.

## Install

Download the files from the [releases page](https://github.com/SunqdXX/dishus/releases). Each
release has a `SHA256SUMS` file.

**Linux** (glibc 2.39+: Arch, Ubuntu 24.04+, Debian 13+, Fedora 40+). With the .deb:

```sh
sudo apt install ./dishus_*_amd64.deb && systemctl --user enable --now dishus
dishus setup-input   # lets the phone type and click
dishus pair          # shows a QR code
```

Any other distro: unpack `dishus-*-linux-x86_64.tar.gz`, run `./install.sh`, then the same two
commands. On Wayland, `dishus pair` first asks which screen to share: pick the whole screen and
let it remember.

**Windows:** run `DiShus-<version>-windows-x86_64.exe` (no admin rights needed). It isn't signed,
so click More info, then Run anyway, and allow it at the firewall prompt. It shows a QR code.

**Phone** (Android 9+): install `DiShus-<version>.apk`, choose an app password (it can't be
recovered), tap Scan QR and scan the PC's code.

<!-- MEDIA (owner supplies): docs/media/pairing.gif. Scanning the PC's QR code and the PC
     appearing in the app. Blur or crop the QR code: it holds the PC's IP addresses. -->

Never share the QR code or the `dishus://pair` link: whoever uses it first within 60 seconds
controls your PC until you run `dishus revoke`.

## Limits

DiShus runs inside your logged-in session, so it can't show a login screen or work before you
log in. There is no iPhone app (Apple charges $99 a year to install apps) and no Mac version. On
Windows it can't see or use the lock screen, Ctrl+Alt+Del or admin (UAC) prompts, and it shows no
picture on graphics without a video processor.

We test on a Linux PC with Hyprland (and the picture on X11), a Windows PC and a Samsung Galaxy
Z Fold7. Friends report KDE Plasma, Intel graphics and CPU-only encoding working. GNOME, AMD graphics and other phone brands are
untested; files have been tested on one phone and not yet on Windows. Nobody outside the project
has audited the code.

## More

- [Using DiShus](docs/GUIDE.md): gestures, files, recording, pairing expiry, updates, settings,
  uninstalling, and what is tested where
- [Troubleshooting](docs/TROUBLESHOOTING.md)
- [Security](docs/SECURITY.md): threat model and design
- [Building from source](docs/BUILDING.md)

Windows support was built by [yasinlol](https://github.com/yasinlol). DiShus is built on
[iroh](https://github.com/n0-computer/iroh) and [GStreamer](https://gstreamer.freedesktop.org/).
It is MIT or Apache-2.0, your choice ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE));
third-party material is listed in [THIRD-PARTY.md](THIRD-PARTY.md).
