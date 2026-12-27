# Third-party material in this repository

DiShus's own code is MIT or Apache-2.0 (see the README). These files come from others, under
their own licences:

| What | Where | Licence | Full text |
|---|---|---|---|
| Geist font (variable, 2024, The Geist Project Authors) | `android/app/src/main/res/font/geist.ttf` | SIL Open Font License 1.1 | [LICENSES/Geist-OFL.txt](LICENSES/Geist-OFL.txt); the Android app also ships it as `assets/licenses/Geist-OFL.txt` |
| Speaker icon paths from Material Icons (Google) | `android/app/src/main/java/org/dishus/app/ui/Icons.kt` | Apache 2.0 | [LICENSE-APACHE](LICENSE-APACHE) |
| Terminal emulator and view from [Termux](https://github.com/termux/termux-app), based on Terminal Emulator for Android; changed: no local process or native code, a session talks to an SSH channel | `android/app/src/main/java/com/termux/` | Apache 2.0 | [LICENSE-APACHE](LICENSE-APACHE); the Android app ships a notice as `assets/licenses/Termux.txt` |
| JetBrains Mono Nerd Font | `android/app/src/main/res/font/nerd_mono.ttf` | SIL Open Font License 1.1 | [LICENSES/JetBrainsMonoNerdFont-OFL.txt](LICENSES/JetBrainsMonoNerdFont-OFL.txt); also in the app's `assets/licenses/` |

The Termux app as a whole is GPLv3; its `terminal-emulator` and `terminal-view` libraries are the
exception, as its LICENSE.md and a Termux member in
[termux-app#4257](https://github.com/termux/termux-app/issues/4257) say. Take no code from other
parts of it.

The app also contains JSch (BSD) and Bouncy Castle (MIT style); their licences are in its
`assets/licenses/`.

Libraries pulled in by Cargo and Gradle carry their own licences; `cargo deny check licenses`
(see `deny.toml`) checks the Rust ones.
