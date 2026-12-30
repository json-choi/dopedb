#!/usr/bin/env python3
"""Writes the licenses of everything compiled into DopeDB into one text file.

    python3 packaging/licenses.py aarch64-apple-darwin dist/Licenses.txt

Their authors ask for this in return for the code, so both installers carry the file.
"""
import json, re, subprocess, sys
from pathlib import Path

PROGRAMS = {"dopedb-app", "dopedb-cli"}
LICENSE = re.compile(r"(licen[cs]e|copying|notice|unlicense|copyright)", re.I)


def compiled(metadata):
    """The packages the two programs are made of, without what only builds or tests them."""
    packages = {package["id"]: package for package in metadata["packages"]}
    uses = {
        node["id"]: [
            dep["pkg"] for dep in node["deps"] if any(kind["kind"] is None for kind in dep["dep_kinds"])
        ]
        for node in metadata["resolve"]["nodes"]
    }
    found = {key for key, package in packages.items() if package["name"] in PROGRAMS}
    left = list(found)
    while left:
        fresh = set(uses[left.pop()]) - found
        found |= fresh
        left += fresh
    # Our own have no source: their license is the one of this repository.
    others = [packages[key] for key in found if packages[key]["source"]]
    return sorted(others, key=lambda package: (package["name"], package["version"]))


def main():
    target, output = sys.argv[1:]
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    metadata = json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)
    texts, bare = {}, []
    for package in compiled(metadata):
        name = f"{package['name']} {package['version']}"
        folder = Path(package["manifest_path"]).parent
        files = [file for file in sorted(folder.iterdir()) if file.is_file() and LICENSE.match(file.name)]
        for file in files:
            text = "\n".join(line.rstrip() for line in file.read_text("utf-8", "replace").splitlines()).strip()
            texts.setdefault(text, []).append(name)
        if not files:
            bare.append(f"{name}: {package['license']}, {package['repository'] or package['homepage']}")
    line = "=" * 80
    parts = ["DopeDB contains the work of others. These are their licenses."]
    parts += [f"{', '.join(dict.fromkeys(names))}\n\n{text}" for text, names in texts.items()]
    parts.append("These come without a license text of their own:\n\n" + "\n".join(bare))
    Path(output).write_text(f"\n\n{line}\n\n".join(parts) + "\n", "utf-8")
    print(f"{output}: {len(texts)} license texts, {len(bare)} packages without one.")


main()
