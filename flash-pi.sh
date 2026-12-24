#!/usr/bin/env bash
# Filename: flash-pi4.sh
# Purpose: Build Amborvyn Desktop and safely deploy its kernel to the Raspberry Pi 4 USB boot partition.

set -Eeuo pipefail

DEVICE="/dev/sda1"
TARGET="aarch64-unknown-none"
ELF="target/${TARGET}/release/amborvyn-desktop"
IMAGE="kernel8.img"
MOUNT_DIR="/mnt/amborvyn-pi4"
MOUNTED_BY_SCRIPT=0

cleanup() {
    if [[ "$MOUNTED_BY_SCRIPT" -eq 1 ]]; then
        echo "Unmounting USB..."
        sudo umount "$MOUNT_DIR" || echo "WARNING: Could not unmount $MOUNT_DIR"
    fi
}
trap cleanup EXIT

echo "======================================"
echo " Amborvyn Desktop - Raspberry Pi 4"
echo "======================================"

# Verify the target device.
if [[ ! -b "$DEVICE" ]]; then
    echo "ERROR: $DEVICE is not a block device."
    exit 1
fi

if [[ "$(lsblk -dn -o TYPE "$DEVICE")" != "part" ]]; then
    echo "ERROR: $DEVICE is not a partition."
    exit 1
fi

# Build the kernel.
echo "[1/5] Building release kernel..."
cargo build --release

# Generate raw kernel image.
echo "[2/5] Generating kernel image..."
aarch64-linux-gnu-objcopy -O binary "$ELF" "$IMAGE"

if [[ ! -s "$IMAGE" ]]; then
    echo "ERROR: Generated kernel image is empty."
    exit 1
fi

echo "Image size: $(du -h "$IMAGE" | cut -f1)"

# Find or establish the USB mount.
echo "[3/5] Checking USB partition..."
MOUNT_POINT="$(findmnt -rn -S "$DEVICE" -o TARGET | head -n1 || true)"

if [[ -z "$MOUNT_POINT" ]]; then
    sudo mkdir -p "$MOUNT_DIR"
    sudo mount "$DEVICE" "$MOUNT_DIR"
    MOUNT_POINT="$MOUNT_DIR"
    MOUNTED_BY_SCRIPT=1
fi

if [[ ! -d "$MOUNT_POINT" ]]; then
    echo "ERROR: USB mount point is unavailable."
    exit 1
fi

echo "USB mounted at: $MOUNT_POINT"

# Confirm this looks like the expected Pi boot partition.
if [[ ! -f "$MOUNT_POINT/config.txt" ]]; then
    echo "ERROR: config.txt not found. Refusing to deploy."
    exit 1
fi

# Back up the existing kernel.
echo "[4/5] Backing up existing kernel..."
if [[ -f "$MOUNT_POINT/$IMAGE" ]]; then
    BACKUP="$MOUNT_POINT/${IMAGE}.backup.$(date +%Y%m%d-%H%M%S)"
    sudo cp -a "$MOUNT_POINT/$IMAGE" "$BACKUP"
    echo "Backup: $BACKUP"
else
    echo "No existing kernel image found; skipping backup."
fi

# Deploy the new kernel.
echo "[5/5] Deploying kernel..."
sudo install -m 0644 "$IMAGE" "$MOUNT_POINT/$IMAGE"
sync

echo
echo "======================================"
echo " Deployment successful!"
echo "======================================"
echo "Device: $DEVICE"
echo "Image:  $MOUNT_POINT/$IMAGE"
echo "Size:   $(du -h "$IMAGE" | cut -f1)"
echo
echo "You can now safely remove the USB after unmounting."
