#!/system/bin/sh
# Started in the background from /system/bin/initmifiservice.sh (root, after boot_completed).
# Keeps rh-stick running; rh-stick in turn keeps rh-node running.
mkdir -p /data/rh-stick
chmod 700 /data/rh-stick
while true; do
    mv /data/rh-stick/rh-stick.log /data/rh-stick/rh-stick.log.old 2>/dev/null
    /system/xbin/rh-stick > /data/rh-stick/rh-stick.log 2>&1
    sleep 5
done
