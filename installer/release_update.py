"""Updates an installation made from a published release. No git, compiler or system Python needed.

check    (signed-in user)  reads the release feed and records what it found.
request  (signed-in user)  asks the elevated task to install the latest release.
auto     (signed-in user)  the daily run: check, then request unless automatic installation is off.
apply    (SYSTEM task)     downloads the update package into Program Files, verifies it, installs it
                           and restarts the server. It takes no input from users, so any user may start it.

version.json beside the program names the installed version and the feed. Only administrators can change it.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import time
import zipfile
from pathlib import Path, PurePosixPath

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

APPLY_TASK = "WeaselRustApplyUpdate"
RESTART_TASK = "WeaselRustRestart"
# Registered by enable_auto_update.py on a computer that builds from source; that updater then owns updates.
SOURCE_TASK = "WeaselRustAutoUpdate"
# Everyone who uses this computer may start the update; only SYSTEM and Administrators may change it.
APPLY_TASK_SDDL = "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;BU)"


def parse_version(text: str) -> tuple[int, ...] | None:
    """"v0.1.10" -> (0, 1, 10); None for a local build ("dev")."""
    parts = text.removeprefix("v").split(".")
    return tuple(int(p) for p in parts) if all(p.isdigit() for p in parts) else None


def is_newer(candidate: str, installed: str) -> bool:
    new, old = parse_version(candidate), parse_version(installed)
    return new is not None and old is not None and new > old


def write_state(path: Path, phase: str, percent: int, message: str, installed: str, latest: str = "") -> None:
    win_utils.write_json_atomic(
        path,
        {
            "phase": phase,
            "percent": percent,
            "message": message,
            "installed_short": installed,
            "remote_short": latest or installed,
            "behind": 1 if phase == "available" else 0,
            "branch": "release",
            "updated_at": int(time.time()),
        },
    )


def fetch(url: str, dest: Path) -> None:
    # curl.exe ships with Windows 10 1803+ and uses the Windows certificate store, which fills on demand.
    curl = win_utils.windir() / "System32" / "curl.exe"
    proc = subprocess.run(
        [str(curl), "--fail", "--location", "--silent", "--show-error", "--retry", "3",
         "--connect-timeout", "20", "--max-time", "900", "--output", str(dest), url],
        capture_output=True,
        text=True,
        errors="replace",
        creationflags=win_utils.CREATE_NO_WINDOW,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"下載失敗（{proc.stderr.strip() or proc.returncode}）")


def read_feed(url: str, work: Path) -> dict[str, str]:
    target = work / "update.json"
    fetch(url, target)
    feed = win_utils.load_json(target)
    if parse_version(str(feed.get("version", ""))) is None or not feed.get("url") or not feed.get("sha256"):
        raise RuntimeError("更新資訊格式不正確")
    return feed


def check(program: Path, state_path: Path) -> str:
    """Records whether a newer release exists and returns the recorded phase."""
    info = win_utils.load_json(program / "version.json")
    installed = str(info["version"])
    write_state(state_path, "checking", 5, "正在檢查更新…", installed)
    work = state_path.parent / "update-check"
    try:
        work.mkdir(parents=True, exist_ok=True)
        latest = str(read_feed(str(info["feed"]), work)["version"])
    except Exception as error:
        write_state(state_path, "failed", -1, f"檢查更新失敗：{error}", installed)
        return "failed"
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if is_newer(latest, installed):
        write_state(state_path, "available", 100, f"有新版本 {latest}", installed, latest)
        return "available"
    write_state(state_path, "up_to_date", 100, f"已安裝版本 {installed}（最新）", installed)
    return "up_to_date"


def request(program: Path, state_path: Path) -> int:
    installed = str(win_utils.load_json(program / "version.json")["version"])
    write_state(state_path, "updating", 5, "準備下載更新…", installed)
    schtasks = win_utils.windir() / "System32" / "schtasks.exe"
    proc = subprocess.run(
        [str(schtasks), "/Run", "/TN", APPLY_TASK], capture_output=True, creationflags=win_utils.CREATE_NO_WINDOW
    )
    if proc.returncode != 0:
        write_state(state_path, "failed", -1, "無法啟動更新工作，請重新執行安裝程式修復", installed)
        return 1
    return 0


def extract_package(archive: Path, dest: Path) -> None:
    with zipfile.ZipFile(archive) as zf:
        for name in zf.namelist():
            parts = PurePosixPath(name.replace("\\", "/")).parts
            if not parts or parts[0] == "/" or ".." in parts or ":" in name:
                raise RuntimeError(f"更新檔含有不允許的路徑：{name}")
        zf.extractall(dest)


def install(package: Path, previous_manifest: Path) -> None:
    # The new package's own updater runs, so a release that adds a file knows how to install it.
    proc = subprocess.run(
        [sys.executable, "-B", str(package / "update_rust_machine.py"),
         "--package-root", str(package), "--previous-manifest", str(previous_manifest)],
        capture_output=True,
        text=True,
        errors="replace",
        creationflags=win_utils.CREATE_NO_WINDOW,
    )
    if proc.returncode != 0:
        lines = (proc.stderr or proc.stdout or "").strip().splitlines()
        raise RuntimeError(lines[-1] if lines else f"安裝程式結束代碼 {proc.returncode}")


def restart_server() -> bool:
    schtasks = win_utils.windir() / "System32" / "schtasks.exe"
    proc = subprocess.run(
        [str(schtasks), "/Run", "/TN", RESTART_TASK], capture_output=True, creationflags=win_utils.CREATE_NO_WINDOW
    )
    return proc.returncode == 0


def apply(program: Path) -> int:
    state_path = program / "update-state.json"
    info = win_utils.load_json(program / "version.json")
    installed = str(info["version"])
    updates = program / "updates"
    latest = ""
    try:
        shutil.rmtree(updates, ignore_errors=True)
        updates.mkdir()
        write_state(state_path, "updating", 10, "正在檢查更新…", installed)
        feed = read_feed(str(info["feed"]), updates)
        latest = str(feed["version"])
        if not is_newer(latest, installed):
            write_state(state_path, "up_to_date", 100, f"已安裝版本 {installed}（最新）", installed)
            return 0

        write_state(state_path, "updating", 20, f"正在下載 {latest}…", installed, latest)
        archive = updates / "update.zip"
        fetch(str(feed["url"]), archive)
        if win_utils.sha256_file(archive).lower() != str(feed["sha256"]).lower():
            raise RuntimeError("下載的檔案雜湊不符")

        package = updates / "package"
        extract_package(archive, package)
        if str(win_utils.load_json(package / "version.json")["version"]) != latest:
            raise RuntimeError("更新檔版本與更新資訊不符")

        previous = []
        for entry in win_utils.load_json(package / "install-manifest.json"):
            current = program / entry["Path"]
            previous.append(
                {"Path": entry["Path"], "Hash": win_utils.sha256_file(current) if current.is_file() else None}
            )
        previous_path = updates / "installed-manifest.json"
        win_utils.write_json_atomic(previous_path, previous)

        write_state(state_path, "updating", 70, f"正在安裝 {latest}…", installed, latest)
        install(package, previous_path)

        note = "" if restart_server() else "，重新登入後生效"
        write_state(state_path, "updated", 100, f"已安裝版本 {latest}{note}", latest)
        return 0
    except Exception as error:
        write_state(state_path, "failed", -1, f"更新失敗：{error}（目前版本仍是 {installed}）", installed, latest)
        return 1
    finally:
        shutil.rmtree(updates, ignore_errors=True)
        for old in sorted(program.glob("rollback-*"), reverse=True)[3:]:
            shutil.rmtree(old, ignore_errors=True)


def register_tasks(program: Path) -> None:
    """Called by the elevated machine install and update steps."""
    if win_utils.scheduled_task_exists(SOURCE_TASK):
        return
    win_utils.register_scheduled_task(
        name=APPLY_TASK,
        execute=str(program / "python" / "python.exe"),
        arguments=f'-B "{program / "release_update.py"}" apply',
        user_id="S-1-5-18",
        logon_type=None,
        run_level="HighestAvailable",
        security_descriptor=APPLY_TASK_SDDL,
        description="Installs the latest published Weasel Rust release.",
    )
    conhost = win_utils.windir() / "System32" / "conhost.exe"
    win_utils.register_scheduled_task(
        name=RESTART_TASK,
        execute=str(conhost),
        arguments=f'--headless "{program / "weasel-native-server.exe"}" --restart',
        group_id="S-1-5-32-545",
        description="Restarts the Weasel Rust server after an update.",
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Update Weasel Rust from its published releases.")
    parser.add_argument("action", choices=["check", "request", "auto", "apply"])
    action = parser.parse_args(argv).action

    program = win_utils.program_dir()
    if action == "apply":
        return apply(program)

    user_root = win_utils.user_data_root()
    state_path = user_root / "update-state.json"
    if action == "request":
        return request(program, state_path)
    phase = check(program, state_path)
    if action == "auto" and phase == "available" and not (user_root / "auto-update-disabled").is_file():
        return request(program, state_path)
    return 1 if phase == "failed" else 0


if __name__ == "__main__":
    sys.exit(main())
