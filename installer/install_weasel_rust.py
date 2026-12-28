"""One-command install or upgrade of Weasel Rust for the signed-in user.

Supports bundling an embeddable Python runtime (--python-runtime): when the target PC has no
system Python 3.10+, installs the bundled Python silently under Program Files\\WeaselRustLab\\python
so end users need no prerequisites beyond Setup.exe.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402


def invoke_elevated_script(script_name: str, script_args: list[str], package: Path, log_name: str) -> None:
    python_exe = Path(sys.executable).resolve()
    script = HERE / script_name
    code = win_utils.run_elevated(python_exe, [str(script), *script_args], hidden=True)
    if code != 0:
        raise RuntimeError(f"Machine step failed (exit {code}); see {package / log_name}.")


def add_missing_files(src: Path, dst: Path) -> None:
    win_utils.run_robocopy(src, dst, ["/XC", "/XN", "/XO"])


def should_install_bundled_python(dest: Path, python_runtime: Path | None) -> bool:
    if python_runtime is None or not (python_runtime / "python.exe").is_file():
        return False
    if (dest / "python" / "python.exe").is_file():
        return True
    system_py = win_utils.find_system_python((3, 10), exclude_roots=[dest, python_runtime])
    return system_py is None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Install or upgrade Weasel Rust.")
    parser.add_argument("--package-root", dest="package_root", required=True)
    parser.add_argument("--shared-source", dest="shared_source", default=None)
    parser.add_argument("--user-source", dest="user_source", default=None)
    parser.add_argument("--model-source", dest="model_source", default=None)
    parser.add_argument("--python-runtime", dest="python_runtime", default=None)
    parser.add_argument("--step", choices=["All", "Machine", "Data", "User"], default="All")
    parser.add_argument("--no-startup", dest="no_startup", action="store_true")
    parser.add_argument("--log-file", dest="log_file", default=None)
    args = parser.parse_args(argv)

    log_path = Path(args.log_file) if args.log_file else None
    try:
        return _run(args)
    except Exception as error:
        message = f"{error}\n"
        if log_path is not None:
            log_path.parent.mkdir(parents=True, exist_ok=True)
            log_path.write_text(message, encoding="mbcs", errors="replace")
        print(message, file=sys.stderr, end="")
        return 1


def _run(args: argparse.Namespace) -> int:

    if win_utils.is_admin():
        raise RuntimeError("Run this as a normal (non-administrator) user; the machine step asks for elevation itself.")

    package = Path(args.package_root).resolve()
    dest = win_utils.program_dir()
    runtime = win_utils.user_data_root() / "runtime"
    python_runtime = Path(args.python_runtime).resolve() if args.python_runtime else None

    if args.step in ("All", "Machine"):
        install_py = should_install_bundled_python(dest, python_runtime)
        py_args = ["--python-runtime", str(python_runtime)] if install_py and python_runtime else []
        if not dest.exists():
            print("Machine step: approve the UAC prompt.")
            invoke_elevated_script(
                "install_rust_machine.py",
                ["--package-root", str(package), *py_args],
                package,
                "machine-install.log",
            )
        else:
            next_manifest = win_utils.load_json(package / "install-manifest.json")
            previous = [
                {
                    "Path": entry["Path"],
                    "Hash": win_utils.sha256_file(dest / entry["Path"])
                    if (dest / entry["Path"]).is_file()
                    else None,
                }
                for entry in next_manifest
            ]
            prev_by_path = {entry["Path"]: entry["Hash"] for entry in previous}
            changed = [entry for entry in next_manifest if entry["Hash"] != prev_by_path.get(entry["Path"])]
            needs_py = install_py and not (dest / "python" / "python.exe").is_file()
            if changed or needs_py:
                print("Machine step: the installed files differ from this package; approve the UAC prompt.")
                previous_path = package / "installed-manifest.json"
                win_utils.write_json_atomic(previous_path, previous)
                invoke_elevated_script(
                    "update_rust_machine.py",
                    [
                        "--package-root",
                        str(package),
                        "--previous-manifest",
                        str(previous_path),
                        *py_args,
                    ],
                    package,
                    "machine-update.log",
                )
            else:
                print(f"Machine step skipped: {dest} already matches this package.")

    if args.step in ("All", "Data"):
        if (runtime / ".weasel-rust-owner").is_file():
            print(f"Data step: {runtime} exists; adding only the files it lacks.")
            if args.shared_source:
                add_missing_files(Path(args.shared_source), runtime / "shared")
            if args.user_source:
                add_missing_files(Path(args.user_source), runtime / "user")
        else:
            cmd = [sys.executable, str(HERE / "stage_rust_user_data.py")]
            if args.shared_source:
                cmd.extend(["--shared-source", args.shared_source])
            if args.user_source:
                cmd.extend(["--user-source", args.user_source])
            proc = subprocess.run(cmd)
            if proc.returncode != 0:
                raise RuntimeError(f"Data step failed (exit {proc.returncode}).")
        if args.model_source:
            add_missing_files(Path(args.model_source), runtime / "shared")

    if args.step in ("All", "User"):
        server = dest / "weasel-native-server.exe"
        session = win_utils.current_session_id()
        stale_servers = [
            p
            for p in win_utils.list_processes("weasel-native-server.exe", session_id=session)
            if p.image_path.lower() != str(server).lower()
        ]
        if stale_servers:
            proc = subprocess.run(
                [str(server), "--restart"],
                creationflags=win_utils.CREATE_NO_WINDOW,
            )
            if proc.returncode != 0:
                raise RuntimeError(f"Restarting the Rust server failed (exit {proc.returncode}).")

        enable_script = HERE / "enable_rust_user.py"
        # The sign-in entry records the Python that runs enable_rust_user.py, and Setup.exe deletes
        # the temporary one running this script.
        python = sys.executable
        if python_runtime and not (dest / "python" / "python.exe").is_file():
            python = str(win_utils.find_system_python((3, 10), exclude_roots=[dest, python_runtime]))
        proc = subprocess.run([python, str(enable_script), "--action", "Enable"])
        if proc.returncode != 0:
            raise RuntimeError(f"Enabling user keyboard failed (exit {proc.returncode}).")
        if not args.no_startup:
            proc = subprocess.run([python, str(enable_script), "--action", "Persist"])
            if proc.returncode != 0:
                raise RuntimeError(f"Persisting startup failed (exit {proc.returncode}).")
        print("Done. Press Win+Space and choose the Weasel Rust keyboard.")

    return 0


if __name__ == "__main__":
    sys.exit(main())
