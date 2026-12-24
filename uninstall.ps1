#Requires -Version 7
<#
Removes the RunHarvester add-on and brings back the stock behaviour (MifiService panel and hotspot).
-KeepData keeps /data/rh-stick (sign-in, limits, panel password) for a later reinstall.
#>
param([switch]$KeepData, [string]$Serial = '')
$ErrorActionPreference = 'Stop'
$adbArgs = if ($Serial) { @('-s', $Serial) } else { @() }
function Invoke-Adb { $out = & adb @adbArgs @args 2>&1; if ($LASTEXITCODE) { throw "adb $args failed: $out" }; $out }
function Sh([string]$cmd) { (Invoke-Adb shell $cmd) -join "`n" }

Invoke-Adb wait-for-device | Out-Null
Sh 'mount -o remount,rw /system' | Out-Null
if ((Sh 'ls /system/bin/initmifiservice.sh.orig 2>/dev/null').Trim()) {
    Sh 'cp /system/bin/initmifiservice.sh.orig /system/bin/initmifiservice.sh; chmod 755 /system/bin/initmifiservice.sh' | Out-Null
}
Sh 'rm -f /system/xbin/rh-stick /system/framework/rh-helper.jar /system/etc/rh-stick.sh /system/etc/resolv.conf' | Out-Null
Sh 'sync; mount -o remount,ro /system' | Out-Null
Sh 'pm enable com.mifiservice.hello' | Out-Null
if (-not $KeepData) { Sh 'rm -r /data/rh-stick' | Out-Null }
Sh 'reboot' | Out-Null
'Stock behaviour restored; the stick reboots.'
