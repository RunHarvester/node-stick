# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-24

### Changed

- The bundle ships RunHarvester Node 0.1.3.

### Fixed

- The node log in the panel no longer shows raw colour codes.
- Clients that stall or never read their answer no longer block the panel, and it opens port 80 again after a network
  error instead of staying unreachable until a reboot.
- The node starts after a sign-in even when the panel was closed meanwhile, and no longer starts when it is switched
  off at the moment it was being launched.
- Saving limits keeps the schedule and the QUIC switch unless they were changed; the form shows the saved schedule.
- Losing power while a setting is saved no longer risks an empty configuration and a new panel password.
- `uninstall.ps1` stops with the error when adb fails instead of reporting success.

### Security

- The panel answers only private addresses, so a job carried by the node cannot reach it through the stick's own public
  address.
- Changing the panel password signs out every other session.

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
