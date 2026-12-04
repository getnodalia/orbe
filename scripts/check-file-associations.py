#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Fails when the installers disagree about which files Orbe opens.

Orbe opens projects (`project.godot`) and scenes (`.scn`, `.tscn`, `.escn`). Three installers say
so, each in its own format, and they must say the same thing:

    packaging/macos/Info.plist.in      the document types the bundle opens, and the extensions
                                       each type is exported with
    packaging/linux/*.desktop          the MIME types the desktop entry offers Orbe for
    packaging/linux/*.mime.xml         the filename patterns each MIME type is detected by
    packaging/windows/orbe.wxs         the ProgIds and the extensions "Open with" lists Orbe under

    scripts/check-file-associations.py       check the repository
    scripts/check-file-associations.py DIR   check the packaging folder of another checkout

The editor side (that the engine reads each of these extensions) is the unit test
`tests/scene/test_file_associations.cpp`, which `--test` runs.
"""
import plistlib
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path


def fail(problems):
    for problem in problems:
        print(f"file associations: {problem}", file=sys.stderr)
    sys.exit(1)


def macos(root):
    """MIME type -> extensions, for the document types the bundle opens."""
    with open(root / "macos" / "Info.plist.in", "rb") as handle:
        plist = plistlib.load(handle)
    exported = {t["UTTypeIdentifier"]: t["UTTypeTagSpecification"] for t in plist["UTExportedTypeDeclarations"]}
    opened = {}
    for document in plist["CFBundleDocumentTypes"]:
        for identifier in document["LSItemContentTypes"]:
            spec = exported[identifier]
            extensions = spec["public.filename-extension"]
            if isinstance(extensions, str):
                extensions = [extensions]
            opened[spec["public.mime-type"]] = sorted(extensions)
    return opened


def linux(root):
    """(MIME types of the desktop entry, MIME type -> filename patterns)."""
    desktop = next((root / "linux").glob("*.desktop"))
    mime_types = set()
    for line in desktop.read_text().splitlines():
        if line.startswith("MimeType="):
            mime_types = {m for m in line.split("=", 1)[1].split(";") if m}
    namespace = "{http://www.freedesktop.org/standards/shared-mime-info}"
    patterns = {}
    tree = ET.parse(next((root / "linux").glob("*.mime.xml")))
    for mime in tree.getroot().iter(namespace + "mime-type"):
        patterns[mime.get("type")] = sorted(g.get("pattern") for g in mime.iter(namespace + "glob"))
    return mime_types, patterns


def windows(root):
    """ProgId -> extensions it is offered for, from OpenWithProgids; and the Capabilities list."""
    text = (root / "windows" / "orbe.wxs").read_text()
    open_with = {}
    for ext, prog in re.findall(r'Software\\Classes\\\.([A-Za-z0-9]+)\\OpenWithProgids" Name="([^"]+)"', text):
        open_with.setdefault(prog, set()).add(ext)
    capabilities = {}
    for ext, prog in re.findall(r'Capabilities\\FileAssociations" Name="\.([A-Za-z0-9]+)" Value="([^"]+)"', text):
        capabilities.setdefault(prog, set()).add(ext)
    progids = set(re.findall(r'Software\\Classes\\([A-Za-z0-9.]+)" Value=', text))
    commands = set(re.findall(r'Software\\Classes\\([A-Za-z0-9.]+)\\shell\\open\\command"', text))
    return open_with, capabilities, progids, commands


def main():
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent / "packaging"
    problems = []

    opened = macos(root)
    desktop_types, patterns = linux(root)
    open_with, capabilities, progids, commands = windows(root)

    if set(opened) != desktop_types:
        problems.append(
            f"the macOS bundle opens {sorted(opened)} but the desktop entry offers Orbe for {sorted(desktop_types)}"
        )
    for mime in sorted(desktop_types):
        if mime not in patterns:
            problems.append(f"the desktop entry names {mime}, which the MIME definition file does not define")

    for mime, extensions in sorted(opened.items()):
        for extension in extensions:
            wanted = f"project.{extension}" if extension == "godot" else f"*.{extension}"
            if wanted not in patterns.get(mime, []):
                problems.append(f"macOS opens .{extension} as {mime}, but Linux detects no {wanted} for it")

    windows_all = set()
    for prog, extensions in open_with.items():
        windows_all |= extensions
        if prog not in progids or prog not in commands:
            problems.append(f"Windows lists {prog} under 'Open with' but never defines its open command")
        if capabilities.get(prog) != extensions:
            problems.append(
                f"Windows offers {prog} for {sorted(extensions)} under 'Open with' but "
                f"{sorted(capabilities.get(prog, []))} in Capabilities"
            )
    macos_all = {e for extensions in opened.values() for e in extensions}
    if windows_all != macos_all:
        problems.append(
            f"macOS opens {sorted(macos_all)} but Windows registers {sorted(windows_all)}"
        )

    if problems:
        fail(problems)
    print(f"file associations: ok ({', '.join(sorted(macos_all))})")


if __name__ == "__main__":
    main()
