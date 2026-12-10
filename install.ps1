#Requires -Version 7
<#
Installs RunHarvester Node for LTE sticks on a UZ801-class stick running its stock Android 4.4 (root ADB, the stock
MifiService panel). One command per stick, from a release bundle or a built checkout:

    ./install.ps1                      # install and reboot the stick
    ./install.ps1 -Wifi off            # hotspot off from the first boot
    ./install.ps1 -Password 'secret'   # choose the panel password instead of a generated one
    ./install.ps1 -Serial <serial>     # pick a stick when several are connected

Before anything is written, the stick's stock boot script is saved on the stick and in backups/<serial>/;
uninstall.ps1 puts the stock behaviour back. Running it again updates a stick and keeps its password and settings.
#>
param(
    [ValidateSet('on', 'off')] [string]$Wifi = 'on',
    [string]$Password = '',
    [string]$Serial = ''
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$adbArgs = if ($Serial) { @('-s', $Serial) } else { @() }
$adb = (Get-Command adb -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if (-not $adb) { throw 'adb is not on PATH (Android platform-tools)' }
function Invoke-Adb { $out = & $adb @adbArgs @args 2>&1; if ($LASTEXITCODE) { throw "adb $args failed: $out" }; $out }
function Sh([string]$cmd) { ((Invoke-Adb shell $cmd) -join "`n").Replace("`r", "").Trim() }

# ---- artifacts: bin/ of a release bundle, or the outputs of build.ps1 ----
function Find-Artifact([string[]]$candidates) {
    foreach ($pattern in $candidates) {
        $found = Get-ChildItem (Join-Path $root $pattern) -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
        if ($found) { return $found.FullName }
    }
    throw "Missing $($candidates -join ' or '): download a release bundle or run build.ps1 first."
}
$stick = Find-Artifact 'bin/rh-stick', 'target/armv7-unknown-linux-musleabihf/release/rh-stick'
$helper = Find-Artifact 'bin/rh-helper.jar', 'helper/rh-helper.jar'
$node = Find-Artifact 'bin/rh-node', 'dist/rh-node-*-linux-armv7hf-cli'

# ---- the stick ----
Invoke-Adb wait-for-device | Out-Null
$id = Sh 'id'
if ($id -notmatch 'uid=0') { throw "adb is not root on this stick: $id" }
$model = Sh 'getprop ro.product.model'
$serialNo = (Sh 'getprop ro.serialno').Trim()
if ($model -notmatch 'UZ801') { Write-Warning "Model is '$model', not UZ801; continuing." }
if ((Sh 'pm path com.mifiservice.hello') -notmatch 'package:' -and (Sh 'ls /system/xbin/rh-stick 2>/dev/null') -eq '') {
    throw 'The stock MifiService is missing: this is not the firmware this installer knows.'
}
"Stick $serialNo ($model), firmware $(Sh 'getprop ro.build.display.id')"

$backup = Join-Path $root "backups\$serialNo"
New-Item -ItemType Directory -Force $backup | Out-Null
Sh 'mount -o remount,rw /system' | Out-Null
if ((Sh 'ls /system/bin/initmifiservice.sh.orig 2>/dev/null').Trim() -eq '') {
    Sh 'cp /system/bin/initmifiservice.sh /system/bin/initmifiservice.sh.orig' | Out-Null
}
Invoke-Adb pull /system/bin/initmifiservice.sh.orig (Join-Path $backup 'initmifiservice.sh.orig') | Out-Null

# ---- files ----
Invoke-Adb push $stick /system/xbin/rh-stick | Out-Null
Invoke-Adb push $helper /system/framework/rh-helper.jar | Out-Null
Invoke-Adb push (Join-Path $root 'stick\rh-stick.sh') /system/etc/rh-stick.sh | Out-Null
Sh 'mkdir -p /data/rh-stick/bin /data/rh-stick/node; chmod 700 /data/rh-stick' | Out-Null
Invoke-Adb push $node /data/rh-stick/bin/rh-node | Out-Null
Sh 'chmod 755 /system/xbin/rh-stick /system/etc/rh-stick.sh /data/rh-stick/bin/rh-node; chmod 644 /system/framework/rh-helper.jar' | Out-Null
Sh 'rm -f /system/etc/resolv.conf; ln -s /data/rh-stick/resolv.conf /system/etc/resolv.conf' | Out-Null

# Start on boot: one line appended to the stock boot script (it runs as root once boot completes).
$hook = '/system/bin/sh /system/etc/rh-stick.sh &'
if ((Sh 'cat /system/bin/initmifiservice.sh') -notmatch [regex]::Escape($hook)) {
    Sh "echo '$hook' >> /system/bin/initmifiservice.sh" | Out-Null
}
Sh 'sync; mount -o remount,ro /system' | Out-Null

# ---- settings ----
$upgrade = (Sh 'ls /data/rh-stick/config.json 2>/dev/null') -ne '' -and -not $Password -and -not $PSBoundParameters.ContainsKey('Wifi')
if ($upgrade) {
    # A reinstall keeps the panel password and switches already on the stick.
    $Password = (Get-Content (Join-Path $backup 'panel-password.txt') -ErrorAction SilentlyContinue) ?? '(unchanged)'
} else {
    if (-not $Password) { $Password = -join ((1..10) | ForEach-Object { 'abcdefghjkmnpqrstuvwxyz23456789'[(Get-Random -Maximum 31)] }) }
    $config = @{ password = $Password; node_enabled = $true; wifi_enabled = ($Wifi -eq 'on') } | ConvertTo-Json -Compress
    $tmp = New-TemporaryFile
    [IO.File]::WriteAllText($tmp, $config)
    Invoke-Adb push $tmp /data/rh-stick/config.json | Out-Null
    Remove-Item $tmp
    Sh 'chmod 600 /data/rh-stick/config.json' | Out-Null
}

# The stick reports a discharging battery that does not exist: never pause for it.
$nodeEnv = 'RH_NODE_DATA_DIR=/data/rh-stick/node RH_NODE_SECRET_STORE=file HOME=/data/rh-stick'
Sh "$nodeEnv /data/rh-stick/bin/rh-node limits set --pause-on-battery false --pause-on-metered false" | Out-Null
$settingsTmp = New-TemporaryFile
Invoke-Adb pull /data/rh-stick/node/settings.json $settingsTmp | Out-Null
$settings = Get-Content $settingsTmp -Raw | ConvertFrom-Json -AsHashtable
$settings['node_name'] = "LTE stick $serialNo"
[IO.File]::WriteAllText($settingsTmp, ($settings | ConvertTo-Json -Depth 10))
Invoke-Adb push $settingsTmp /data/rh-stick/node/settings.json | Out-Null
Remove-Item $settingsTmp

# The stock panel/AP manager would fight rh-stick over the hotspot; rh-stick takes over its jobs.
Sh 'pm disable com.mifiservice.hello' | Out-Null

Sh 'reboot' | Out-Null
if (-not $upgrade) { Set-Content -Path (Join-Path $backup 'panel-password.txt') -Value $Password }
''
"Installed. The stick reboots (about a minute), then:"
"  Panel:     http://192.168.100.1  (over USB, or over Wi-Fi when the hotspot is on)"
"  Password:  $Password   (also in $backup\panel-password.txt)"
"  Next:      Node -> Sign in, to register the stick with RunHarvester."
