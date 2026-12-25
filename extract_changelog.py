"""Extract release notes for the current tag from CHANGELOG.md into RELEASE_CHANGELOG.md."""

from __future__ import annotations

import os
import re
import sys
from pathlib import Path

VERSION_ANCHOR = re.compile(r'<a name="(.*)"></a>')


def extract_changelog(changelog_path: Path, output_path: Path, tag: str) -> int:
    lines = changelog_path.read_text(encoding="utf-8").splitlines(keepends=True)
    extracted: list[str] = []
    found = False
    for line in lines:
        match = VERSION_ANCHOR.search(line)
        if match:
            version = match.group(1)
            if not found:
                if version != tag:
                    print(f"version mismatch: changelog is {version} but tag is {tag}")
                    return 1
                found = True
                print(f"extracting changelog for {version}")
                continue
            break
        if found:
            extracted.append(line)
    output_path.write_text("".join(extracted), encoding="utf-8")
    return 0


def main() -> int:
    ref = os.environ.get("GITHUB_REF", "")
    tag = ref.removeprefix("refs/tags/")
    root = Path(__file__).resolve().parent
    return extract_changelog(root / "CHANGELOG.md", root / "RELEASE_CHANGELOG.md", tag)


if __name__ == "__main__":
    sys.exit(main())
