# Building and installing

## Install from a release

Download `node-stick-<version>.zip` from [Releases](https://github.com/RunHarvester/node-stick/releases), check it
against `SHA256SUMS.txt`, unpack it, and run `install.ps1` from the unpacked folder (see the README). The bundle holds
the three binaries in `bin/`, so no toolchain is needed.

You need PowerShell 7 (Windows, Linux or macOS) and `adb` from Android
[platform-tools](https://developer.android.com/tools/releases/platform-tools) on `PATH`. On Windows the stick needs its
ADB driver; Windows usually installs it on its own when the stick shows up as "Android".

## Build from source

| Tool | For |
| --- | --- |
| Rust stable with the `armv7-unknown-linux-musleabihf` target | `rh-stick` |
| [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) and [Zig](https://ziglang.org) on `PATH` | linking the static ARM binaries |
| a JDK (8 or newer, `JAVA_HOME` or `javac` on `PATH`) | compiling the helper |
| Android SDK build-tools (`ANDROID_HOME`) | `d8`, which turns the helper into a dex |
| a [node-desktop](https://github.com/RunHarvester/node-desktop) checkout next to this one | `rh-node` for ARMv7 |

```sh
rustup target add armv7-unknown-linux-musleabihf
cargo install cargo-zigbuild --locked        # or: pip install cargo-zigbuild ziglang
```

Build `rh-node` once in `node-desktop` (it is the minimal static build, without the OS keychain):

```sh
cd ../node-desktop
cargo zigbuild --profile min-size -p rh-node --no-default-features --target armv7-unknown-linux-musleabihf
```

On Windows `scripts/build-cli-targets.ps1 -Targets armv7-unknown-linux-musleabihf` in node-desktop does the same
and names the file `rh-node-<version>-linux-armv7hf-cli`.

Then, in this repository:

```powershell
./build.ps1                         # rh-stick, rh-helper.jar, and dist/rh-node-* from ../node-desktop
./build.ps1 -RhNode path/to/rh-node # or point at an rh-node you built elsewhere
```

On Linux and macOS without PowerShell:

```sh
cargo zigbuild --release --target armv7-unknown-linux-musleabihf
scripts/build-helper.sh
mkdir -p dist && cp ../node-desktop/target/armv7-unknown-linux-musleabihf/min-size/rh-node dist/rh-node-armv7hf-linux-armv7hf-cli
```

`install.ps1` takes the files from `bin/` (a release bundle) or from the build outputs above.

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The parsers for Android's command output (`dumpsys`, `content`, `ip`, `/proc/net/dev`) and the checks on panel input
have host tests. Everything that talks to Android needs a stick.

## Trying a change on a stick

`./install.ps1` again updates the stick in place and keeps its panel password, sign-in and settings. To look around:

```sh
adb shell cat /data/rh-stick/rh-stick.log                 # rh-stick; rh-node output is in the panel's Node log
adb shell 'CLASSPATH=/system/framework/rh-helper.jar app_process /system/bin RhHelper state'
adb shell 'RH_NODE_DATA_DIR=/data/rh-stick/node RH_NODE_SECRET_STORE=file /data/rh-stick/bin/rh-node status'
```

## Back up a stick

Before the first install on a new kind of stick, take a full image of its eMMC. With root ADB it can be read in
pieces and checked on both sides:

```sh
adb shell cat /sys/block/mmcblk0/size                     # sectors of 512 bytes
adb shell "dd if=/dev/block/mmcblk0 of=/data/local/tmp/part.bin bs=1048576 skip=0 count=64"
adb shell md5 /data/local/tmp/part.bin
adb pull /data/local/tmp/part.bin part_0000.bin           # compare its MD5, then continue with skip=64, 128, ...
```

`/data` has room for one piece at a time; delete it before the next. Join the pieces in order to get the image.
Keep at least the partitions `modem`, `fsc`, `fsg`, `modemst1`, `modemst2`, `persist` and `sec`: they hold the
modem's IMEI and calibration, which are unique to each stick.

## Recovery

`uninstall.ps1` brings back the stock behaviour as long as ADB works. If the stick no longer boots, the MSM8916 can
always be reached in Qualcomm's emergency download mode (EDL, USB `05C6:9008`), where a full image can be written back
with a tool such as [bkerler/edl](https://github.com/bkerler/edl). On the UZ801 v3.0, which has no labelled EDL pad,
EDL is entered by shorting one of the two middle USB data contacts (D+ or D−, where the plug is soldered to the
board) to the metal shell of the plug while plugging the stick in. Never touch the outer contacts: they are +5 V and
ground.
