#!/usr/bin/env bash
# boot.sh - Load and execute the Rust kernel on iPod Nano 3G via DFU
#
# Procedure (temporary, RAM-only, does NOT modify the device permanently):
#   1. Verify iPod is in DFU mode (05ac:1223)
#   2. Run wInd3x haxed DFU exploit (temporary bootrom exploit)
#   3. Send the kernel DFU image to IRAM (0x22000000)
#   4. iPod boots the kernel and displays output on LCD
#
# Safety: Code runs from RAM only. NAND is NOT written. Original firmware
#         remains intact. Rebooting restores the original OS.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
KERNEL_DIR="$ROOT/kernel"
WIN3X="$ROOT/research/wInd3x/wInd3x"
DFU_IMAGE="$KERNEL_DIR/hello.dfu"
VID="05ac"
PID_DFU="1223"
LOG_FILE="/tmp/ipod-boot-$(date +%Y%m%d-%H%M%S).log"

MAX_ATTEMPTS=3
ATTEMPT=0

log() {
    echo "[$(date '+%H:%M:%S')] $*" | tee -a "$LOG_FILE"
}

error() {
    echo "[$(date '+%H:%M:%S')] ERROR: $*" | tee -a "$LOG_FILE" >&2
}

cd "$KERNEL_DIR" || { error "Cannot cd to $KERNEL_DIR"; exit 1; }

log "=== iPod Nano 3G (MB245) bare-metal kernel loader ==="
log "Log file: $LOG_FILE"
log ""

# ---- Step 1: Verify DFU image exists ----
if [ ! -f "$DFU_IMAGE" ]; then
    error "DFU image not found at $DFU_IMAGE"
    error "Run build.sh first."
    exit 1
fi

DFU_SIZE=$(stat -c%s "$DFU_IMAGE" 2>/dev/null || echo 0)
log "DFU image: $DFU_IMAGE (${DFU_SIZE} bytes)"

# ---- Step 2: Detect iPod in DFU mode ----
log "Checking for iPod in DFU mode (${VID}:${PID_DFU})"

detect_dfu() {
    lsusb 2>/dev/null | while IFS= read -r line; do
        vidpid=$(echo "$line" | grep -oE 'ID [0-9a-fA-F]{4}:[0-9a-fA-F]{4}' | awk '{print $2}')
        [ -z "$vidpid" ] && continue
        pid=$(echo "$vidpid" | cut -d: -f2 | tr 'A-F' 'a-f')
        vid=$(echo "$vidpid" | cut -d: -f1 | tr 'A-F' 'a-f')
        if [ "$vid" = "$VID" ] && [ "$pid" = "$PID_DFU" ]; then
            echo "$line"
            return 0
        fi
    done
    return 1
}

DFU_LINE=$(detect_dfu || true)

if [ -z "$DFU_LINE" ]; then
    error "iPod NOT found in DFU mode (${VID}:${PID_DFU})"
    error ""
    error "To put the iPod into DFU mode:"
    error "  1. Connect the iPod via USB."
    error "  2. Hold Menu + Select (center clickwheel) until the device reboots."
    error "  3. Keep holding until screen blanks -> Apple logo -> blanks again."
    error "  4. The iPod should enumerate as 'USB DFU Device' (05ac:1223)."
    error ""
    error "Then re-run this script: ./boot.sh"
    exit 1
fi

log "Found iPod in DFU mode: $DFU_LINE"

# ---- Step 3: Check USB bus/device details ----
log "USB device details:"
lsusb -s "$(echo "$DFU_LINE" | grep -oE 'Bus [0-9]+ Device [0-9]+' | awk '{print $2, $4}' | tr -d ':')" -v 2>/dev/null | grep -E "bDeviceClass|bDeviceProtocol|bMaxPacketSize0|idVendor|idProduct|iManufacturer|iProduct|iSerial" || true

# ---- Step 4: Run wInd3x exploit with retry ----
log "Running wInd3x haxed DFU exploit and loading kernel"
log "This exploits the bootrom temporarily (RAM only, no permanent changes)."
log ""

while [ $ATTEMPT -lt $MAX_ATTEMPTS ]; do
    ATTEMPT=$((ATTEMPT + 1))
    log "Attempt $ATTEMPT of $MAX_ATTEMPTS..."

    if "$WIN3X" run "$DFU_IMAGE" 2>&1 | tee -a "$LOG_FILE"; then
        log ""
        log "=== SUCCESS: Kernel loaded and executing on iPod Nano 3G ==="
        log "The screen should display output."
        log "To restore the original firmware, simply reboot the iPod."
        exit 0
    else
        EXIT_CODE=$?
        log "Attempt $ATTEMPT failed (exit code $EXIT_CODE)"
        if [ $ATTEMPT -lt $MAX_ATTEMPTS ]; then
            log "Waiting 3 seconds before retry..."
            sleep 3
        fi
    fi
done

error ""
error "=== FAILED: All $MAX_ATTEMPTS attempts to run wInd3x exploit failed ==="
error "The iPod is detected in DFU mode but wInd3x cannot communicate with it."
error ""
error "Possible causes:"
error "  1. iPod DFU session is stale - physically re-enter DFU mode (Menu + Select)"
error "  2. USB timeout - try a different USB port or cable"
error "  3. The iPod may need to be reconnected"
error ""
error "After re-entering DFU mode, re-run: ./boot.sh"
exit 1
