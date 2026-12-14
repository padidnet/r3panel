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
FIXTURE = ROOT / "scripts" / "fixtures" / "public_api_sample.rs"

ITEM = re.compile(
    r"\bpub\s+(?:(?:const|async|unsafe)\s+)*"
    r"(fn|struct|enum|union|trait|type|const|static)\s+([A-Za-z_][A-Za-z0-9_]*)"
)
MODULE = re.compile(r"\bpub\s+mod\s+([A-Za-z_][A-Za-z0-9_]*)")
USE = re.compile(r"(?m)^\s*pub\s+use\s+([^;]+);")
FIELD = re.compile(r"(?m)^\s{4}pub\s+([A-Za-z_][A-Za-z0-9_]*)\s*:")
PUBLIC_ENUM = re.compile(r"\bpub\s+enum\s+([A-Za-z_][A-Za-z0-9_]*)")
PUBLIC_TRAIT = re.compile(r"\bpub\s+trait\s+([A-Za-z_][A-Za-z0-9_]*)")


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


def block_after(text: str, start: int) -> str:
    opening = text.find("{", start)
    if opening == -1:
        return ""
    depth = 0
    for index in range(opening, len(text)):
        if text[index] == "{":
            depth += 1
        elif text[index] == "}":
            depth -= 1
            if depth == 0:
                return text[opening + 1 : index]
    return ""


def top_level_segments(body: str) -> list[str]:
    segments: list[str] = []
    depth = 0
    start = 0
    for index, char in enumerate(body):
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == "," and depth == 0:
            segments.append(body[start:index])
            start = index + 1
    segments.append(body[start:])
    return segments


def enum_variants(body: str) -> list[str]:
    variants: list[str] = []
    for segment in top_level_segments(body):
        segment = re.sub(r"^\s*(?:#!?\[[^\]]*\]\s*)*", "", segment)
        match = re.match(r"\s*([A-Za-z_][A-Za-z0-9_]*)", segment)
        if match:
            variants.append(match.group(1))
    return variants


def trait_items(body: str) -> list[tuple[str, str]]:
    items: list[tuple[str, str]] = []
    depth = 0
    index = 0
    while index < len(body):
        char = body[index]
        if char == "{":
            depth += 1
            index += 1
            continue
        if char == "}":
            depth = max(0, depth - 1)
            index += 1
            continue
        if depth == 0:
            rest = body[index:]
            method = re.match(
                r"\s*(?:(?:pub|async|unsafe|const|extern)\s+)*"
                r"fn\s+([A-Za-z_][A-Za-z0-9_]*)",
                rest,
            )
            if method:
                items.append(("trait-fn", method.group(1)))
                index += method.end()
                continue
            associated_type = re.match(
                r"\s*type\s+([A-Za-z_][A-Za-z0-9_]*)",
                rest,
            )
            if associated_type:
                items.append(("trait-type", associated_type.group(1)))
                index += associated_type.end()
                continue
            associated_const = re.match(
                r"\s*const\s+([A-Za-z_][A-Za-z0-9_]*)",
                rest,
            )
            if associated_const:
                items.append(("trait-const", associated_const.group(1)))
                index += associated_const.end()
                continue
        index += 1
    return items


def declarations(name: str, text: str) -> collections.Counter[tuple[str, str, str]]:
    counts: collections.Counter[tuple[str, str, str]] = collections.Counter()
    for kind, item in ITEM.findall(text):
        counts[(name, kind, item)] += 1
    for match in PUBLIC_ENUM.finditer(text):
        enum = match.group(1)
        for variant in enum_variants(block_after(text, match.end())):
            counts[(name, "variant", f"{enum}::{variant}")] += 1
    for match in PUBLIC_TRAIT.finditer(text):
        trait = match.group(1)
        for kind, item in trait_items(block_after(text, match.end())):
            counts[(name, kind, f"{trait}::{item}")] += 1
    for item in MODULE.findall(text):
        counts[(name, "mod", item)] += 1
    for item in FIELD.findall(text):
        counts[(name, "field", item)] += 1
    for item in USE.findall(text):
        counts[(name, "use", " ".join(item.split()))] += 1
    return counts


def generate() -> list[str]:
    counts: collections.Counter[tuple[str, str, str]] = collections.Counter()
    for path in sorted(SRC.rglob("*.rs")):
        if "tests" in path.parts or path.parent.name == "bin":
            continue
        counts.update(declarations(path.relative_to(ROOT).as_posix(), production_text(path)))
    return [
        f"{path}\t{kind}\t{item}\t{count}"
        for (path, kind, item), count in sorted(counts.items())
    ]


def self_test() -> int:
    if not FIXTURE.is_file():
        print(f"missing fixture {FIXTURE.relative_to(ROOT)}", file=sys.stderr)
        return 1
    counts = declarations("fixture.rs", strip_non_code(FIXTURE.read_text()))
    expected = {
        ("fixture.rs", "trait", "SampleTrait"): 1,
        ("fixture.rs", "enum", "SampleEnum"): 1,
        ("fixture.rs", "variant", "SampleEnum::Unit"): 1,
        ("fixture.rs", "variant", "SampleEnum::Tuple"): 1,
        ("fixture.rs", "variant", "SampleEnum::Struct"): 1,
        ("fixture.rs", "variant", "SampleEnum::Discriminant"): 1,
        ("fixture.rs", "trait-type", "SampleTrait::Item"): 1,
        ("fixture.rs", "trait-type", "SampleTrait::Output"): 1,
        ("fixture.rs", "trait-const", "SampleTrait::MAX"): 1,
        ("fixture.rs", "trait-const", "SampleTrait::DEFAULT"): 1,
        ("fixture.rs", "trait-fn", "SampleTrait::required"): 1,
        ("fixture.rs", "trait-fn", "SampleTrait::later"): 1,
        ("fixture.rs", "trait-fn", "SampleTrait::danger"): 1,
        ("fixture.rs", "trait-fn", "SampleTrait::value"): 1,
        ("fixture.rs", "trait-fn", "SampleTrait::provided"): 1,
    }
    for key, count in expected.items():
        if counts.get(key) != count:
            print(f"self-test: missing or wrong count for {key}: {counts.get(key)}", file=sys.stderr)
            return 1
    for key in [
        ("fixture.rs", "trait-type", "SampleTrait::Hidden"),
        ("fixture.rs", "trait-const", "SampleTrait::HIDDEN"),
        ("fixture.rs", "trait-fn", "SampleTrait::nested"),
    ]:
        if key in counts:
            print(f"self-test: nested item leaked: {key}", file=sys.stderr)
            return 1
    print("public-api: self-test ok")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true", help="rewrite the snapshot")
    parser.add_argument("--check", action="store_true", help="check the snapshot")
    parser.add_argument("--self-test", action="store_true", help="test the parser on the fixture")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if not (args.write or args.check):
        parser.error("choose --write, --check or --self-test")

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
