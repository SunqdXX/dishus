# Troubleshooting

Start with `dishus doctor` (checks what's missing) and `dishus status`. Logs: `journalctl --user
-u dishus -e` on Linux, `%LOCALAPPDATA%\dishus\logs` on Windows. Please open an issue with them.

## Keyboard and mouse access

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

## No picture: "portal ScreenCast unavailable"

If the log says `portal ScreenCast unavailable`, the desktop portal started without its screen
sharing part. This happens when the portal starts before your desktop's own portal backend. Check:

```sh
busctl --user introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop | grep ScreenCast
```

No output means it's missing. Restart the portal, then connect again:

```sh
systemctl --user restart xdg-desktop-portal
```

## Files from the phone: "the PC could not save the file"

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

## Wrong screen remembered (Linux)

```sh
rm -f ~/.local/state/dishus/portal-restore-token*
dishus setup-capture
```

## The phone shows only one of my monitors (Linux)

The screen-capture permission covers the monitors picked when it was given. Add the others at
the PC, without pairing again:

```sh
dishus setup-capture
```

GNOME and KDE show one dialog: select every monitor. Hyprland shares one monitor per request,
so it shows its picker once for each monitor not shared yet: pick a different one each time.
The phone's monitor list updates the next time it connects.

## Hyprland: a screen-share popup on the PC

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
