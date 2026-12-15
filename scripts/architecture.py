#!/usr/bin/env python3
"""Check library module dependencies: acyclic and directionally layered."""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"

# Higher numbers may depend on lower or equal numbers, never higher.
LAYERS = {
    "token": 0,
    "secrets": 0,
    "base64": 0,
    "keys": 0,
    "names": 0,
    "domains": 0,
    "hosting": 0,
    "cron": 0,
    "databases": 0,
    "quota": 0,
    "files": 0,
    "txt": 0,
    "modes": 0,
    "http": 0,
    "queue": 1,
    "config": 1,
    "store": 1,
    "auth": 1,
    "accounts": 2,
    "map": 2,
    "plan": 2,
    "present": 2,
    "control": 3,
    "api": 4,
    "serve": 5,
}


def strip_non_code(text: str) -> str:
    text = re.sub(r"/\*.*?\*/", " ", text, flags=re.S)
    text = re.sub(r"//[^\n]*", " ", text)
    text = re.sub(r'r?#?"(?:\\.|[^"\\])*"', '""', text)
    return text


def crate_refs(text: str, modules: set[str]) -> set[str]:
    refs: set[str] = set()
    for match in re.finditer(r"\bcrate::", text):
        rest = text[match.end() :]
        if rest.startswith("{"):
            depth = 0
            end = 0
            for index, char in enumerate(rest):
                if char == "{":
                    depth += 1
                elif char == "}":
                    depth -= 1
                    if depth == 0:
                        end = index + 1
                        break
            body = rest[:end]
            for name in re.findall(r"\b[a-zA-Z_][a-zA-Z0-9_]*\b", body):
                if name in modules:
                    refs.add(name)
        else:
            match_name = re.match(r"([a-zA-Z_][a-zA-Z0-9_]*)", rest)
            if match_name and match_name.group(1) in modules:
                refs.add(match_name.group(1))
    return refs


def main() -> int:
    files = sorted(SRC.rglob("*.rs"))
    modules = {
        path.stem
        for path in SRC.glob("*.rs")
        if path.name != "lib.rs"
    }
    # `api/foo.rs` and `accounts/tests.rs` are not top-level modules.
    edges: dict[str, set[str]] = {name: set() for name in modules}

    for path in files:
        if "tests" in path.parts or path.parent.name == "bin":
            continue
        source = path.stem if path.parent == SRC else path.parent.name
        if source not in modules:
            continue
        text = path.read_text()
        # Ignore inline test modules.
        marker = text.find("#[cfg(test)]")
        if marker != -1:
            text = text[:marker]
        for target in crate_refs(strip_non_code(text), modules):
            if target != source:
                edges[source].add(target)

    for name in sorted(edges):
        print(f"{name}: {' '.join(sorted(edges[name])) or '-'}")

    failures: list[str] = []
    for source, targets in edges.items():
        for target in sorted(targets):
            if LAYERS[target] > LAYERS[source]:
                failures.append(
                    f"{source} (layer {LAYERS[source]}) must not depend on "
                    f"{target} (layer {LAYERS[target]})"
                )

    # Depth-first cycle detection over all remaining edges.
    visiting: set[str] = set()
    visited: set[str] = set()

    def visit(node: str, stack: list[str]) -> None:
        if node in visiting:
            cycle = " -> ".join(stack + [node])
            failures.append(f"dependency cycle: {cycle}")
            return
        if node in visited:
            return
        visiting.add(node)
        stack.append(node)
        for child in sorted(edges[node]):
            visit(child, stack)
        stack.pop()
        visiting.remove(node)
        visited.add(node)

    for name in sorted(edges):
        visit(name, [])

    if failures:
        for failure in failures:
            print(f"architecture: {failure}", file=sys.stderr)
        return 1
    print("architecture: ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
