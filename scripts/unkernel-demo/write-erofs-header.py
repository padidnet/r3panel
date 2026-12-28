#!/usr/bin/env python3
"""Write the unkernel KWDISTRO header into the unused first 1024 bytes of an
erofs image (before the superblock at offset 1024)."""
import os
import struct
import sys

img, distro, image_id, prefetch = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
size = os.path.getsize(img)
prefetch = max(0, min(size, prefetch))
if len(distro.encode()) > 31:
    raise SystemExit(f"distro name too long: {distro!r}")
if len(image_id.encode()) > 63:
    raise SystemExit(f"image id too long: {image_id!r}")
head = struct.pack(
    "<8sIIQQ32s64s",
    b"KWDISTRO",
    1,
    128,
    size,
    prefetch,
    distro.encode(),
    image_id.encode(),
)
with open(img, "r+b") as handle:
    current = handle.read(1024)
    if current.strip(b"\0"):
        raise SystemExit(f"{img}: first 1024 bytes are not free for the distro header")
    handle.seek(0)
    handle.write(head)
print(f"wrote KWDISTRO header: size={size} prefetch={prefetch} distro={distro} image={image_id}")
