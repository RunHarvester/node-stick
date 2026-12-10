# AGENTS.md

Working rules for this repository, for people and coding agents alike. Read it before the first change. When a rule
here and a habit disagree, the rule wins; when a rule blocks a sensible change, say so in the pull request instead of
working around it.

## What this repository is

An add-on that turns UZ801-class LTE USB sticks (Qualcomm MSM8916, stock Android 4.4.4, kernel 3.10, root ADB) into
RunHarvester nodes. It does not replace the firmware: it adds a static Rust daemon (`rh-stick`), a small dex helper
and the `rh-node` CLI from [node-desktop](https://github.com/RunHarvester/node-desktop), and disables the vendor's
MifiService. Read [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md) first.

## Layout

| Path | What |
| --- | --- |
| `src/main.rs` | startup, panel HTTP server and API routes, sessions, background loop (status, hotspot, watchdog, LEDs) |
| `src/node.rs` | `rh-node` supervisor, sign-in through `login --manual`, limits (`limit_args`) |
| `src/sys.rs` | everything Android: properties, `dumpsys`/`content`/`svc`/`ip` and their parsers, helper calls, LEDs, firewall, DNS |
| `ui/index.html` | the panel, one self-contained file built into the binary with `include_str!` |
| `helper/RhHelper.java` | hotspot and SIM identifiers through hidden Android 4.4 interfaces, by reflection |
| `stick/rh-stick.sh` | restart loop started by the stock boot script |
| `install.ps1`, `uninstall.ps1`, `build.ps1`, `scripts/build-helper.sh` | install over ADB, remove, build |

## Commands

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo zigbuild --release --target armv7-unknown-linux-musleabihf   # the binary for the stick
```

A change that touches the stick (anything in `sys.rs`, the helper, the installers) must be tried on a stick; say in
the pull request which model and firmware build.

## Rules

### The stick

- The target is Android 4.4 with a 3.10 kernel, a 32-bit ARMv7 userland and toolbox (no busybox): no `sed`, `head`,
  `stat` or `setsid` on the stick. Use the Android tools that exist there (`getprop`, `setprop`, `svc`, `content`,
  `dumpsys`, `ip`, `iptables`, `app_process`) or do the work in Rust.
- Keep `rh-stick` small and static (musl, `opt-level = "s"`). No new dependency for something a few lines of std do.
- The helper must stay reflection-only Java 8 compiled to dex format 035 (`d8 --min-api 19`): Android 4.4 runs Dalvik.
- Parse command output in pure functions with host tests (see the tests in `sys.rs`); Android's output formats are
  quoted in the tests.
- Never write outside `/data/rh-stick`, the files listed in docs/HOW-IT-WORKS.md, and the one line in
  `initmifiservice.sh`. The modem partitions (`modem`, `fsc`, `fsg`, `modemst1`, `modemst2`, `persist`, `sec`) and the
  bootloaders are never touched: they hold per-stick IMEI and calibration.
- `uninstall.ps1` must keep bringing the stock behaviour back. A change to what `install.ps1` writes needs the matching
  change there.

### Security and privacy

- Never run anything from the panel through a shell; pass argument lists. Validate every value from the panel before
  it reaches a program (`limit_args`, `set_wifi_config`, `add_apn`).
- Every `/api/` route except `/api/login` needs a session, and every `POST` the `X-RH` header.
- Nothing may accept new connections from the mobile interface (`rmnet+`).
- Never log or show target hosts of proxied connections; only volumes and counts. Never log the panel password,
  tokens, Wi‑Fi passwords or SIM identifiers.
- Keep the panel usable without internet access: no fonts, scripts or images from other hosts.

### Code and docs

- English everywhere. Comments say why, not what. No ticket IDs, personal paths, hosts, e-mails, serial numbers or
  phone identifiers in code, tests or docs.
- Update `docs/HOW-IT-WORKS.md` when behaviour, files on the stick or the panel API change, and `CHANGELOG.md`
  ("Unreleased") for user-visible changes.
- Commits follow Conventional Commits and carry a DCO sign-off (`git commit -s`); see CONTRIBUTING.md.
