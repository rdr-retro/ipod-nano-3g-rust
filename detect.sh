#!/usr/bin/env bash
# detect.sh - Detect iPod Nano 3G (MB245/A1236) via USB
#
# Checks for the iPod in its various USB modes:
#   - Normal/disk mode: 05ac:1262 (currently connected state)
#   - DFU mode:         05ac:1223 (required for firmware loading)
#   - WTF mode:         05ac:1242
set -euo pipefail

VENDOR="05ac"
PID_DISK="1262"
PID_DFU="1223"
PID_WTF="1242"

echo "==> Scanning USB for Apple iPod devices"

FOUND=0
while IFS= read -r line; do
    # Parse lsusb line: "Bus XXX Device YYY: ID vvvv:pppp Description"
    vidpid=$(echo "$line" | grep -oE 'ID [0-9a-fA-F]{4}:[0-9a-fA-F]{4}' | awk '{print $2}')
    [ -z "$vidpid" ] && continue
    vid=$(echo "$vidpid" | cut -d: -f1 | tr 'A-F' 'a-f')
    pid=$(echo "$vidpid" | cut -d: -f2 | tr 'A-F' 'a-f')

    if [ "$vid" = "$VENDOR" ]; then
        FOUND=1
        case "$pid" in
            "$PID_DISK")
                echo "    [DISK MODE]  iPod Nano 3G (05ac:1262) - $line"
                echo "    NOTE: Device is in disk mode, not DFU mode."
                echo "    To use with boot.sh, put iPod into DFU mode first."
                ;;
            "$PID_DFU")
                echo "    [DFU MODE]   iPod Nano 3G (05ac:1223) - $line"
                echo "    Device is ready for firmware loading via wInd3x."
                ;;
            "$PID_WTF")
                echo "    [WTF MODE]   iPod Nano 3G (05ac:1242) - $line"
                ;;
            *)
                echo "    [UNKNOWN]    Apple device (05ac:$pid) - $line"
                ;;
        esac
    fi
done < <(lsusb 2>/dev/null || true)

if [ "$FOUND" -eq 0 ]; then
    echo "    No Apple iPod devices found on USB."
    echo "    Make sure the iPod is connected and powered on."
    exit 1
fi

echo "==> Detection complete"
