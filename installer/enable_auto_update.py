"""One-time setup for unattended Weasel Rust updates (requires Administrator)."""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402


def git_output(cwd: Path, args: list[str]) -> str:
    proc = subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, errors="replace")
    return proc.stdout.strip() if proc.returncode == 0 else ""


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Register or remove Weasel Rust auto-update scheduled tasks.")
    parser.add_argument("--repository", default=None)
    parser.add_argument("--branch", default=None)
    parser.add_argument("--remove", action="store_true")
    args = parser.parse_args(argv)

    if not win_utils.is_admin():
        raise RuntimeError("Run this in an administrator terminal.")
    user, _ = win_utils.ensure_interactive_user()

    if args.remove:
        for name in ("WeaselRustAutoUpdate", "WeaselRustRestart"):
            win_utils.delete_scheduled_task(name)
        print("Auto-update tasks removed.")
        return 0

    program = win_utils.program_dir()
    if not (program / "weasel-native-server.exe").is_file():
        raise RuntimeError(f"Weasel Rust is not installed at {program}.")

    repository = args.repository or git_output(ROOT, ["remote", "get-url", "origin"])
    branch = args.branch or git_output(ROOT, ["rev-parse", "--abbrev-ref", "HEAD"])
    if not repository or not branch or branch == "HEAD":
        raise RuntimeError(
            "Pass --repository <git URL> and --branch <name>; they cannot be read from this copy of the scripts."
        )

    auto_root = win_utils.user_data_root() / "auto-update"
    source = auto_root / "src"
    # An elevated task runs scripts from here, so an empty folder left by a failed run still needs the ACL.
    if not auto_root.exists() or not any(auto_root.iterdir()):
        auto_root.mkdir(parents=True, exist_ok=True)
        user_sid = win_utils.current_user_sid()
        win_utils.set_private_acl(
            auto_root,
            [
                "*S-1-5-32-544:(OI)(CI)F",
                "*S-1-5-18:(OI)(CI)F",
                f"*{user_sid}:(OI)(CI)RX",
            ],
            owner="*S-1-5-32-544",
        )

    env = os.environ.copy()
    env["GIT_TERMINAL_PROMPT"] = "0"
    if not (source / ".git").exists():
        proc = subprocess.run(["git", "clone", "--quiet", "--branch", branch, repository, str(source)], env=env)
        if proc.returncode != 0:
            raise RuntimeError(f"git clone failed for {repository} ({branch}).")

    config_path = auto_root / "config.json"
    installed = ""
    if config_path.is_file():
        installed = str(win_utils.load_json(config_path).get("InstalledCommit") or "")
    win_utils.write_json_atomic(
        config_path,
        {
            "Repository": repository,
            "Branch": branch,
            "Source": str(source),
            "InstalledCommit": installed,
        },
    )

    conhost = win_utils.windir() / "System32" / "conhost.exe"
    python_exe = win_utils.find_python(program)
    updater_script = source / "installer" / "auto_update.py"

    win_utils.register_scheduled_task(
        name="WeaselRustAutoUpdate",
        execute=str(conhost),
        arguments=f'--headless "{python_exe}" "{updater_script}"',
        user_id=user,
        description="Updates Weasel Rust from its git repository at sign-in.",
        run_level="HighestAvailable",
        at_logon_user=user,
        delay="PT1M",
        execution_limit="PT1H",
        start_when_available=True,
    )
    win_utils.register_scheduled_task(
        name="WeaselRustRestart",
        execute=str(conhost),
        arguments=f'--headless "{program / "weasel-native-server.exe"}" --restart',
        user_id=user,
        description="Restarts the Weasel Rust server after an update.",
        run_level="LeastPrivilege",
        execution_limit="PT1H",
        start_when_available=True,
    )
    print(f"Auto-update enabled for {user} from {repository} ({branch}). Source: {source}")
    print("It runs one minute after each sign-in; run it now with: schtasks /run /tn WeaselRustAutoUpdate")
    return 0


if __name__ == "__main__":
    sys.exit(main())
