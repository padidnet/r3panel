#!/bin/bash
# Build the optimized r3panel demo erofs image:
#  1. boot an uncompressed, un-inlined copy in Node and trace its image reads;
#  2. map the reads to files and reorder the rootfs tar with those files first;
#  3. build with the patched unkernel mkfs.erofs (zstd level 15, 128K pclusters,
#     fragments, metadata zone at front, --sort=tar --nofrag-first);
#  4. trace a boot of the final image and write the KWDISTRO prefetch header.
set -euo pipefail
SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
: "${UNKERNEL_TOOLS:?}" "${OUT_DIR:?}" "${ROOTFS_DIR:?}" "${ROOTFS_TAR:?}" "${NODE_DIR:?}" "${EROFS_BIN:?}" "${DEMO_IMAGE_ID:?}"
mkdir -p "$OUT_DIR"
log() { echo "[erofs $(date +%H:%M:%S)] $*"; }

log "extracting rootfs tar"
sudo rm -rf "$ROOTFS_DIR"
sudo mkdir -p "$ROOTFS_DIR"
sudo tar --numeric-owner --xattrs --xattrs-include='*' --acls -xpf "$ROOTFS_TAR" -C "$ROOTFS_DIR"
sudo du -sh "$ROOTFS_DIR"

TRACE_IMG="$OUT_DIR/trace.erofs"
sudo rm -f "$TRACE_IMG" "$OUT_DIR/trace-data.img" "$OUT_DIR/final-data.img"
log "building uncompresssed trace image"
sudo "$EROFS_BIN/mkfs.erofs" --quiet -Enoinline_data -L kwroot "$TRACE_IMG" "$ROOTFS_DIR"
sudo chown "$(id -u):$(id -g)" "$TRACE_IMG"

log "tracing boot of trace image"
cd "$NODE_DIR"
TRACE_IMAGE="$TRACE_IMG" TRACE_DATA="$OUT_DIR/trace-data.img" TRACE_LOG="$OUT_DIR/trace.log" \
  TRACE_SUMMARY="$OUT_DIR/trace-summary.json" node trace-boot.mjs
python3 "$UNKERNEL_TOOLS/guest/tools/erofs-trace.py" "$TRACE_IMG" "$OUT_DIR/trace.log" > "$OUT_DIR/boot-files"
log "traced boot files: $(wc -l < "$OUT_DIR/boot-files")"

log "writing reordered rootfs tar"
# Run as root so root-only directories (MariaDB data, /root, ...) are included.
sudo python3 "$SCRIPT_DIR/boot-order.py" "$ROOTFS_DIR" "$OUT_DIR/boot-files" "$OUT_DIR/tar-list.nul" "$OUT_DIR/boot-count.txt"
sudo chown "$(id -u):$(id -g)" "$OUT_DIR/tar-list.nul" "$OUT_DIR/boot-count.txt"
N=$(cat "$OUT_DIR/boot-count.txt")
sudo tar -cf "$OUT_DIR/rootfs-ordered.tar" --numeric-owner --xattrs --xattrs-include='*' --acls \
  --no-recursion --null -C "$ROOTFS_DIR" -T "$OUT_DIR/tar-list.nul"
EXPECTED=$(sudo find "$ROOTFS_DIR" | wc -l)
ACTUAL=$(python3 -c 'import sys; print(open(sys.argv[1], "rb").read().count(b"\0"))' "$OUT_DIR/tar-list.nul")
if [ "$EXPECTED" != "$ACTUAL" ]; then
  echo "tar entry count mismatch: rootfs=$EXPECTED list=$ACTUAL" >&2
  exit 1
fi
log "rootfs-ordered.tar: $(sudo stat -c %s "$OUT_DIR/rootfs-ordered.tar") bytes, $N boot files first, $ACTUAL entries"

IMG="$OUT_DIR/r3panel-demo.erofs"
sudo rm -f "$IMG"
UUID=$(printf '%s' "$DEMO_IMAGE_ID" | sha256sum | sed -E 's/^(.{8})(.{4}).(.{3}).(.{3})(.{12}).*/\1-\2-4\3-8\4-\5/')
EPOCH=$(date +%s)
run_mkfs() {
  local front=$1
  sudo "$EROFS_BIN/mkfs.erofs" --quiet --tar=f -L kwroot -U "$UUID" -T "$EPOCH" --mkfs-time --preserve-mtime \
    -zzstd,level=15 -C131072 -Efragments --sort=tar --nofrag-first="$N" --MZ --MZ-front="$front" \
    "$IMG" "$OUT_DIR/rootfs-ordered.tar" 2>"$OUT_DIR/mkfs.log"
}
log "building optimized erofs image"
if ! run_mkfs 512; then
  MZ=$(sed -n 's/.*the metazone needs \([0-9]*\) blocks.*/\1/p' "$OUT_DIR/mkfs.log" | tail -1)
  if [ -z "$MZ" ]; then
    cat "$OUT_DIR/mkfs.log" >&2
    exit 1
  fi
  log "metazone needs $MZ blocks; rebuilding with --MZ-front=$MZ"
  sudo rm -f "$IMG"
  run_mkfs "$MZ" || { cat "$OUT_DIR/mkfs.log" >&2; exit 1; }
fi
sudo chown "$(id -u):$(id -g)" "$IMG"
sudo "$EROFS_BIN/fsck.erofs" "$IMG" >/dev/null || { echo "fsck.erofs failed" >&2; exit 1; }
log "image before header: $(stat -c %s "$IMG") bytes"

log "tracing boot of final image for prefetch extent"
TRACE_IMAGE="$IMG" TRACE_DATA="$OUT_DIR/final-data.img" TRACE_SUMMARY="$OUT_DIR/final-trace.json" \
  node trace-boot.mjs
MAX_END=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["maxEnd"])' "$OUT_DIR/final-trace.json")
SIZE=$(stat -c %s "$IMG")
PREFETCH=$(python3 -c 'import sys; m=int(sys.argv[1]); s=int(sys.argv[2]); p=((m+262144+1048575)//1048576)*1048576; print(min(s,max(1048576,p)))' "$MAX_END" "$SIZE")
log "final boot trace: maxEnd=$MAX_END imageSize=$SIZE prefetch=$PREFETCH"
python3 "$SCRIPT_DIR/write-erofs-header.py" "$IMG" r3panel "r3panel-demo-$DEMO_IMAGE_ID" "$PREFETCH"
log "final image: $(stat -c %s "$IMG") bytes sha256=$(sha256sum "$IMG" | cut -d' ' -f1)"
rm -f "$OUT_DIR/trace.erofs" "$OUT_DIR/trace.log" "$OUT_DIR/trace-data.img" "$OUT_DIR/final-data.img" \
  "$OUT_DIR/rootfs-ordered.tar" "$OUT_DIR/tar-list.nul" "$OUT_DIR/mkfs.log"
