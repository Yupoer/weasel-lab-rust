"""Stage Rime shared and user data into %LOCALAPPDATA%\\WeaselRustLab\\runtime."""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

LAB_MARKER = "{8089EBCF-BBAD-4B83-B260-6230F9671D2C}"


def confirm_copy(src: Path, dst: Path) -> int:
    src_files = [p for p in src.rglob("*") if p.is_file()]
    dst_files = [p for p in dst.rglob("*") if p.is_file()]
    if len(src_files) != len(dst_files):
        raise RuntimeError(f"Backup file count mismatch: {src}")
    for file in src_files:
        rel = file.relative_to(src)
        if win_utils.sha256_file(file) != win_utils.sha256_file(dst / rel):
            raise RuntimeError(f"Backup content mismatch under {src}")
    return len(src_files)


def assert_databases_unlocked(user_dir: Path) -> None:
    for db in user_dir.glob("*.userdb"):
        if not db.is_dir():
            continue
        lock_file = db / "LOCK"
        if not lock_file.is_file():
            continue
        lock = win_utils.WinFileLock(lock_file)
        lock.acquire()
        lock.release()


def invoke_legacy_maintenance(expected_pid: int, command: int) -> None:
    kernel32 = ctypes.windll.kernel32
    PIPE_READMODE_MESSAGE = 0x2
    SECURITY_SQOS_PRESENT = 0x00100000
    SECURITY_IDENTIFICATION = 0x00010000

    username = os.environ.get("USERNAME", "")
    pipe_path = rf"\\.\pipe\{username}\WeaselLabNamedPipe"
    if not kernel32.WaitNamedPipeW(pipe_path, 3000):
        raise ctypes.WinError()
    handle = kernel32.CreateFileW(
        pipe_path,
        win_utils.GENERIC_READ | win_utils.GENERIC_WRITE,
        0,
        None,
        win_utils.OPEN_EXISTING,
        SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
        None,
    )
    if handle == win_utils.INVALID_HANDLE_VALUE:
        raise ctypes.WinError()
    try:
        server_pid = wt.DWORD(0)
        if not kernel32.GetNamedPipeServerProcessId(handle, ctypes.byref(server_pid)) or int(server_pid.value) != expected_pid:
            raise RuntimeError("The pipe does not belong to the verified legacy server.")
        mode = wt.DWORD(PIPE_READMODE_MESSAGE)
        if not kernel32.SetNamedPipeHandleState(handle, ctypes.byref(mode), None, None):
            raise ctypes.WinError()
        packet = struct.pack("<III", command, 0, 0)
        written = wt.DWORD(0)
        if not kernel32.WriteFile(handle, packet, len(packet), ctypes.byref(written), None) or written.value != len(packet):
            raise RuntimeError("Failed to write legacy maintenance packet.")
        reply = ctypes.create_string_buffer(4)
        read = wt.DWORD(0)
        if not kernel32.ReadFile(handle, reply, 4, ctypes.byref(read), None) or read.value != 4:
            raise RuntimeError("The legacy server did not acknowledge the maintenance request.")
    finally:
        kernel32.CloseHandle(handle)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Stage Weasel Rust user Rime data.")
    parser.add_argument("--retry-incomplete", dest="retry_incomplete", action="store_true")
    parser.add_argument("--shared-source", dest="shared_source", default=None)
    parser.add_argument("--user-source", dest="user_source", default=None)
    args = parser.parse_args(argv)

    user_name, session = win_utils.ensure_interactive_user()

    lab_root = win_utils.program_files_64() / "WeaselLab"
    legacy = None
    if lab_root.is_dir():
        candidates = sorted(
            [d for d in lab_root.glob("weasel-lab-*") if d.is_dir() and (d / "WeaselLabServer.exe").is_file()],
            key=lambda d: d.name,
        )
        if candidates:
            legacy = candidates[-1]
    legacy_server = (legacy / "WeaselLabServer.exe") if legacy else None

    shared_source = args.shared_source
    user_source = args.user_source
    from_lab = not shared_source and legacy is not None
    if from_lab and legacy is not None:
        shared_source = str(legacy / "data")
        if not user_source:
            user_source = str(Path(os.environ["APPDATA"]) / "Rime-WeaselLab")
    if not shared_source:
        raise RuntimeError(
            "Weasel Lab is not installed. Pass --shared-source <directory with default.yaml and the schemas>."
        )

    src_shared = Path(shared_source).resolve()
    if not (src_shared / "default.yaml").is_file():
        raise RuntimeError(f"No default.yaml in {src_shared}")
    src_user = Path(user_source).resolve() if user_source and Path(user_source).exists() else None

    for source_dir in [src_shared, *([src_user] if src_user else [])]:
        if win_utils.has_any_reparse_point(source_dir):
            raise RuntimeError(f"Reparse point in the data source: {source_dir}")
        if from_lab:
            owner_marker = source_dir / ".weasel-lab-owner"
            if not owner_marker.is_file() or owner_marker.read_text(encoding="utf-8-sig").strip() != LAB_MARKER:
                raise RuntimeError(f"Unexpected Weasel Lab data layout at {source_dir}")

    root = win_utils.user_data_root()
    backup = root / "backup-maintenance"
    live = root / "runtime"
    if not win_utils.is_ntfs(root):
        raise RuntimeError("The data drive must use NTFS.")

    # An empty root is what a run that stopped before setting the ACL leaves behind.
    if root.exists() and (win_utils.is_reparse_point(root) or any(root.iterdir())):
        if (
            not args.retry_incomplete
            or win_utils.is_reparse_point(root)
            or backup.exists()
            or live.exists()
            or (root / "snapshot.json").exists()
        ):
            raise RuntimeError(f"Unexpected existing Rust data root; inspect it before retrying: {root}")
    else:
        root.mkdir(parents=True, exist_ok=True)
        user_sid = win_utils.current_user_sid()
        win_utils.set_private_acl(
            root,
            [
                f"*{user_sid}:(OI)(CI)F",
                "*S-1-5-18:(OI)(CI)F",
                "*S-1-5-32-544:(OI)(CI)F",
            ],
        )

    win_utils.run_robocopy(src_shared, backup / "shared")
    shared_count = confirm_copy(src_shared, backup / "shared")
    user_count = 0
    old_pid: int | None = None

    if src_user is not None:
        def get_legacy_servers() -> list[win_utils.ProcessInfo]:
            if legacy_server is None:
                return []
            return [
                p
                for p in win_utils.list_processes("WeaselLabServer.exe", session_id=session)
                if p.image_path.lower() == str(legacy_server).lower()
            ]

        old_servers = get_legacy_servers()
        deployers = win_utils.list_processes("WeaselLabDeployer.exe", session_id=session)
        if len(old_servers) > 1 or deployers:
            raise RuntimeError("Expected at most one signed-in Weasel Lab server and no active deployer.")

        if not old_servers:
            assert_databases_unlocked(src_user)
            win_utils.run_robocopy(src_user, backup / "user")
            user_count = confirm_copy(src_user, backup / "user")
        else:
            old = old_servers[0]
            old_pid = old.pid
            kernel32 = ctypes.windll.kernel32
            mutex = kernel32.CreateMutexW(None, True, "WeaselLabDeployerMutex")
            if not mutex:
                raise ctypes.WinError()
            if ctypes.GetLastError() == 183:  # ERROR_ALREADY_EXISTS
                kernel32.CloseHandle(mutex)
                raise RuntimeError("There is already a legacy deployment in progress.")
            try:
                invoke_legacy_maintenance(old.pid, 0x8009)
                assert_databases_unlocked(src_user)
                print("Legacy maintenance acknowledged and user database locks released.")
                win_utils.run_robocopy(src_user, backup / "user")
                user_count = confirm_copy(src_user, backup / "user")
                after = get_legacy_servers()
                if len(after) != 1 or after[0].pid != old.pid:
                    raise RuntimeError("Legacy server identity changed during the snapshot.")
            finally:
                kernel32.ReleaseMutex(mutex)
                kernel32.CloseHandle(mutex)
                invoke_legacy_maintenance(old.pid, 0x800A)
            after = get_legacy_servers()
            if len(after) != 1 or after[0].pid != old.pid:
                raise RuntimeError("Legacy server identity could not be confirmed after maintenance.")
    else:
        (backup / "user").mkdir(parents=True, exist_ok=True)

    win_utils.run_robocopy(backup / "shared", live / "shared")
    win_utils.run_robocopy(
        backup / "user",
        live / "user",
        ["/XD", str(backup / "user" / "sync"), "/XF", "installation.yaml", ".weasel-lab-owner"],
    )
    (live / "user").mkdir(parents=True, exist_ok=True)
    win_utils.write_text_atomic(live / ".weasel-rust-owner", "weasel-rust-v1")

    db_count = sum(1 for d in (live / "user").glob("*.userdb") if d.is_dir())
    receipt = {
        "User": user_name,
        "LegacyPid": old_pid,
        "SharedFilesVerified": shared_count,
        "UserFilesVerified": user_count,
        "UserDatabases": db_count,
        "Backup": str(backup),
        "Runtime": str(live),
    }
    win_utils.write_json_atomic(root / "snapshot.json", receipt)
    print(json.dumps(receipt, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
