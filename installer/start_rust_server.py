"""Start the Weasel Rust server for the current user and ensure its sign-in task is registered."""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

READY_PATTERN = re.compile(r"Weasel Rust server ready \(librime 1\.17\.0\)")


def ensure_signin_task(python_exe: Path) -> None:
    user = win_utils.current_user_name()
    username = os.environ.get("USERNAME", user.split("\\")[-1])
    task_name = f"WeaselRustServer-{username}"
    schtasks = win_utils.windir() / "System32" / "schtasks.exe"
    query = subprocess.run(
        [str(schtasks), "/Query", "/TN", task_name, "/XML"],
        capture_output=True,
        creationflags=win_utils.CREATE_NO_WINDOW,
    )
    script = Path(__file__).resolve()
    raw = query.stdout or b""
    decoded = raw.decode("utf-16" if b"\x00" in raw[:64] else "utf-8", errors="replace")
    registered = decoded.lower()
    needs_register = query.returncode != 0 or any(str(p).lower() not in registered for p in (python_exe, script))
    if not needs_register:
        return
    conhost = win_utils.windir() / "System32" / "conhost.exe"
    arguments = f'--headless "{python_exe}" "{script}"'
    try:
        win_utils.register_scheduled_task(
            name=task_name,
            execute=str(conhost),
            arguments=arguments,
            user_id=user,
            description="Starts the Weasel Rust server at sign-in.",
            run_level="LeastPrivilege",
            at_logon_user=user,
            execution_limit="PT5M",
        )
    except Exception as error:
        print(
            f"Warning: sign-in task not registered; the Run entry still starts the server later: {error}",
            file=sys.stderr,
        )


def main() -> int:
    program = HERE / "weasel-native-server.exe"
    engine = HERE / "rime.dll"
    data = win_utils.user_data_root() / "runtime"
    logs = win_utils.user_data_root() / "logs"
    session = win_utils.current_session_id()

    owner_file = data / ".weasel-rust-owner"
    if not owner_file.is_file() or owner_file.read_text(encoding="utf-8-sig").strip() != "weasel-rust-v1":
        raise RuntimeError("Unexpected Rust Rime data root.")

    python_exe = win_utils.find_python(HERE)

    servers = win_utils.list_processes("weasel-native-server.exe", session_id=session)
    if servers:
        if len(servers) != 1 or servers[0].image_path.lower() != str(program).lower():
            raise RuntimeError("Unexpected Rust server already running.")
        ensure_signin_task(python_exe)
        return 0

    logs.mkdir(parents=True, exist_ok=True)
    out_path = logs / "server.stdout"
    err_path = logs / "server.stderr"
    with out_path.open("wb") as out_file, err_path.open("wb") as err_file:
        proc = subprocess.Popen(
            [str(program), "--rime-dll", str(engine), "--data-root", str(data)],
            cwd=str(HERE),
            stdin=subprocess.DEVNULL,
            stdout=out_file,
            stderr=err_file,
            creationflags=win_utils.CREATE_NO_WINDOW,
        )
    # Wait for the server to start before running schtasks.exe so cold-boot Task Scheduler
    # queries never delay launching the IME server.
    for _ in range(40):
        exit_code = proc.poll()
        if exit_code is not None:
            raise RuntimeError(f"Rust server exited ({exit_code}); see {err_path}.")
        if out_path.is_file():
            content = out_path.read_text(encoding="utf-8", errors="replace")
            if READY_PATTERN.search(content):
                print(f"Rust server ready, PID {proc.pid}")
                ensure_signin_task(python_exe)
                return 0
        time.sleep(0.25)
    raise RuntimeError(f"Rust server has not signaled readiness; see {err_path}.")


if __name__ == "__main__":
    sys.exit(main())
