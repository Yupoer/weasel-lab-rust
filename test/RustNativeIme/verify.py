"""End-to-end native IME verification harness (builds host.cpp and runs it against weasel-native-server)."""

from __future__ import annotations

import argparse
import ctypes
import os
import shutil
import subprocess
import sys
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "installer"))
import win_utils  # noqa: E402


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Verify native Weasel Rust IME end-to-end.")
    parser.add_argument("--tip-dll", dest="tip_dll", required=True)
    parser.add_argument("--native-server", dest="native_server", required=True)
    parser.add_argument("--rime-dll", dest="rime_dll", required=True)
    parser.add_argument("--architecture", choices=["x64", "x86"], default="x64")
    parser.add_argument("--preedit", choices=["Default", "Inline", "AppExternal"], default="Default")
    parser.add_argument("--contend", action="store_true")
    args = parser.parse_args(argv)

    tip = Path(args.tip_dll).resolve()
    server_artifact = Path(args.native_server).resolve()
    rime = Path(args.rime_dll).resolve()
    if not (tip.is_file() and server_artifact.is_file() and rime.is_file()):
        raise RuntimeError("TIP, server and librime inputs must be files.")

    toolset, kits, sdk = win_utils.find_msvc_and_sdk(args.architecture)
    run = HERE / ".runs" / f"{args.architecture}-{uuid.uuid4()}"
    data = run / "rime"
    shared = data / "shared"
    user = data / "user"
    shared.mkdir(parents=True)
    user.mkdir(parents=True)
    print(f"Evidence: {run}")

    exe = run / "weasel_rust_native_ime_host.exe"
    includes = [f"/I{toolset / 'include'}"] + [f"/I{sdk / cat}" for cat in ("ucrt", "shared", "um", "winrt")]
    libraries = [f"/LIBPATH:{toolset / 'lib' / args.architecture}"] + [
        f"/LIBPATH:{kits / 'Lib' / sdk.name / cat / args.architecture}" for cat in ("ucrt", "um")
    ]

    cl = toolset / "bin" / "Hostx64" / args.architecture / "cl.exe"
    build = subprocess.run(
        [
            str(cl),
            "/nologo",
            "/std:c++20",
            "/EHsc",
            "/O2",
            "/MT",
            "/W4",
            "/DUNICODE",
            "/D_UNICODE",
            "/DNOMINMAX",
            *includes,
            str(HERE / "host.cpp"),
            f"/Fe:{exe}",
            "/link",
            *libraries,
            "ole32.lib",
            "oleaut32.lib",
            "uuid.lib",
            "advapi32.lib",
            "user32.lib",
        ],
        cwd=str(run),
    )
    if build.returncode != 0:
        raise RuntimeError(f"Could not build the {args.architecture} native IME test host.")

    (run / "artifacts.sha256").write_text(
        "\n".join(f"{win_utils.sha256_file(p)}  {p}" for p in (tip, server_artifact, rime, exe)) + "\n",
        encoding="utf-8",
    )

    fixtures = ROOT / "rust" / "rime-engine" / "examples" / "fixtures"
    (data / ".weasel-rust-owner").write_text("weasel-rust-v1\n", encoding="utf-8")
    (shared / "default.yaml").write_text(
        "config_version: '1.0'\nschema_list:\n  - schema: rust_native_probe\n",
        encoding="utf-8",
    )
    schema = (fixtures / "probe.schema.yaml").read_text(encoding="utf-8")
    schema = (
        schema.replace("SCHEMA_ID", "rust_native_probe")
        .replace("SHIFT_STYLE", "commit_text")
        .replace("Shift_R: noop", "Shift_R: commit_text\n    Caps_Lock: clear")
        .replace("  enable_user_dict: false", "  enable_user_dict: false\n  enable_completion: false")
    )
    (shared / "rust_native_probe.schema.yaml").write_text(
        schema + "\neditor:\n  bindings:\n    Return: commit_composition\n",
        encoding="utf-8",
    )
    dictionary = shared / "rust_probe.dict.yaml"
    shutil.copy2(fixtures / "rust_probe.dict.yaml", dictionary)
    long_phrase = "\u9577\u53e5\u6e2c\u8a66"
    with dictionary.open("a", encoding="utf-8") as f:
        f.write(f"{long_phrase}\t{'18' * 24}\t100\n")
    shutil.copy2(fixtures / "rime.lua", user / "rime.lua")

    if args.preedit != "Default":
        (shared / "weasel.yaml").write_text(
            "config_version: '1.0'\nstyle:\n  inline_preedit: true\n",
            encoding="utf-8",
        )
    if args.preedit == "AppExternal":
        (user / "weasel.custom.yaml").write_text(
            "patch:\n  'app_options/weasel_rust_native_ime_host.exe/inline_preedit': false\n",
            encoding="utf-8",
        )

    env = os.environ.copy()
    env["WEASEL_RUST_PIPE_SUFFIX"] = f"verify-{uuid.uuid4().hex}"
    server = subprocess.Popen(
        [str(server_artifact), "--rime-dll", str(rime), "--data-root", str(data), "--deploy"],
        cwd=str(run),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        creationflags=win_utils.CREATE_NO_WINDOW,
    )
    ready_line = ""
    try:
        assert server.stdout is not None
        ready_line = server.stdout.readline().strip()
        if ready_line != "Weasel Rust server ready (librime 1.17.0)":
            raise RuntimeError(
                f"Expected librime 1.17.0 from the native server. Read '{ready_line}'. See {run}."
            )
        print(ready_line)

        expected_preedit = "inline" if args.preedit == "Inline" else "external"
        host_args = [str(exe), str(tip), str(server.pid), expected_preedit]
        if args.contend:
            proc_mask = ctypes.c_size_t(0)
            sys_mask = ctypes.c_size_t(0)
            kernel32 = ctypes.windll.kernel32
            if not kernel32.GetProcessAffinityMask(
                kernel32.GetCurrentProcess(), ctypes.byref(proc_mask), ctypes.byref(sys_mask)
            ):
                raise ctypes.WinError()
            avail = proc_mask.value
            one_cpu = avail & -avail
            srv_handle = kernel32.OpenProcess(0x0200, False, server.pid)  # PROCESS_SET_INFORMATION
            if not srv_handle:
                raise ctypes.WinError()
            try:
                if not kernel32.SetProcessAffinityMask(srv_handle, ctypes.c_size_t(one_cpu)):
                    raise ctypes.WinError()
            finally:
                kernel32.CloseHandle(srv_handle)
            host_args.append(str(one_cpu))

        host_proc = subprocess.run(
            host_args,
            cwd=str(run),
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
            creationflags=win_utils.CREATE_NO_WINDOW,
        )
        (run / "host.stdout").write_text(host_proc.stdout or "", encoding="utf-8")
        (run / "host.stderr").write_text(host_proc.stderr or "", encoding="utf-8")
        if host_proc.returncode != 0:
            raise RuntimeError(
                f"Native IME host exited with {host_proc.returncode}. {(host_proc.stderr or '').strip()}"
            )
        print((host_proc.stdout or "").strip())
    finally:
        if server.poll() is None:
            server.kill()
        out_rest, err_rest = server.communicate(timeout=5)
        (run / "server.stdout").write_text(f"{ready_line}\n{out_rest or ''}", encoding="utf-8")
        (run / "server.stderr").write_text(err_rest or "", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
