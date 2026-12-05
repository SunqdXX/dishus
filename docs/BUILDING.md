# Building from source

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
installs the .deb on Ubuntu 24.04.
