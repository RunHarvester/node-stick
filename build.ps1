#Requires -Version 7
<#
Builds everything install.ps1 needs:

  target/armv7-unknown-linux-musleabihf/release/rh-stick   the panel daemon (cargo-zigbuild and Zig)
  helper/rh-helper.jar                                    the framework helper (JDK and Android build-tools d8)
  dist/rh-node-<version>-linux-armv7hf-cli                the node, unless -RhNode points at one already built

Tools are found on PATH, JAVA_HOME and ANDROID_HOME (or ANDROID_SDK_ROOT); see docs/BUILDING.md.
#>
param(
    # A ready rh-node for ARMv7 (from node-desktop: scripts/build-cli-targets.ps1 -Targets armv7-unknown-linux-musleabihf).
    [string]$RhNode = '',
    # A node-desktop checkout to take the newest ARMv7 rh-node from when -RhNode is not given.
    [string]$NodeDesktop = (Join-Path $PSScriptRoot '..\node-desktop')
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

if (-not (Get-Command zig -ErrorAction SilentlyContinue)) { throw 'zig is not on PATH (needed by cargo-zigbuild)' }
cargo zigbuild --release --target armv7-unknown-linux-musleabihf
if ($LASTEXITCODE) { throw 'cargo zigbuild failed' }

$javac = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin/javac' } else { 'javac' }
$sdk = $env:ANDROID_HOME ?? $env:ANDROID_SDK_ROOT
if (-not $sdk) { throw 'Set ANDROID_HOME to an Android SDK with build-tools (for d8)' }
$buildTools = Get-ChildItem (Join-Path $sdk 'build-tools') -Directory | Sort-Object { [version]($_.Name -replace '-.*') } |
    Select-Object -Last 1
$d8 = Join-Path $buildTools.FullName ($IsWindows ? 'd8.bat' : 'd8')

Remove-Item helper/out, helper/rh-helper.jar -Recurse -ErrorAction SilentlyContinue
& $javac -Xlint:-options --release 8 -d helper/out helper/RhHelper.java
if ($LASTEXITCODE) { throw 'javac failed' }
# min-api 19: Android 4.4 runs Dalvik and needs dex format 035.
& $d8 --min-api 19 --output helper/rh-helper.jar helper/out/RhHelper.class
if ($LASTEXITCODE) { throw 'd8 failed' }

if (-not $RhNode) {
    $RhNode = Get-ChildItem (Join-Path $NodeDesktop 'target/packaging') -Filter 'rh-node-*-linux-armv7hf-cli' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
}
if (-not $RhNode -or -not (Test-Path $RhNode)) { throw 'No ARMv7 rh-node: pass -RhNode or build it in node-desktop (see docs/BUILDING.md)' }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item $RhNode dist/ -Force
"Built rh-stick and rh-helper.jar; rh-node: $(Split-Path $RhNode -Leaf)"
