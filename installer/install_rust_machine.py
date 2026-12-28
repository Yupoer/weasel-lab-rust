"""Elevated machine install: copies verified package to Program Files\\WeaselRustLab and registers TIP."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import release_update  # noqa: E402
import win_utils  # noqa: E402

PACKAGE_FILES = [
    ".weasel-rust-registration",
    r"x64\weasel_rust_tip.dll",
    r"x86\weasel_rust_tip.dll",
    "weasel-native-server.exe",
    "weasel-native-register.exe",
    "rime.dll",
    "version.json",
    "release_update.py",
    "update_rust_machine.py",
    "win_utils.py",
    "start_rust_server.py",
    "enable_rust_user.py",
    "uninstall_weasel_rust.py",
]


def verify_package(directory: Path, manifest: list[dict[str, str]]) -> None:
    by_path = {entry["Path"]: entry["Hash"] for entry in manifest}
    for rel in PACKAGE_FILES:
        expected = by_path.get(rel)
        target = directory / rel
        if not expected or not target.is_file() or win_utils.sha256_file(target) != expected:
            raise RuntimeError(f"Package does not match its manifest: {rel}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Install Weasel Rust machine binaries (requires Administrator).")
    parser.add_argument("--package-root", dest="package_root", required=True)
    parser.add_argument("--python-runtime", dest="python_runtime", default=None)
    args = parser.parse_args(argv)

    if not win_utils.is_admin():
        raise RuntimeError("This step requires Administrator.")

    source = Path(args.package_root).resolve()
    dest = win_utils.program_dir()
    if dest.exists():
        raise RuntimeError(f"Existing destination; verify it before retrying: {dest}")

    manifest = win_utils.load_json(source / "install-manifest.json")
    verify_package(source, manifest)
    log_path = source / "machine-install.log"

    try:
        (dest / "x64").mkdir(parents=True)
        (dest / "x86").mkdir(parents=True)
        for rel in PACKAGE_FILES:
            shutil.copy2(source / rel, dest / rel)
        verify_package(dest, manifest)

        if args.python_runtime:
            py_src = Path(args.python_runtime).resolve()
            if not (py_src / "python.exe").is_file():
                raise RuntimeError(f"Bundled Python runtime missing python.exe: {py_src}")
            shutil.copytree(py_src, dest / "python")

        reg = dest / "weasel-native-register.exe"
        proc = subprocess.run(
            [str(reg), "register-vm"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        output = (proc.stdout or "") + (proc.stderr or "")
        print(output, end="")
        log_path.write_text(output, encoding="utf-8")
        if proc.returncode != 0:
            raise RuntimeError(f"Rust registration returned exit {proc.returncode}.")
        with log_path.open("a", encoding="utf-8") as log:
            log.write("Machine registration completed without choosing a default.\n")
        if (dest / "python" / "python.exe").is_file():
            release_update.register_tasks(dest)
    except Exception as error:
        with log_path.open("a", encoding="utf-8") as log:
            log.write(f"ERROR: {error}\n")
        raise
    return 0


if __name__ == "__main__":
    sys.exit(main())
