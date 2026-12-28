"""Elevated machine update: atomically replaces changed files with rollback and updates tray registration."""

from __future__ import annotations

import argparse
import datetime
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import enable_rust_user  # noqa: E402
import release_update  # noqa: E402
import win_utils  # noqa: E402

UPDATABLE = [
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

ALL_FILES = UPDATABLE + [".weasel-rust-registration"]

OBSOLETE_PS1_FILES = [
    "start-rust-server.ps1",
    "enable-rust-user.ps1",
    "uninstall-weasel-rust.ps1",
]


def confirm_file(path: Path, expected_hash: str | None, name: str) -> None:
    if not expected_hash or not path.is_file() or win_utils.sha256_file(path) != expected_hash:
        raise RuntimeError(f"Package hash mismatch: {name} ({path})")


def update_installation(
    package: Path,
    dest: Path,
    previous_manifest: list[dict[str, str | None]],
    *,
    python_runtime: Path | None = None,
    run_register: bool = True,
) -> Path:
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    backup = dest / f"rollback-{stamp}"
    log_path = package / "machine-update.log"

    next_manifest = win_utils.load_json(package / "install-manifest.json")
    next_by_path = {entry["Path"]: entry.get("Hash") for entry in next_manifest}
    prev_by_path = {entry["Path"]: entry.get("Hash") for entry in previous_manifest}
    replacements = [name for name in UPDATABLE if next_by_path.get(name) != prev_by_path.get(name)]

    try:
        for name in ALL_FILES:
            expected = next_by_path.get(name)
            confirm_file(package / name, expected, name)
            prev_hash = prev_by_path.get(name)
            if prev_hash:
                confirm_file(dest / name, prev_hash, name)
            if name not in replacements:
                confirm_file(dest / name, expected, name)
            staged = dest / f"{name}.update-new"
            if staged.exists():
                raise RuntimeError(f"A previous update left a staged file: {name}")

        (backup / "x64").mkdir(parents=True)
        (backup / "x86").mkdir(parents=True)
        saved: list[str] = []
        try:
            for name in replacements:
                staged = dest / f"{name}.update-new"
                staged.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(package / name, staged)
                confirm_file(staged, next_by_path.get(name), name)

            for name in replacements:
                current = dest / name
                if current.exists():
                    shutil.move(str(current), str(backup / name))
                saved.append(name)
                shutil.move(str(dest / f"{name}.update-new"), str(current))

            for old_ps1 in OBSOLETE_PS1_FILES:
                old_path = dest / old_ps1
                if old_path.is_file():
                    shutil.move(str(old_path), str(backup / old_ps1))

            for name in ALL_FILES:
                confirm_file(dest / name, next_by_path.get(name), name)

            if python_runtime is not None:
                py_dest = dest / "python"
                if py_dest.exists():
                    shutil.move(str(py_dest), str(backup / "python"))
                shutil.copytree(python_runtime, py_dest)

            if run_register:
                reg = dest / "weasel-native-register.exe"
                proc = subprocess.run(
                    [str(reg), "update-tray-vm"],
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                )
                output = (proc.stdout or "") + (proc.stderr or "")
                print(output, end="")
                log_path.write_text(output, encoding="utf-8")
                if proc.returncode != 0:
                    # The log is in a folder that is removed afterwards, so the reason travels with the error.
                    reason = " ".join(output.split())
                    raise RuntimeError(f"Rust tray registration returned exit {proc.returncode}: {reason}")
            done_line = f"Installed verified update. Previous binaries: {backup}"
            print(done_line)
            with log_path.open("a", encoding="utf-8") as log:
                log.write(done_line + "\n")
        except Exception:
            for name in reversed(saved):
                current = dest / name
                if current.exists():
                    shutil.move(str(current), str(backup / f"{name}.failed"))
                backup_copy = backup / name
                if backup_copy.exists():
                    shutil.move(str(backup_copy), str(current))
            for name in replacements:
                staged = dest / f"{name}.update-new"
                if staged.exists():
                    shutil.move(str(staged), str(backup / f"{name}.update-new"))
            raise
    except Exception as error:
        with log_path.open("a", encoding="utf-8") as log:
            log.write(f"ERROR: {error}\n")
        raise
    return backup


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Update installed Weasel Rust machine binaries.")
    parser.add_argument("--package-root", dest="package_root", required=True)
    parser.add_argument("--previous-manifest", dest="previous_manifest", required=True)
    parser.add_argument("--python-runtime", dest="python_runtime", default=None)
    args = parser.parse_args(argv)

    if not win_utils.is_admin():
        raise RuntimeError("This step requires Administrator.")

    package = Path(args.package_root).resolve()
    previous_manifest = win_utils.load_json(Path(args.previous_manifest))
    py_runtime = Path(args.python_runtime).resolve() if args.python_runtime else None
    program = win_utils.program_dir()
    update_installation(package, program, previous_manifest, python_runtime=py_runtime)
    if (program / "python" / "python.exe").is_file():
        release_update.register_tasks(program)
    run_value = enable_rust_user.read_run_value()
    if run_value and "start-rust-server.ps1" in run_value.lower():
        enable_rust_user.set_run_value(enable_rust_user.expected_run_value(program))
    return 0


if __name__ == "__main__":
    sys.exit(main())
