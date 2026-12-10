# RunHarvester Node for LTE sticks

Turns a cheap 4G/LTE USB stick (the "UZ801" / "4G UFI" family, Qualcomm MSM8916) into a
[RunHarvester](https://runharvester.com) node that shares the stick's own mobile connection. Plug the stick into any
USB power source: the node starts by itself, and a control panel replaces the stick's stock web page.

It is an add-on for the stick's **stock Android 4.4 firmware**, installed over USB with one command. Nothing is
reflashed: the bootloaders, the modem firmware and the radio calibration stay as the factory left them, which is what
keeps LTE working (see [why not OpenStick](docs/HOW-IT-WORKS.md#why-stock-android-and-not-openstick-or-postmarketos)).

## What you get

- **The node starts on power-up** and is restarted if it ever stops. It is the same `rh-node` as on Linux servers
  ([node-desktop](https://github.com/RunHarvester/node-desktop)), with its limits and schedule. It sits in a writable
  place, so it can update itself once ARMv7 builds are part of the release manifest.
- **A control panel** at `http://192.168.100.1`, over USB or the stick's Wi‑Fi, behind a password:
  - **Overview**: the route, live mobile traffic, LTE and today's node traffic.
  - **Node**: on/off, sign in with a code (no browser on the stick needed), speed, daily and monthly caps, schedule,
    QUIC, the node log.
  - **LTE**: operator, network type, RSRP/RSRQ/SINR, SIM (IMSI, ICCID, number), mobile data on/off, APNs.
  - **Wi‑Fi**: hotspot on/off, SSID and WPA2 password.
  - **Device**: ADB on/off, panel password, reboot, memory, temperature.
- **LEDs that mean something**: green while mobile data is up, blue while the hotspot is on, red without a SIM or a
  network.
- **A safer stick**: the vendor's panel service is switched off. It had no password, exposed the Wi‑Fi password to the
  local network and fetched vendor updates. New connections from the mobile network to the stick are dropped.

## Supported hardware

| Stick | Firmware | Status |
| --- | --- | --- |
| UZ801 v3.0 (board `FY_UZ801_V3.0`), MSM8916, 512 MB RAM, 4 GB eMMC | stock Android 4.4.4, build `V2.3.15`, root ADB | tested |
| Other MSM8916 "4G UFI" sticks with stock Android and `com.mifiservice.hello` | similar | should work; `install.ps1` checks and warns |

The stick must answer `adb shell id` with `uid=0` (root ADB). Most of these sticks ship that way.

## Install

On Windows with PowerShell 7 and [platform-tools](https://developer.android.com/tools/releases/platform-tools)
(`adb`) on `PATH`, with the stick plugged in:

```powershell
.\build.ps1        # once; needs the toolchain from docs/BUILDING.md
.\install.ps1      # -Wifi off: hotspot off from the start; -Password: choose the panel password; -Serial: pick a stick
```

`install.ps1` checks the stick, keeps the stock boot script (on the stick and in `backups/<serial>/`), installs, and
reboots the stick. It prints the panel password and also saves it in `backups/<serial>/panel-password.txt`.
Running it again updates the stick and keeps its password and settings.

Then open `http://192.168.100.1`, sign in to the panel, and press **Node → Sign in**: open the link on any device,
approve, paste the code. The stick appears among your nodes on RunHarvester.

**Back up first.** Before the first install on a new kind of stick, take a full image of its eMMC
([BUILDING.md](docs/BUILDING.md#back-up-a-stick)).

To remove everything and bring the stock behaviour back:

```powershell
.\uninstall.ps1    # -KeepData keeps the sign-in and settings for a later install
```

## How it works

```text
init ─► initmifiservice.sh (stock, root) ─► rh-stick.sh ─► rh-stick ─┬─► rh-node run   (outbound tunnel to RunHarvester)
                                                                     ├─► panel on :80
                                                                     └─► hotspot, data watchdog, LEDs, DNS, firewall
```

`rh-stick` is a small static Rust binary; Android framework calls that the shell cannot make (the hotspot, SIM
identifiers) go through a 2 KB dex helper run with `app_process`. Details, the panel API and the security model:
[docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md).

## Repository

| Path | What |
| --- | --- |
| `src/` | `rh-stick`: panel server and API (`main.rs`), `rh-node` supervisor and sign-in (`node.rs`), the stick (`sys.rs`) |
| `ui/index.html` | the panel, one file built into the binary |
| `helper/RhHelper.java` | framework helper: hotspot and SIM identifiers through hidden Android 4.4 interfaces |
| `stick/rh-stick.sh` | restart loop started at boot |
| `build.ps1`, `install.ps1`, `uninstall.ps1` | build, install over ADB, remove |
| `docs/` | [HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md), [BUILDING.md](docs/BUILDING.md) |

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE) and [NOTICE](NOTICE). The RunHarvester name and logo are trademarks and are
not covered by the license, see [TRADEMARKS.md](TRADEMARKS.md).
