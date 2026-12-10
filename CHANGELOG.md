# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- The node log in the panel no longer shows raw colour codes.

## [0.1.0] - 2026-12-10

First public release.

### Added

- `rh-stick` for UZ801-class LTE sticks on their stock Android 4.4: starts `rh-node` on power-up and keeps it
  running (restart with back-off, waits for the owner after exit code 3).
- Control panel on `http://192.168.100.1` behind a password: overview with the route and live traffic; node switch,
  sign-in with a code, limits and log; LTE status, signal, SIM details, mobile data and APNs; hotspot switch, SSID and
  WPA2 password; ADB switch, panel password and reboot.
- Takes over from the vendor's MifiService, which is disabled: hotspot switch, mobile data watchdog, LEDs.
- Firewall rule that drops new connections from the mobile network; DNS for the static node binary.
- `install.ps1` (one command per stick, keeps settings on update), `uninstall.ps1`, `build.ps1`, and a release
  bundle with prebuilt binaries.
