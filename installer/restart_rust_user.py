"""Pause TIP, verify dictionary locks, or restart the signed-in user's Weasel Rust server."""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wt
import re
import subprocess
import sys
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402


class _GUID(ctypes.Structure):
    _fields_ = [
        ("Data1", wt.DWORD),
        ("Data2", wt.WORD),
        ("Data3", wt.WORD),
        ("Data4", ctypes.c_ubyte * 8),
    ]

    @classmethod
    def from_str(cls, text: str) -> "_GUID":
        u = uuid.UUID(text)
        b = u.bytes_le
        return cls.from_buffer_copy(b)


def pause_tip() -> None:
    ole32 = ctypes.windll.ole32
    CLSCTX_INPROC_SERVER = 1
    COINIT_APARTMENTTHREADED = 2

    clsid_mgr = _GUID.from_str("33c53a50-f456-4884-b049-85fd643ecfed")
    iid_mgr = _GUID.from_str("71c6e74c-0f28-11d8-a82a-00065b84435c")
    clsid_tip = _GUID.from_str("60d6a742-de98-458d-979a-dceff2207b8d")
    guid_profile = _GUID.from_str("588ffc69-1e4c-4e11-9142-82c6594d1051")

    hr_init = ole32.CoInitializeEx(None, COINIT_APARTMENTTHREADED)
    com_initialized = hr_init in (0, 1)
    try:
        unk = ctypes.c_void_p()
        hr = ole32.CoCreateInstance(
            ctypes.byref(clsid_mgr),
            None,
            CLSCTX_INPROC_SERVER,
            ctypes.byref(iid_mgr),
            ctypes.byref(unk),
        )
        if hr < 0:
            raise ctypes.WinError(hr)
        try:
            vtable = ctypes.cast(unk, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
            # IUnknown: 0=QI, 1=AddRef, 2=Release; ITfInputProcessorProfileMgr: 3=Activate, 4=Deactivate
            deactivate_fn = ctypes.WINFUNCTYPE(
                ctypes.c_long,
                ctypes.c_void_p,
                wt.DWORD,
                wt.WORD,
                ctypes.POINTER(_GUID),
                ctypes.POINTER(_GUID),
                ctypes.c_void_p,
                wt.DWORD,
            )(vtable[4])
            hr = deactivate_fn(
                unk,
                1,
                0x0404,
                ctypes.byref(clsid_tip),
                ctypes.byref(guid_profile),
                None,
                0x20000000,
            )
            if hr < 0:
                raise ctypes.WinError(hr)
        finally:
            release_fn = ctypes.WINFUNCTYPE(wt.ULONG, ctypes.c_void_p)(vtable[2])
            release_fn(unk)
    finally:
        if com_initialized:
            ole32.CoUninitialize()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Pause, check locks, or restart the Weasel Rust server.")
    parser.add_argument("--action", choices=["Pause", "Check", "Restart"], default="Check")
    args = parser.parse_args(argv)

    _, session = win_utils.ensure_interactive_user()
    program_root = win_utils.program_dir()
    user_dir = win_utils.user_data_root() / "runtime" / "user"

    if args.action == "Pause":
        pause_tip()
        print("Requested temporary Rust deactivation; keyboard registration and default were untouched.")
        return 0

    owner = user_dir.parent / ".weasel-rust-owner"
    if not owner.is_file() or owner.read_text(encoding="utf-8-sig").strip() != "weasel-rust-v1":
        raise RuntimeError("Unexpected Rust Rime data root.")

    locks: list[win_utils.WinFileLock] = []
    try:
        for db in user_dir.glob("*.userdb"):
            if not db.is_dir():
                continue
            lock_file = db / "LOCK"
            if lock_file.is_file():
                lock = win_utils.WinFileLock(lock_file)
                lock.acquire()
                locks.append(lock)
        print(f"Acquired all {len(locks)} Rust dictionary locks.")

        if args.action == "Restart":
            servers = win_utils.list_processes("weasel-native-server.exe", session_id=session)
            if len(servers) > 1:
                raise RuntimeError("Unexpected multiple Rust server processes.")
            if servers:
                server = servers[0]
                home = Path(server.image_path).parent
                is_direct = str(home).lower() == str(program_root).lower()
                is_rollback = str(home.parent).lower() == str(program_root).lower() and bool(
                    re.match(r"^rollback-\d{8}-\d{6}$", home.name)
                )
                if not (is_direct or is_rollback):
                    raise RuntimeError("Unexpected active Rust server path.")
                win_utils.stop_process(server.pid, timeout_s=5.0)
    finally:
        for lock in locks:
            lock.release()

    if args.action == "Restart":
        python_exe = win_utils.find_python(program_root)
        proc = subprocess.run([str(python_exe), str(program_root / "start_rust_server.py")])
        return proc.returncode
    return 0


if __name__ == "__main__":
    sys.exit(main())
