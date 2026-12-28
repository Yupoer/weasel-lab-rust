"""Remove Weasel Rust from this PC while preserving user dictionaries, settings, and logs.

Exit codes (consumed by settings.rs):
  0    removed completely
  3010 removed; in-use files scheduled for deletion at next reboot
  1223 UAC prompt declined
  1    failed
"""

from __future__ import annotations

import argparse
import datetime
import shutil
import subprocess
import sys
import winreg
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

TIP_CLSID_KEY = r"SOFTWARE\Classes\CLSID\{60D6A742-DE98-458D-979A-DCEFF2207B8D}"


def write_log(log_path: Path, message: str) -> None:
    log_path.parent.mkdir(parents=True, exist_ok=True)
    with log_path.open("a", encoding="utf-8") as f:
        f.write(f"{win_utils.now_stamp()} {message}\n")


def clsid_exists() -> bool:
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, TIP_CLSID_KEY):
            return True
    except FileNotFoundError:
        return False


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Uninstall Weasel Rust.")
    parser.add_argument("--machine", action="store_true")
    args = parser.parse_args(argv)

    program = win_utils.program_dir()
    user_root = win_utils.user_data_root()
    log_path = user_root / "logs" / "uninstall.log"

    try:
        if not args.machine:
            write_log(log_path, "user step")
            enable_script = HERE / "enable_rust_user.py"
            if enable_script.is_file():
                proc = subprocess.run(
                    [sys.executable, str(enable_script), "--action", "Undo"],
                    capture_output=True,
                    text=True,
                    errors="replace",
                    creationflags=win_utils.CREATE_NO_WINDOW,
                )
                for line in ((proc.stdout or "") + (proc.stderr or "")).splitlines():
                    if line.strip():
                        write_log(log_path, f"Undo: {line}")
            server = program / "weasel-native-server.exe"
            if server.is_file():
                subprocess.run(
                    [str(server), "--exit"],
                    capture_output=True,
                    creationflags=win_utils.CREATE_NO_WINDOW,
                )
            code = win_utils.run_elevated(
                Path(sys.executable).resolve(),
                [str(Path(__file__).resolve()), "--machine"],
                hidden=True,
            )
            write_log(log_path, f"machine step exit {code}")
            if code in (0, 3010):
                (user_root / "user-input-before.json").unlink(missing_ok=True)
            return code

        write_log(log_path, "machine step")
        if not win_utils.is_admin():
            raise RuntimeError("The machine step requires Administrator.")

        for name in ("WeaselRustApplyUpdate", "WeaselRustAutoUpdate", "WeaselRustRestart"):
            win_utils.delete_scheduled_task(name)

        if clsid_exists():
            reg = program / "weasel-native-register.exe"
            proc = subprocess.run(
                [str(reg), "unregister-vm"],
                capture_output=True,
                text=True,
                creationflags=win_utils.CREATE_NO_WINDOW,
            )
            write_log(log_path, ((proc.stdout or "") + (proc.stderr or "")).strip())
            if proc.returncode != 0:
                raise RuntimeError(f"unregister-vm returned exit {proc.returncode}.")

        leftover = Path(f"{program}.delete-{datetime.datetime.now().strftime('%Y%m%d%H%M%S')}")
        moved: list[Path] = []
        if program.exists():
            for path in sorted(program.rglob("*"), reverse=True):
                if path.is_file() or path.is_symlink():
                    try:
                        path.unlink()
                    except OSError:
                        leftover.mkdir(parents=True, exist_ok=True)
                        aside = leftover / f"{len(moved)}-{path.name}"
                        shutil.move(str(path), str(aside))
                        moved.append(aside)
                        write_log(log_path, f"in use, deletes at restart: {path}")
            shutil.rmtree(program, ignore_errors=False)

        if not moved:
            write_log(log_path, "removed")
            return 0
        for path in [*moved, leftover]:
            win_utils.move_file_delete_on_reboot(path)
        write_log(log_path, f"removed; {len(moved)} files delete at restart")
        return 3010
    except Exception as error:
        write_log(log_path, f"failed: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
