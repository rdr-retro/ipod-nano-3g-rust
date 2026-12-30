#!/usr/bin/env bash
# restore.sh - Restore iPod Nano 3G to original firmware
#
# NOTE: The wInd3x haxed DFU exploit is TEMPORARY and does NOT modify the
#       device permanently. Simply rebooting the iPod restores the original
#       Apple firmware. This script is provided for completeness.
#
# No NAND writes, no bootloader modifications, no permanent changes are
# ever made during this phase of the project.
set -euo pipefail

echo "==> iPod Nano 3G restore procedure"
echo ""
echo "The wInd3x haxed DFU exploit runs entirely in RAM and is temporary."
echo "It does NOT modify the NAND, bootloader, or any permanent storage."
echo ""
echo "To restore the original Apple firmware:"
echo "  1. Disconnect the iPod from USB."
echo "  2. Toggle the hold switch (lock/unlock) to reboot, OR"
echo "  3. Hold Menu + Select to force a restart."
echo ""
echo "The iPod will boot the original Apple firmware on next restart."
echo ""
echo "If the device appears stuck, connect it to power and wait for it"
echo "to boot normally. No data has been modified."
echo "==> Restore complete (no action required)."
