# Third-party material in this repository

DiShus's own code is MIT or Apache-2.0 (see the README). These files come from others, under
their own licences:

| What | Where | Licence | Full text |
|---|---|---|---|
| Geist font (variable, 2024, The Geist Project Authors) | `android/app/src/main/res/font/geist.ttf` | SIL Open Font License 1.1 | [LICENSES/Geist-OFL.txt](LICENSES/Geist-OFL.txt); the Android app also ships it as `assets/licenses/Geist-OFL.txt` |
| Speaker icon paths from Material Icons (Google) | `android/app/src/main/java/org/dishus/app/ui/Icons.kt` | Apache 2.0 | [LICENSE-APACHE](LICENSE-APACHE) |

Libraries pulled in by Cargo and Gradle carry their own licences; `cargo deny check licenses`
(see `deny.toml`) checks the Rust ones.
