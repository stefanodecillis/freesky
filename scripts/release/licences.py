#!/usr/bin/env python3
"""Prints the licences of everything that is built into a program of this workspace.

    scripts/release/licences.py freesky-gtk > THIRD-PARTY-LICENCES

It takes them from the sources that Cargo has fetched, with what is built from C and C++ in there. A crate that
brings no licence is an error unless it stands below."""
import collections, json, pathlib, re, subprocess, sys

NAMES = re.compile(r"^(un|third[-_]?party[-_]?)?(licen[cs]es?|copying|copyright|notices?)([-._].*)?$", re.IGNORECASE)
CODE = {".rs", ".py", ".c", ".h", ".go", ".sh", ".toml", ".json"}


def output(*command):
    return subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE).stdout


def linked(metadata, name):
    """What ends in the program itself, and not only in what builds or tests it."""
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [package["id"] for package in metadata["packages"] if package["name"] == name and not package["source"]]
    found = set()
    while waiting:
        node = waiting.pop()
        if node not in found:
            found.add(node)
            needs = nodes[node]["deps"]
            waiting += [dep["pkg"] for dep in needs if any(kind["kind"] is None for kind in dep["dep_kinds"])]
    return found


def texts(folder):
    files = [path for path in folder.rglob("*") if path.is_file() and NAMES.match(path.name) and path.suffix not in CODE]
    return [path.read_text(errors="replace").strip() for path in sorted(files)]


def main(program):
    host = re.search(r"^host: (.*)$", output("rustc", "-vV"), re.MULTILINE)[1]
    metadata = json.loads(output("cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", host))
    wanted = linked(metadata, program)
    crates = [package for package in metadata["packages"] if package["id"] in wanted and package["source"]]
    by_text, without = collections.defaultdict(list), []
    for crate in sorted(crates, key=lambda crate: (crate["name"], crate["version"])):
        name = f"{crate['name']} {crate['version']}"
        found = texts(pathlib.Path(crate["manifest_path"]).parent)
        for text in dict.fromkeys(found):
            by_text[text].append(name)
        if not found:
            without.append((name, crate))
    print("FreeSky is made with the work of many others. These are their licences.\n")
    if without:
        print("These bring no text of their own, and are used under the licence they name:\n")
    for name, crate in without:
        if not crate["license"]:
            sys.exit(f"{name} names no licence and brings none. Look at it before it is passed on.")
        print(f"  {name}: {crate['license']}, by {', '.join(crate['authors']) or 'its authors'}, {crate['repository']}")
    for text, names in sorted(by_text.items(), key=lambda item: item[1]):
        print(f"\n{'=' * 100}\n{', '.join(names)}\n{'=' * 100}\n\n{text}")
    print(f"{len(crates)} crates, {len(by_text)} texts, {len(without)} without one", file=sys.stderr)


main(sys.argv[1])
