"""Build and run the minimal TSF host verification tool against baseline and Rust TIP DLLs."""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "installer"))
import win_utils  # noqa: E402


def invoke_tsf_host(exe: Path, dll_path: Path, mode: str) -> str:
    proc = subprocess.run(
        [str(exe), str(dll_path.resolve()), mode],
        capture_output=True,
        text=True,
        timeout=15,
        creationflags=win_utils.CREATE_NO_WINDOW,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"TSF host failed for {mode} on {dll_path}: {proc.stdout}{proc.stderr}")
    return proc.stdout.strip()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Verify TSF activation/focus/factory/key behavior.")
    parser.add_argument("--baseline", default=None)
    parser.add_argument("--rust", default=None)
    parser.add_argument("--dll", default=None)
    parser.add_argument("--key-dll", dest="key_dll", default=None)
    parser.add_argument("--architecture", choices=["x64", "x86"], default="x64")
    args = parser.parse_args(argv)

    toolset, kits, sdk = win_utils.find_msvc_and_sdk(args.architecture)
    build = HERE / (f".build-key-{args.architecture}" if args.key_dll else f".build-{args.architecture}")
    build.mkdir(parents=True, exist_ok=True)
    exe = build / "weasel_rust_tsf_host.exe"

    includes = [f"/I{toolset / 'include'}", f"/I{ROOT / 'include'}"] + [
        f"/I{sdk / cat}" for cat in ("ucrt", "shared", "um", "winrt")
    ]
    libraries = [f"/LIBPATH:{toolset / 'lib' / args.architecture}"] + [
        f"/LIBPATH:{kits / 'Lib' / sdk.name / cat / args.architecture}" for cat in ("ucrt", "um")
    ]
    cl = toolset / "bin" / "Hostx64" / args.architecture / "cl.exe"
    proc = subprocess.run(
        [
            str(cl),
            "/nologo",
            "/std:c++17",
            "/EHsc",
            "/O2",
            "/MT",
            "/DUNICODE",
            "/D_UNICODE",
            "/DNOMINMAX",
            *includes,
            str(HERE / "host.cpp"),
            f"/Fe:{exe}",
            "/link",
            *libraries,
            "ole32.lib",
            "uuid.lib",
            "advapi32.lib",
            "user32.lib",
        ],
        cwd=str(build),
    )
    if proc.returncode != 0:
        raise RuntimeError(f"Could not build the {args.architecture} TSF test host")

    if args.dll:
        print(invoke_tsf_host(exe, Path(args.dll), "factory"))
        return 0
    if args.key_dll:
        print(invoke_tsf_host(exe, Path(args.key_dll), "key"))
        return 0
    if not (args.baseline and args.rust):
        raise RuntimeError("Pass either --dll, --key-dll, or both --baseline and --rust.")

    for mode in ("activation", "focus"):
        before = invoke_tsf_host(exe, Path(args.baseline), mode)
        print(f"baseline {mode}\n{before}")
        after = invoke_tsf_host(exe, Path(args.rust), mode)
        print(f"rust {mode}\n{after}")
        if "callback_returned_before_reply=false" not in before or "callback_returned_before_reply=true" not in after:
            raise RuntimeError(f"The {mode} callback did not demonstrate the expected change")
    return 0


if __name__ == "__main__":
    sys.exit(main())
