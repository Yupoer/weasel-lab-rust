"""Installs a release package on this computer, updates it through the SYSTEM task, and removes it.

Run only on a disposable administrator machine (the CI runner): it installs into Program Files and
creates a local user. `--layout` is the release folder new_rust_release.py builds.
"""

from __future__ import annotations

import argparse
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

LAYOUT_USER = "weaseltest"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--layout", required=True)
    layout = Path(parser.parse_args().layout).resolve()
    sys.path.insert(0, str(layout / "installer"))
    import win_utils

    program = win_utils.program_dir()
    assert os.environ.get("CI") and not program.exists(), "only for a disposable CI machine without Weasel Rust"
    python_runtime = layout / "python"
    work = Path(tempfile.mkdtemp(prefix="weasel-e2e-"))
    schtasks = str(win_utils.windir() / "System32" / "schtasks.exe")

    def run(*command: str) -> None:
        print("+", " ".join(command), flush=True)
        subprocess.run(command, check=True)

    # Version 2 differs from the installed one in its programs, as a real release does.
    newer = work / "newer"
    shutil.copytree(layout / "package", newer)
    for name in (r"x64\weasel_rust_tip.dll", "weasel-native-server.exe"):
        with (newer / name).open("ab") as f:
            f.write(b"next release")
    info = win_utils.load_json(newer / "version.json")
    info["version"] = "v999.0.0"
    win_utils.write_json_atomic(newer / "version.json", info)
    manifest = [
        {"Path": e["Path"], "Hash": win_utils.sha256_file(newer / e["Path"])}
        for e in win_utils.load_json(newer / "install-manifest.json")
    ]
    win_utils.write_json_atomic(newer / "install-manifest.json", manifest)
    archive = work / "update.zip"
    with zipfile.ZipFile(archive, "w") as zf:
        for path in newer.rglob("*"):
            zf.write(path, path.relative_to(newer).as_posix())
    feed = work / "update.json"

    def publish(sha256: str) -> None:
        win_utils.write_json_atomic(feed, {"version": "v999.0.0", "url": archive.as_uri(), "sha256": sha256})

    run(
        str(python_runtime / "python.exe"), str(layout / "installer" / "install_rust_machine.py"),
        "--package-root", str(layout / "package"), "--python-runtime", str(python_runtime),
    )
    installed_info = win_utils.load_json(program / "version.json")
    old_version = installed_info["version"]
    assert installed_info["feed"].startswith("https://github.com/"), installed_info
    # Only an administrator can redirect the feed; the test does so to serve its own release.
    win_utils.write_json_atomic(program / "version.json", {"version": old_version, "feed": feed.as_uri()})

    # At most 14 characters: `net user` stops to ask about longer passwords.
    password = "Aa1!" + secrets.token_urlsafe(7)
    run("net", "user", LAYOUT_USER, password, "/add")

    def run_task_as_standard_user() -> None:
        script = (
            f"$p = ConvertTo-SecureString '{password}' -AsPlainText -Force; "
            f"$c = New-Object PSCredential('{LAYOUT_USER}', $p); "
            f"$x = Start-Process '{schtasks}' -ArgumentList '/Run','/TN','WeaselRustApplyUpdate' "
            "-Credential $c -WorkingDirectory $env:SystemRoot -Wait -PassThru; exit $x.ExitCode"
        )
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script], check=True)

    def wait_for_result(previous: int) -> dict:
        state_path = program / "update-state.json"
        for _ in range(180):
            time.sleep(1)
            if state_path.is_file():
                state = win_utils.load_json(state_path)
                if state["phase"] != "updating" and state["updated_at"] > previous:
                    print(state, flush=True)
                    return state
        raise AssertionError("the update task did not finish")

    def hashes(package: Path) -> dict[str, str]:
        return {e["Path"]: win_utils.sha256_file(package / e["Path"]) for e in manifest if e["Path"] != "version.json"}

    # A download that does not match must leave the installed version alone.
    publish("0" * 64)
    run_task_as_standard_user()
    state = wait_for_result(0)
    assert state["phase"] == "failed" and old_version in state["message"], state
    assert hashes(program) == hashes(layout / "package"), "a refused update changed installed files"

    time.sleep(2)
    publish(win_utils.sha256_file(archive))
    run_task_as_standard_user()
    state = wait_for_result(state["updated_at"])
    assert state["phase"] == "updated" and state["installed_short"] == "v999.0.0", state
    assert hashes(program) == hashes(newer), "installed files differ from the update package"
    assert win_utils.load_json(program / "version.json")["version"] == "v999.0.0"

    code = subprocess.run(
        [str(python_runtime / "python.exe"), str(program / "uninstall_weasel_rust.py"), "--machine"]
    ).returncode
    assert code in (0, 3010), f"uninstall exit {code}"
    assert not win_utils.scheduled_task_exists("WeaselRustApplyUpdate")
    assert not win_utils.scheduled_task_exists("WeaselRustRestart")
    print("e2e: refused a bad download, updated through the SYSTEM task started by a standard user, removed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
