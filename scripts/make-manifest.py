#!/usr/bin/env python3
"""Writes release/latest.json and release/notes.md for a release.

Usage: make-manifest.py <version> <owner/repo>

Expects the Linux .tar.gz and the Windows setup .exe in release/. latest.json is what installed copies of WIRED read
to learn about new versions; notes.md becomes the GitHub release text.
"""

import hashlib
import json
import pathlib
import re
import sys
from datetime import datetime, timezone

ROOT = pathlib.Path(__file__).resolve().parent.parent
RELEASE = ROOT / "release"


def notes_for(version: str) -> str:
    changelog = (ROOT / "CHANGELOG.md").read_text()
    match = re.search(rf"^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|\Z)", changelog, re.S | re.M)
    if not match or not match.group(1).strip():
        sys.exit(f"CHANGELOG.md has no notes for {version}. Run scripts/set-version.sh {version} first.")
    return match.group(1).strip()


def asset(path: pathlib.Path, version: str, repo: str) -> dict:
    return {
        "url": f"https://github.com/{repo}/releases/download/v{version}/{path.name}",
        "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
    }


def main() -> None:
    version, repo = sys.argv[1], sys.argv[2]
    linux = RELEASE / f"wired-linux-x86_64-{version}.tar.gz"
    windows = RELEASE / f"wired-windows-x86_64-setup-{version}.exe"
    for path in (linux, windows):
        if not path.exists():
            sys.exit(f"Missing {path.name} in release/.")

    notes = notes_for(version)
    manifest = {
        "version": version,
        "date": datetime.now(timezone.utc).strftime("%Y-%m-%d"),
        # The app shows notes as plain text, so drop the markdown headings.
        "notes": "\n".join(l for l in notes.splitlines() if not l.startswith("#")).strip(),
        "assets": {
            "linux-x86_64": asset(linux, version, repo),
            "windows-x86_64": asset(windows, version, repo),
        },
    }
    (RELEASE / "latest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    (RELEASE / "notes.md").write_text(
        notes
        + "\n\n### Download\n\n"
        + f"- **Linux:** `{linux.name}`, then `tar xzf {linux.name}` and `sh install.sh` inside the folder\n"
        + f"- **Windows:** `{windows.name}`\n\n"
        + "Already have WIRED? Open **Settings** and click **Update**.\n"
    )
    print("wrote release/latest.json and release/notes.md")


if __name__ == "__main__":
    main()
