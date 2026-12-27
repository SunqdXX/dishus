# DiShus security design

DiShus hands a phone full keyboard and mouse control of a PC. A bug here is a remote-code-execution
bug, so the design aims to keep the attack surface reachable by strangers close to zero, and to
make it easy to cut a device off.

## Threat model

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

**Someone who steals the phone** gets, while it's locked, only the encrypted vault (see
[Phone](#phone)); while it's unlocked, control until auto-lock or `dishus revoke` / `dishus kill`.

**Out of scope:**
- A compromised PC user account. It owns the daemon anyway.
- A compromised phone OS while the app is unlocked.
- The physical security of an auto-logged-in PC. Use a lock screen.

## Identities and transport

- Both sides have Ed25519 keys and are addressed by their public key (iroh `EndpointId`). QUIC
  with TLS 1.3 proves possession of the key during the handshake, so the peer ID the daemon sees
  *is* the authenticated identity. No passwords or bearer tokens are sent per connection.
- The PC's secret key: `~/.config/dishus/secret.key`, 32 bytes, `0600`.
- The phone's secret key is generated on the phone and never leaves it. See [Phone](#phone).
- The PC opens no listening TCP socket. It has one UDP socket for QUIC, on a random port unless
  `udp_port` is set. iroh's portmapper may request a UPnP/NAT-PMP mapping for that UDP port.

## Admission: before any application parsing

Admission happens in three layers:

1. **`incoming_filter` (before the QUIC handshake).**
   - Over a relay, iroh tells us the claimed peer ID up front. Unknown IDs are **silently
     ignored** unless the pairing window is open.
   - Direct UDP connections are subject to a per-IP rate limit of 30 handshakes per 60 s. QUIC's
     anti-amplification rule (at most 3x the bytes received before the address is validated)
     prevents reflection attacks. A QUIC Retry is deliberately **not** used: iroh sends its first
     packet over several paths at once, and a Retry token bound to one source address made
     legitimate reconnects fail ("invalid retry token").
2. **`after_handshake` hook (TLS done, no stream accepted yet).**
   - `dishus/session/1`: the peer's TLS-proven ID must be on the allowlist, must not be expired,
     and the daemon must not be in lockdown.
   - `dishus/ssh/1`: the same checks as a session, and `[ssh] enabled` must be true (it is false by
     default). One stream is piped to the PC's own SSH server on `127.0.0.1`, which still asks for
     the PC's login. `dishus kill`, `dishus revoke` and expiry close it.
   - `dishus/pair/1`: allowed only while the pairing window is open.
   - Anything else is closed with error code 0 and an empty reason. An outsider can't tell
     "unknown" from "expired" from "lockdown".
3. **Session handler.** It re-checks the allowlist (closing the race with a concurrent revoke)
   before reading the first frame.

So a stranger never reaches postcard decoding, uinput or the capture stack.

## Pairing

Starting a pairing:
- Pairing happens only when the user runs `dishus pair` at the PC; the window is closed by default.
- The token is 256 bits from the OS CSPRNG. It is valid for 60 s (configurable *down* to 10 s,
  never above 60), and for **one** successful use.
- Three wrong tokens close the window.
- The comparison is constant-time (`subtle::ConstantTimeEq`), and token buffers are zeroized.

The QR / `dishus://pair` link carries:
- The PC's EndpointId, so the phone authenticates the PC by key. A MITM would need the PC's
  secret key.
- The token.
- The PC's name, relay URLs and direct addresses (hints only, not trusted for identity).

What the PC stores:
- The ID the phone **proved during the TLS handshake**, not one claimed inside a message.
- The phone's name, sanitized, ≤ 64 characters.
- The expiry: 180 days by default, configurable 1–180.
- The device limit is 32.

## Expiry, renewal, revocation, panic

- **Expiry.** An expired device gets no session: the gate closes its connection right after the
  TLS handshake. Because its key is still on the list, it is told why (close code `EXPIRED`), so
  the phone can say "re-pair at the PC" instead of retrying forever; a device that is not on the
  list gets code 0 and no reason. Same for lockdown (`LOCKDOWN`). A live session is also checked
  every 15 s and ended at expiry.
- **Renewal** (1–180 days from *now*):
  - from inside an authenticated session (phone → `RenewPairing`, in-app "Renew")
  - or at the PC: `dishus renew <device> [--days N]`
  - An already-expired device can only be renewed at the PC.
- **`dishus revoke`.** Removes the key and immediately ends that device's session with
  `Bye{Revoked}`. All held keys are released.
- **`dishus kill`.** Ends every session, releases all input, and enters **lockdown**. Lockdown is
  persisted to disk and survives daemon restarts and reboots until `dishus unlock`.
  - While locked down, every session *and* pairing connection is refused.
  - If the daemon is unresponsive, `kill` falls back to stopping the systemd unit.
- Desktop notifications announce pairing, connect, disconnect, revoke and kill.

## Protocol hardening

- **Size caps before allocation.** Each frame has a u32 length prefix, and the cap is checked
  before the buffer is allocated: 64 KiB control, 8 MiB per video frame, 512 bytes during pairing,
  256 KiB on the local IPC socket.
- **Strict decoding.** postcard rejects trailing bytes. Every message then runs `validate()`:
  - names: length and charset
  - keycodes: allow-list 1..=248, minus KEY_POWER, KEY_SLEEP, KEY_WAKEUP, KEY_SUSPEND
  - mouse deltas ≤ 4096, scroll ≤ 2400
  - stream parameters within range, renew days 1–180
- An invalid message ends the session; it is not ignored.
- **Timeouts.**
  - Hello within 10 s.
  - 5 s of silence (the phone pings every 1 s) ends the session **and releases every held key and
    button**. Released input is tracked per key, so nothing stays stuck.
  - Pairing exchange timeouts.
- **One session at a time.** A newer authenticated session replaces the older one.
- **No `unsafe`** (`unsafe_code = "deny"` workspace-wide). There is one exception: the
  Android-only JNI bootstrap in `crates/dishus-core/src/android.rs`. It hands the JavaVM and the
  Application context to iroh's DNS and network-interface code, and is unavoidable raw-pointer
  FFI. Secrets are zeroized (`zeroize`).
  Tokens are redacted in `Debug` output, and no secret is ever logged.

## Received files

A file's name comes from the other side and is only a wish. Both the PC and the phone clean it
with the same code (`dishus-proto/src/filename.rs`; the phone calls it through the core), so the
result is one plain name directly inside Downloads/DiShus: no `/` or `\`, no `..`, no absolute
or `C:` / `\\server` paths, no `:` streams, no leading dots (hidden files), no control,
direction-override, zero-width or look-alike-slash characters, no Windows device names, at most
200 bytes. Tested with a table of attack names, 50,000 random hostile names, real files on disk
and the full protocol over QUIC. On the PC the data goes to a new `.part` file created with
`O_EXCL` (an existing file or link there makes it pick another name) and is moved into place
with a no-replace rename, so links in the folder are never written through and nothing is
overwritten. Sizes are checked as 64-bit numbers before anything is written, on both sides; a
sender that sends more than it announced is cut off and the partial file deleted.

## Local attack surface

- **Control socket.** `$XDG_RUNTIME_DIR/dishus/control.sock`, mode `0600`. It also checks the
  peer's uid (SO_PEERCRED) and refuses other users.
- **Files.** Everything is written atomically with `0600` under `0700` directories. On read, files
  that are group/other-accessible or owned by someone else are refused.
- **Capture worker.** Capture and encoding (GStreamer, the GPU driver, the portal) run in a child
  process that exists only during a session and is killed with it. A media-stack crash cannot take
  down the process that owns uinput and the network endpoint.
- **systemd hardening** (`packaging/systemd/dishus.service`):
  - `NoNewPrivileges`, empty `CapabilityBoundingSet`
  - `ProtectSystem=strict`, `ProtectHome=read-only` with only the dishus dirs and `~/Downloads`
    (files from the phone) writable
  - kernel, clock and hostname protection
  - `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`, `RestrictNamespaces`,
    `RestrictRealtime`, `RestrictSUIDSGID`
  - `SystemCallFilter=@system-service`, `LockPersonality`
  - Not set, deliberately:
    - `PrivateDevices`: it would hide `/dev/uinput` and the GPU.
    - `MemoryDenyWriteExecute`: the NVIDIA/CUDA user-space driver JIT-compiles and needs W+X pages.
    - `PrivateTmp`: it hides the X11 session's auth cookie, which some display managers keep in
      `/tmp`.
- **uinput access.** Only the logged-in seat user gets it, through the optional udev `uaccess`
  rule; it is not world-writable.

## Phone

- **Vault.** The app password goes through Argon2id (64 MiB, t = 3, p = 1; the floor is 19 MiB,
  t = 2), then XChaCha20-Poly1305 with the parameter header as AAD.
  - It contains the phone's secret key and the paired PCs (ID, name, relays, addresses, expiry).
  - Passwords must be ≥ 8 characters.
- **Keystore wrap.** The sealed vault is encrypted again with an Android Keystore AES-256-GCM key
  (StrongBox-backed when the device has it). Copying `vault.bin` off the device is useless without
  the device's Keystore *and* the password.
- **Biometric unlock (optional).** The password is stored encrypted under a separate Keystore key
  that requires `BIOMETRIC_STRONG` authentication per use and is invalidated when enrolments change.
- **Auto-lock.**
  - The app re-locks after N minutes in the background (default 5; 0 = immediately). Locking drops
    the unlocked keys from the Rust core. Android stops timers while the phone sleeps, so the time
    away is checked again when the app comes back.
  - The session is closed as soon as the app goes to the background.
- **Screen and storage protection.**
  - `FLAG_SECURE`: no screenshots, screen recording or recents thumbnail. This is on by default.
    *Settings → Allow screenshots* turns it off for the unlocked screens, e.g. to screenshot the
    PC for someone. The lock screen is always protected.
  - `allowBackup=false` plus data-extraction rules excluding everything.
  - Storage in `noBackupFilesDir`, no cleartext traffic.
- **Permissions:** INTERNET, ACCESS_NETWORK_STATE (to follow Wi-Fi/mobile switches), CAMERA (QR
  scan, asked when used), USE_BIOMETRIC, VIBRATE, REQUEST_INSTALL_PACKAGES (hands a verified update
  to Android's installer; the user still taps Install). Nothing else.

## Supply chain

- CI runs `cargo audit` and `cargo deny check` (advisories, licences, sources, bans).
- Three advisories are ignored, each with its reason in `deny.toml`. All three say "unmaintained",
  none is a known vulnerability: `paste` and `basic-toml` run only at build time, `chrono` is
  Windows only and its date code isn't used.
- The lockfile is committed.

## Updates

- **One request, no telemetry.** The app (on start) and the PC daemon each send at most one GET a
  day to `https://api.github.com/repos/SunqdXX/dishus/releases`, plus one each time `dishus
  doctor` runs. The only identifying data is the User-Agent `DiShus/<version>`; GitHub also sees
  the IP address. Off: app Settings → Updates, or `[updates] check = false` on the PC (if
  config.toml can't be read, doctor doesn't ask either).
- **Choice** (`crates/dishus-proto/src/update.rs`, shared by PC and app): highest version, compared
  part by part (`1.69` > `1.31` > `0.69`); pre-releases only with beta updates on; a release must
  have SHA256SUMS and the file for that platform.
- **Phone.** Downloads only on tap, at most 100 MB and exactly the size the release lists. The APK
  must match SHA256SUMS, be `org.dishus.app`, have a higher versionCode and the installed app's
  signing certificate; then Android asks the user and checks the signature again.
- **PC.** Notifies only, once per new version. Nothing is downloaded or replaced.
- **Limits.** SHA256SUMS comes from the same release, so it catches broken or swapped downloads,
  not a release published by someone who controls the GitHub account. The phone's signing-key
  check covers that case; files downloaded by hand aren't covered. Planned: an offline-key
  signature in `SHA256SUMS.sig`; older builds ignore unknown files, so adding it breaks nothing.
- **Test address.** Only debug PC builds read `DISHUS_UPDATE_URL`; only APKs built with
  `-Pdishus.updateUrl` use another address (and only those allow cleartext).

## Known weaknesses / not done

- **Relay metadata.** Relay operators see which keys talk to which, when, and how much. Self-host
  a relay, or set `disable_relays`, if that matters.
- **Unlocked phone.** Anyone holding an unlocked, connected phone can control the PC until
  auto-lock or revoke. That is inherent to the product.
- **SSH is a shell.** If you turn it on, a paired phone that has the PC's login (typed, or saved with
  "Remember on this phone") gets a shell as that user: it can do what that account can, which the
  file and input limits above don't cover. What it left running in the background outlives
  `dishus kill`. A saved login is encrypted with the Keystore key that also wraps the vault, but
  unlike the vault it is not tied to the app password: whoever gets past the app's lock screen can
  open the session. For an address you type, the first connection trusts the key you confirm.
- **Seat-wide input.** Input goes to the whole seat via uinput, not to one application.
- **Unsigned checksums.** Releases are not signed beyond the APK's own signature; see Updates.
- **No external audit.** Nobody outside the project has reviewed the protocol, the PC side, the
  app (vault, Keystore, biometric unlock) or how DiShus uses iroh. File send is beta. How the PC
  holds up against a flood of packets hasn't been measured.

## Reporting

Please report vulnerabilities privately (GitHub security advisory on the repository) rather than
in a public issue.
