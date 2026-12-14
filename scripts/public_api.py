#!/usr/bin/env python3
"""Snapshot the library's public declarations.

This is intentionally a stable, text-level inventory: names and multiplicities,
not full type signatures. It catches accidental public modules, types, methods
and fields. Intentional changes are made by running `--write` and reviewing the
diff.
"""

from __future__ import annotations

import argparse
import collections
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
SNAPSHOT = ROOT / "scripts" / "public-api.txt"

ITEM = re.compile(
    r"\bpub\s+(?:(?:const|async|unsafe)\s+)*"
    r"(fn|struct|enum|union|trait|type|const|static)\s+([A-Za-z_][A-Za-z0-9_]*)"
)
MODULE = re.compile(r"\bpub\s+mod\s+([A-Za-z_][A-Za-z0-9_]*)")
USE = re.compile(r"(?m)^\s*pub\s+use\s+([^;]+);")
FIELD = re.compile(r"(?m)^\s{4}pub\s+([A-Za-z_][A-Za-z0-9_]*)\s*:")


def strip_non_code(text: str) -> str:
    text = re.sub(r"/\*.*?\*/", " ", text, flags=re.S)
    text = re.sub(r"//[^\n]*", " ", text)
    text = re.sub(r'r?#?"(?:\\.|[^"\\])*"', '""', text)
    return text


def production_text(path: Path) -> str:
    text = path.read_text()
    marker = text.find("#[cfg(test)]")
    if marker != -1:
        text = text[:marker]
    return strip_non_code(text)


def generate() -> list[str]:
    counts: collections.Counter[tuple[str, str, str]] = collections.Counter()
    for path in sorted(SRC.rglob("*.rs")):
        if "tests" in path.parts or path.parent.name == "bin":
            continue
        text = production_text(path)
        name = path.relative_to(ROOT).as_posix()
        for kind, item in ITEM.findall(text):
            counts[(name, kind, item)] += 1
        for item in MODULE.findall(text):
            counts[(name, "mod", item)] += 1
        for item in FIELD.findall(text):
            counts[(name, "field", item)] += 1
        for item in USE.findall(text):
            counts[(name, "use", " ".join(item.split()))] += 1
    return [
        f"{path}\t{kind}\t{item}\t{count}"
        for (path, kind, item), count in sorted(counts.items())
    ]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true", help="rewrite the snapshot")
    parser.add_argument("--check", action="store_true", help="check the snapshot")
    args = parser.parse_args()
    if not (args.write or args.check):
        parser.error("choose --write or --check")

    current = "\n".join(generate()) + "\n"
    if args.write:
        SNAPSHOT.write_text(current)
        print(f"wrote {SNAPSHOT.relative_to(ROOT)}")
        return 0

    if not SNAPSHOT.is_file():
        print(f"missing {SNAPSHOT.relative_to(ROOT)}; run --write", file=sys.stderr)
        return 1
    expected = SNAPSHOT.read_text()
    if current == expected:
        print("public-api: ok")
        return 0
    import difflib

    print("public API surface changed; review and run --write:", file=sys.stderr)
    for line in difflib.unified_diff(
        expected.splitlines(),
        current.splitlines(),
        fromfile="scripts/public-api.txt",
        tofile="current",
        lineterm="",
    ):
        print(line, file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
