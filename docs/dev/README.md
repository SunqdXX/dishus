# Developer notes

For people working on DiShus itself. Users want the [guide](../GUIDE.md) instead.

- [Building from source](../BUILDING.md)
- [Manual test checklist](TESTING.md): a full pass on a real Linux PC and Android phone, used
  before each release.
- [Testing on Windows in a VM](WINDOWS-TESTING.md): a Windows 11 VM driven from Linux by the
  `scripts/vm-*.sh` scripts.

Automated tests run in CI on every push (`.github/workflows/ci.yml`): Rust tests on Linux and
Windows, the Android build, the .deb package, and a dependency audit.
