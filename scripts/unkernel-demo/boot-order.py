#!/usr/bin/env python3
"""Write a NUL-separated tar member order: directories, then the traced boot
files (so mkfs.erofs --sort=tar places their data at the front), then the
rest of the tree. Also writes the count of boot files with data."""
import os
import sys

root, boot_file, out_list, out_count = sys.argv[1:5]
boot_paths = []
seen_boot = set()
for line in open(boot_file, encoding="utf-8", errors="surrogateescape"):
    path = line.strip()
    while path.startswith("./"):
        path = path[2:]
    if not path or path in seen_boot:
        continue
    full = os.path.join(root, path)
    try:
        st = os.lstat(full)
    except OSError:
        continue
    if os.path.islink(full) or not os.path.isfile(full) or st.st_size <= 0:
        continue
    seen_boot.add(path)
    boot_paths.append(path)

dirs = []
others = []
for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
    dirnames.sort(key=os.fsencode)
    rel_dir = os.path.relpath(dirpath, root)
    if rel_dir == ".":
        dirs.append(".")
    else:
        dirs.append(rel_dir)
    for name in sorted(filenames, key=os.fsencode):
        rel = name if rel_dir == "." else os.path.join(rel_dir, name)
        if rel not in seen_boot:
            others.append(rel)
    # os.walk puts symlinked directories in dirnames after filtering? keep entries explicitly.
    for name in sorted(dirnames, key=os.fsencode):
        full = os.path.join(dirpath, name)
        if os.path.islink(full):
            rel = name if rel_dir == "." else os.path.join(rel_dir, name)
            if rel not in seen_boot:
                others.append(rel)

others.sort(key=os.fsencode)
ordered = ["."] + [entry for entry in dirs if entry != "."] + boot_paths + others
# de-duplicate while keeping order, and match the "./path" member names used
# by the guest rootfs tar and unkernel's mktree.py.
final = []
seen = set()
for entry in ordered:
    if entry in seen:
        continue
    seen.add(entry)
    final.append("." if entry == "." else "./" + entry)
with open(out_list, "wb") as handle:
    for entry in final:
        handle.write(os.fsencode(entry) + b"\0")
with open(out_count, "w", encoding="utf-8") as handle:
    handle.write(f"{len(boot_paths)}\n")
print(f"boot order: {len(boot_paths)} boot files, {len(final)} tar entries")
