"""Assemble the install package consumed by installer/install_weasel_rust.py."""

from __future__ import annotations

import argparse
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "installer"))
import win_utils  # noqa: E402

IMAGES = [
    ".weasel-rust-registration",
    r"x64\weasel_rust_tip.dll",
    r"x86\weasel_rust_tip.dll",
    "weasel-native-server.exe",
    "weasel-native-register.exe",
]

RUNTIME_SCRIPTS = [
    "release_update.py",
    "update_rust_machine.py",
    "win_utils.py",
    "start_rust_server.py",
    "enable_rust_user.py",
    "uninstall_weasel_rust.py",
]


def find_default_rime_dll() -> Path:
    lab_root = win_utils.program_files_64() / "WeaselLab"
    if lab_root.is_dir():
        candidates = sorted(
            [d for d in lab_root.glob("weasel-lab-*") if d.is_dir() and (d / "rime.dll").is_file()],
            key=lambda d: d.name,
        )
        if candidates:
            return candidates[-1] / "rime.dll"
    raise RuntimeError(
        "Weasel Lab is not installed. Pass --rime-dll <absolute path to a trusted librime 1.17.0 x64 rime.dll>."
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Assemble the Weasel Rust install package.")
    parser.add_argument("--release", default=None)
    parser.add_argument("--rime-dll", dest="rime_dll", default=None)
    parser.add_argument("--output", default=None)
    parser.add_argument("--version", default="dev")
    parser.add_argument("--feed", default="")
    args = parser.parse_args(argv)

    release = Path(args.release) if args.release else ROOT / ".audit" / "native-release"
    output = Path(args.output) if args.output else ROOT / ".audit" / "native-package"
    rime_dll = Path(args.rime_dll) if args.rime_dll else find_default_rime_dll()

    if not rime_dll.is_file():
        raise RuntimeError(f"rime.dll not found: {rime_dll}")
    if output.exists():
        raise RuntimeError(f"Package directory already exists; remove it first: {output}")

    (output / "x64").mkdir(parents=True)
    (output / "x86").mkdir(parents=True)
    for rel in IMAGES:
        shutil.copy2(release / rel, output / rel)
    shutil.copy2(rime_dll, output / "rime.dll")
    for script in RUNTIME_SCRIPTS:
        shutil.copy2(ROOT / "installer" / script, output / script)

    win_utils.write_json_atomic(output / "version.json", {"version": args.version, "feed": args.feed})

    files = IMAGES + ["rime.dll", "version.json"] + RUNTIME_SCRIPTS
    manifest = [{"Path": rel, "Hash": win_utils.sha256_file(output / rel)} for rel in files]
    win_utils.write_json_atomic(output / "install-manifest.json", manifest)

    print(f"Package ready: {output}")
    for entry in manifest:
        print(f"{entry['Path']:28} {entry['Hash']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
