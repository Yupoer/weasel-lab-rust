"""Enable, persist at sign-in, or remove the Weasel Rust keyboard entry for the current user."""

from __future__ import annotations

import argparse
import copy
import json
import os
import subprocess
import sys
import winreg
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
RUN_NAME = "WeaselRustLab"
CLASS_GUID = "{60D6A742-DE98-458D-979A-DCEFF2207B8D}"
PROFILE_GUID = "{588FFC69-1E4C-4E11-9142-82C6594D1051}"
TIP = f"0404:{CLASS_GUID}{PROFILE_GUID}"
API_TIP = f"0x{TIP}"


def has_tip(state: dict[str, Any]) -> bool:
    for lang in state.get("Languages", []):
        for entry in lang.get("Tips", []):
            if entry.lower() == TIP.lower():
                return True
    return False


def confirm_originals(before: dict[str, Any], after: dict[str, Any]) -> None:
    baseline = json.dumps(before, sort_keys=True, separators=(",", ":"))
    filtered = copy.deepcopy(after)
    for lang in filtered.get("Languages", []):
        lang["Tips"] = [entry for entry in lang.get("Tips", []) if entry.lower() != TIP.lower()]
    current = json.dumps(filtered, sort_keys=True, separators=(",", ":"))
    if current != baseline:
        raise RuntimeError("Existing Windows languages, keyboard order, or default changed.")


def expected_run_value(program_root: Path) -> str:
    conhost = win_utils.windir() / "System32" / "conhost.exe"
    python_exe = win_utils.find_python(program_root)
    starter = program_root / "start_rust_server.py"
    return f'"{conhost}" --headless "{python_exe}" "{starter}"'


def is_owned_run_value(value: str, current_expected: str) -> bool:
    if value == current_expected:
        return True
    lower = value.lower()
    return "weaselrustlab" in lower and ("start-rust-server.ps1" in lower or "start_rust_server.py" in lower)


def read_run_value() -> str | None:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_READ) as key:
            val, _ = winreg.QueryValueEx(key, RUN_NAME)
            return str(val)
    except FileNotFoundError:
        return None


def set_run_value(value: str) -> None:
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
        winreg.SetValueEx(key, RUN_NAME, 0, winreg.REG_SZ, value)


def delete_run_value() -> None:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.DeleteValue(key, RUN_NAME)
    except FileNotFoundError:
        pass


def run_starter(program_root: Path) -> None:
    python_exe = win_utils.find_python(program_root)
    starter = program_root / "start_rust_server.py"
    proc = subprocess.run([str(python_exe), str(starter)])
    if proc.returncode != 0:
        raise RuntimeError(f"start_rust_server.py failed (exit {proc.returncode}).")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Manage Weasel Rust user keyboard and startup.")
    parser.add_argument(
        "--action",
        choices=["Enable", "Persist", "Undo"],
        default="Enable",
    )
    args = parser.parse_args(argv)

    win_utils.ensure_interactive_user()
    program_root = win_utils.program_dir()
    data_root = win_utils.user_data_root()
    before_path = data_root / "user-input-before.json"
    run_value = expected_run_value(program_root)

    if args.action == "Enable":
        before = win_utils.read_user_input_state()
        tags = [lang["Tag"] for lang in before["Languages"]]
        if "zh-Hant-TW" not in tags:
            raise RuntimeError("Expected existing Traditional Chinese (Taiwan).")
        receipt = before_path.is_file()
        if has_tip(before):
            if not receipt:
                raise RuntimeError(
                    "The Rust TIP is in the user list but no receipt records the previous state; inspect actual state before retrying."
                )
            run_starter(program_root)
            print("Rust keyboard is already in the list; the server is running.")
            return 0
        if not receipt:
            win_utils.write_json_atomic(before_path, before)
        run_starter(program_root)
        if not win_utils.install_layout_or_tip(API_TIP, 0):
            raise RuntimeError("Windows did not add the Rust keyboard.")
        after = win_utils.read_user_input_state()
        if not has_tip(after):
            raise RuntimeError("Rust TIP is missing from the user list after installation.")
        try:
            confirm_originals(before, after)
        except Exception:
            win_utils.install_layout_or_tip(API_TIP, 1)
            raise
        print("Rust keyboard was added; the previous keyboard order and default are unchanged.")
        return 0

    if args.action == "Persist":
        if not has_tip(win_utils.read_user_input_state()):
            raise RuntimeError("Rust TIP is not enabled for this user.")
        current = read_run_value()
        if current and not is_owned_run_value(current, run_value):
            raise RuntimeError("Another startup entry already uses this name.")
        set_run_value(run_value)
        if read_run_value() != run_value:
            raise RuntimeError("Could not verify Rust user startup.")
        print("Rust server will start hidden for the signed-in user after sign-in.")
        return 0

    # Undo
    current = read_run_value()
    if current and is_owned_run_value(current, run_value):
        delete_run_value()
    username = os.environ.get("USERNAME", "")
    if username:
        win_utils.delete_scheduled_task(f"WeaselRustServer-{username}")
    if has_tip(win_utils.read_user_input_state()):
        if not win_utils.install_layout_or_tip(API_TIP, 1):
            raise RuntimeError("Switch to the old keyboard before retrying the Rust-only removal.")
    if before_path.is_file():
        before = win_utils.load_json(before_path)
        confirm_originals(before, win_utils.read_user_input_state())
    print("Rust startup and user keyboard entry removed; the previous default and data are unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
