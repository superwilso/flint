#!/usr/bin/env python3
"""Write THIRD_PARTY_LICENCES.txt from `cargo metadata`; --check fails if it is not current.

Every outside crate built into flint on any system it is released for, plus the model Set up
downloads. A crate that ships no licence file needs its text in tools/licences/.
"""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD_PARTY_LICENCES.txt"
TEXTS = ROOT / "tools" / "licences"
TARGETS = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin")
# Published without the files; theirs are their repository's.
SHARED = {"rten": "rten-"}
MODEL = """\
Model: Vibe-Embed v1.2, audio encoder mn20_as (8-bit)
Licence: Apache-2.0
From: https://huggingface.co/Divi19/vibe-embed
Downloaded by Moods > Set up; not part of Flint's own files. Its training songs are credited in
CREDITS.csv there.
"""


def read(path):
    return path.read_text(encoding="utf-8").replace("\r\n", "\n").strip() + "\n"


def crates():
    found = {}
    for target in TARGETS:
        command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
        meta = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True).stdout)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo, seen = list(meta["workspace_members"]), set()
        while todo:
            node = todo.pop()
            if node not in seen:
                seen.add(node)
                todo += [d["pkg"] for d in nodes[node]["deps"] if any(k["kind"] != "dev" for k in d["dep_kinds"])]
        for package in (packages[i] for i in seen):
            if package["source"]:
                found[package["name"], package["version"]] = package
    return [found[key] for key in sorted(found)]


def document():
    listed, texts = [], {}
    for package in crates():
        name, folder = package["name"], Path(package["manifest_path"]).parent
        files = sorted(p for p in folder.iterdir()
                       if p.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")))
        if not files:
            prefix = SHARED.get(name.split("-")[0])
            files = sorted(TEXTS.glob(prefix + "*")) if prefix else []
        if not files or not package["license"]:
            sys.exit(f"{name} {package['version']}: no licence text; add it under tools/licences/")
        listed.append(f"{name} {package['version']}: {package['license']}")
        for path in files:
            texts.setdefault(read(path), []).append(f"{name} {package['version']}")
    # Most of these are word for word the same, so each text is printed once, with who it is for.
    parts = ["Third-party licences in Flint. Written by tools/licences.py; do not edit.\n",
             MODEL + "\n" + read(TEXTS / "vibe-embed-LICENSE.txt"),
             "Crates\n\n" + "\n".join(listed) + "\n"]
    parts += ["For: " + ", ".join(users) + "\n\n" + text for text, users in texts.items()]
    return ("\n" + "=" * 78 + "\n\n").join(parts)


if __name__ == "__main__":
    new = document()
    if "--check" in sys.argv[1:]:
        if not OUT.exists() or read(OUT) != new.strip() + "\n":
            sys.exit(f"{OUT.name} is not current: run python3 tools/licences.py and commit it")
    else:
        OUT.write_text(new, encoding="utf-8", newline="\n")
        print(f"wrote {OUT.name}")
