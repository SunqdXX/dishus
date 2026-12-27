<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo.svg">
    <img src="docs/media/logo-dark.svg" alt="DiShus logo: a D sending a signal, on a monitor" width="96">
  </picture>
</p>

<h1 align="center">DiShus</h1>

<p align="center"><b>Your Android phone as a screen and full keyboard for your PC, from anywhere.</b></p>

<p align="center">Linux and Windows. Peer-to-peer and encrypted end to end: no account, no server of
ours, and only phones you paired get in (<a href="#security">security</a>).</p>

<p align="center"><img src="docs/media/hero.gif" alt="DiShus: your PC, in your pocket" width="600"></p>

## Install

Download from the [releases page](https://github.com/SunqdXX/dishus/releases). Each release has a
`SHA256SUMS` file.

**Linux** (Ubuntu 24.04+, Debian 13+, Fedora 40+, Arch, or any distro with glibc 2.39+):

```sh
sudo apt install ./dishus_*_amd64.deb && systemctl --user enable --now dishus
dishus setup-input   # lets the phone type and click
dishus pair          # shows a QR code
```

Not on Debian or Ubuntu: unpack `dishus-*-linux-x86_64.tar.gz` and run `./install.sh`, then the
same two commands. On Wayland, `dishus pair` first asks which screen to share: pick the whole
screen (every monitor you want on the phone) and let it remember.

**Windows:** run `DiShus-<version>-windows-x86_64.exe`. No admin rights needed. It isn't signed
yet, so click More info, then Run anyway, and allow it at the firewall prompt. It shows a QR code.

**Android** (9 or newer): install `DiShus-<version>.apk`, choose an app password, tap Scan QR and
scan the PC's code.

Never share that QR code or the `dishus://pair` link: whoever uses it first within 60 seconds
gets control of your PC until you run `dishus revoke`.

## How it works

The phone connects straight to your own PC over an encrypted QUIC connection
([iroh](https://github.com/n0-computer/iroh)), on Wi-Fi or mobile data, without port forwarding.
There is no account and no DiShus server, so nothing about you is stored in a cloud. When no
direct path can be found, the traffic goes through a relay that can't read it. The PC only
accepts phones you paired, and `dishus revoke` cuts one off at any time.

## What it does

- **Screen and input:** the top of the phone is a touchpad, the bottom a full PC
  keyboard with Ctrl, Alt, Super and the function keys. Turn the phone sideways for a
  full-screen picture.
- **Several monitors:** switch between them from the phone. The pointer stays on the one you see.
- **Sound:** the PC's sound on the phone, off until you turn it on.
- **Files (beta):** both ways, saved into Downloads/DiShus. On by default on the PC; one line in
  the settings turns it off.
- **Screenshots and recordings** of the PC screen, saved on the phone.
- **SSH terminal:** a terminal on the PC from the phone, through DiShus (no IP needed, works
  away from home) or to an address you type, and a split view with the PC's screen. Needs an SSH
  server on the PC and the PC's login. Tested on a real Windows PC and a Xiaomi Redmi (Android 14).
  See the [SSH terminal](docs/GUIDE.md#ssh-terminal) notes.
- **Update notifications:** once a day DiShus reads GitHub's release list, sending only its
  version. No telemetry, and you can turn it off.

Details and settings: [Using DiShus](docs/GUIDE.md).

## Limits

- DiShus runs inside your logged-in session, so it can't show a login screen or start before you
  log in.
- Android only: no iPhone app, and no Mac version of the PC side.
- On Windows it can't reach the lock screen, Ctrl+Alt+Del or admin (UAC) prompts, and it shows
  no picture on graphics without a video processor (some virtual machines).
- Tested by us: Linux with Hyprland, the picture on X11, a Windows PC, Samsung Galaxy phones.
  SSH mode: a real Windows PC and a Xiaomi Redmi (Android 14).
  Reported working by others: KDE Plasma, Intel graphics, CPU-only encoding. Not tried yet:
  GNOME, AMD graphics, other phone brands, two monitors on Windows, files on Windows.

If something doesn't work: [Troubleshooting](docs/TROUBLESHOOTING.md).

## Security

A paired phone can do what you can do at the PC, and no more: it can't power the PC off, save
files outside Downloads/DiShus, or keep access after `dishus revoke`. Strangers can reach the
PC's port but are dropped right after the handshake, before any DiShus message is read. Traffic
is encrypted end to end, relays included, and the phone keeps its keys in an encrypted vault.
Nobody outside the project has audited the code yet.

The SSH terminal is the exception to "no more than you can": with the PC's login, the phone gets a
shell, which can do anything that account can. It is off unless the PC runs an SSH server.

The full threat model and design: [Security](docs/SECURITY.md). Please report vulnerabilities
privately through a GitHub security advisory.

## Contributing and license

Bug reports and pull requests are welcome. [Building from source](docs/BUILDING.md) explains the
setup; notes for developers are in [docs/dev](docs/dev/README.md).

Windows support was built by [yasinlol](https://github.com/yasinlol). Much of the code was
written with Claude (Anthropic's AI) and tested on real devices. DiShus is built on
[iroh](https://github.com/n0-computer/iroh) and [GStreamer](https://gstreamer.freedesktop.org/).

MIT or Apache-2.0, your choice ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
Third-party material is listed in [THIRD-PARTY.md](THIRD-PARTY.md).
