"""Build all Weasel Rust release binaries (x64 server/register/TIP + x86 TIP) and record hashes."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "installer"))
import win_utils  # noqa: E402


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build Weasel Rust native release binaries.")
    parser.add_argument("--x86-sysroot", dest="x86_sysroot", default=None)
    args = parser.parse_args(argv)

    output = ROOT / ".audit" / "native-release"
    (output / "x64").mkdir(parents=True, exist_ok=True)
    (output / "x86").mkdir(parents=True, exist_ok=True)

    toolchain = subprocess.run(["rustc", "-vV"], capture_output=True, text=True)
    if toolchain.returncode != 0 or "host: x86_64-pc-windows-msvc" not in toolchain.stdout.splitlines():
        raise RuntimeError("Build this package with the x64 Windows MSVC Rust toolchain.")

    targets = [
        ("native-server", "weasel-native-server.exe", "weasel-native-server.exe", []),
        ("native-tip", "weasel_rust_tip.dll", "x64/weasel_rust_tip.dll", []),
        (
            "native-register",
            "weasel-native-register.exe",
            "weasel-native-register.exe",
            ["--features", "disposable-vm"],
        ),
    ]

    # A new computer may lack the Visual C++ Redistributable, so link the C runtime into every binary.
    # Panic messages embed source paths, so map the user's folders to neutral names.
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    rustflags = [
        "-C",
        "target-feature=+crt-static",
        f"--remap-path-prefix={cargo_home}=cargo",
        f"--remap-path-prefix={ROOT}=weasel-lab",
    ]

    prior_target = os.environ.get("CARGO_TARGET_DIR")
    prior_flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS")
    try:
        for index, (package, image, artifact, features) in enumerate(targets, start=1):
            print(f"[build-step {index}/4] {package}", flush=True)
            pkg_root = ROOT / "rust" / package
            target_dir = pkg_root / "target"
            env = os.environ.copy()
            env["CARGO_TARGET_DIR"] = str(target_dir)
            env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(rustflags)
            cmd = [
                "cargo",
                "build",
                "--locked",
                "--release",
                *features,
                "--manifest-path",
                str(pkg_root / "Cargo.toml"),
            ]
            proc = subprocess.run(cmd, env=env)
            if proc.returncode != 0:
                raise RuntimeError(f"Release build failed for {package}.")
            shutil.copy2(target_dir / "release" / image, output / artifact)

        print("[build-step 4/4] native-tip-x86", flush=True)
        env = os.environ.copy()
        tip_target_dir = ROOT / "rust" / "native-tip" / "target"
        env["CARGO_TARGET_DIR"] = str(tip_target_dir)
        sysroot = ["--sysroot", str(Path(args.x86_sysroot).resolve())] if args.x86_sysroot else []
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([*rustflags, *sysroot])
        proc = subprocess.run(
            [
                "cargo",
                "build",
                "--locked",
                "--release",
                "--target",
                "i686-pc-windows-msvc",
                "--manifest-path",
                str(ROOT / "rust" / "native-tip" / "Cargo.toml"),
            ],
            env=env,
        )
        if proc.returncode != 0:
            raise RuntimeError("32-bit Release build failed for native-tip.")
        shutil.copy2(
            tip_target_dir / "i686-pc-windows-msvc" / "release" / "weasel_rust_tip.dll",
            output / "x86" / "weasel_rust_tip.dll",
        )

        (output / ".weasel-rust-registration").write_bytes(b"weasel-rust-registration-v1")
        images = [artifact for _, _, artifact, _ in targets] + ["x86/weasel_rust_tip.dll"]
        receipt = [
            {"Algorithm": "SHA256", "Hash": win_utils.sha256_file(output / name), "Path": str(output / name)}
            for name in images
        ]
        win_utils.write_json_atomic(output / "hashes.json", receipt)
        for item in receipt:
            print(f"{item['Algorithm']}  {item['Hash']}  {item['Path']}")
    finally:
        if prior_target is None:
            os.environ.pop("CARGO_TARGET_DIR", None)
        else:
            os.environ["CARGO_TARGET_DIR"] = prior_target
        if prior_flags is None:
            os.environ.pop("CARGO_ENCODED_RUSTFLAGS", None)
        else:
            os.environ["CARGO_ENCODED_RUSTFLAGS"] = prior_flags
    return 0


if __name__ == "__main__":
    sys.exit(main())
