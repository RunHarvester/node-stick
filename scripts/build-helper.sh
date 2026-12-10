#!/bin/sh
# Builds helper/rh-helper.jar (a dex for Android 4.4) with javac and the newest d8 of the Android SDK.
# Needs JAVA_HOME or javac on PATH, and ANDROID_HOME (or ANDROID_SDK_ROOT) with build-tools.
set -eu
cd "$(dirname "$0")/.."
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
[ -n "$sdk" ] || { echo "Set ANDROID_HOME to an Android SDK with build-tools" >&2; exit 1; }
d8="$(ls -d "$sdk"/build-tools/*/d8 | sort -V | tail -n 1)"
javac="${JAVA_HOME:+$JAVA_HOME/bin/}javac"

rm -rf helper/out helper/rh-helper.jar
"$javac" -Xlint:-options --release 8 -d helper/out helper/RhHelper.java
# min-api 19: Android 4.4 runs Dalvik and needs dex format 035.
"$d8" --min-api 19 --output helper/rh-helper.jar helper/out/RhHelper.class
echo "built helper/rh-helper.jar"
