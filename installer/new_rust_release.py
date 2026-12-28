"""Build the self-contained Setup.exe (including embeddable Python runtime) via Inno Setup 6."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

INSTALLER_SCRIPTS = [
    "win_utils.py",
    "install_weasel_rust.py",
    "install_rust_machine.py",
    "update_rust_machine.py",
    "release_update.py",
    "stage_rust_user_data.py",
    "enable_rust_user.py",
]


def stage_python_embed(source: Path, dest: Path) -> None:
    dest.mkdir(parents=True, exist_ok=True)
    if source.is_file() and source.suffix.lower() == ".zip":
        with zipfile.ZipFile(source, "r") as zf:
            zf.extractall(dest)
    elif source.is_dir():
        shutil.copytree(source, dest, dirs_exist_ok=True)
    else:
        raise RuntimeError(f"Invalid --python-embed source: {source}")
    if not (dest / "python.exe").is_file():
        raise RuntimeError(f"python.exe missing from staged embeddable runtime: {dest}")
    # Ensure embeddable Python resolves sibling scripts and stdlib cleanly.
    for pth in dest.glob("python*._pth"):
        lines = [line.strip() for line in pth.read_text(encoding="utf-8").splitlines() if line.strip()]
        if ".." not in lines:
            lines.append("..")
        pth.write_text("\n".join(lines) + "\n", encoding="utf-8")


def find_iscc() -> Path:
    candidates = [
        win_utils.program_files_32() / "Inno Setup 6" / "ISCC.exe",
        win_utils.local_appdata() / "Programs" / "Inno Setup 6" / "ISCC.exe",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    raise RuntimeError("Inno Setup 6 (ISCC.exe) is not installed.")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build the self-contained Weasel Rust Setup.exe.")
    parser.add_argument("--download-url", dest="download_url", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--package", required=True)
    parser.add_argument("--shared", required=True)
    parser.add_argument("--out-dir", dest="out_dir", required=True)
    parser.add_argument("--model-url", dest="model_url", required=True)
    parser.add_argument("--model-sha256", dest="model_sha256", required=True)
    parser.add_argument("--python-embed", dest="python_embed", required=True)
    args = parser.parse_args(argv)

    shared = Path(args.shared)
    package = Path(args.package)
    out_dir = Path(args.out_dir)
    if not (shared / "default.yaml").is_file():
        raise RuntimeError(f"No default.yaml in {shared}")
    if not (package / "install-manifest.json").is_file():
        raise RuntimeError(f"Not a package: {package}")

    root = out_dir / f"weasel-rust-lab-{args.version}-win64"
    if root.exists():
        shutil.rmtree(root)
    (root / "installer").mkdir(parents=True)
    (root / "model").mkdir(parents=True)
    (root / "seed" / "user").mkdir(parents=True)

    shutil.copytree(package, root / "package")
    shutil.copytree(shared, root / "shared")
    shutil.copy2(HERE / "release" / "grammar.yaml", root / "model" / "grammar.yaml")
    shutil.copy2(HERE / "release" / "NOTICE-weasel-tw.md", root / "model" / "NOTICE-weasel-tw.md")
    for script in INSTALLER_SCRIPTS:
        shutil.copy2(HERE / script, root / "installer" / script)
    shutil.copy2(HERE / "release" / "default.custom.yaml", root / "seed" / "user" / "default.custom.yaml")
    stage_python_embed(Path(args.python_embed), root / "python")

    iscc = find_iscc()
    proc = subprocess.run(
        [
            str(iscc),
            "/Qp",
            f"/DVersion={args.version}",
            f"/DSource={root}",
            f"/DOutDir={out_dir}",
            f"/DModelUrl={args.model_url}",
            f"/DModelSha256={args.model_sha256}",
            str(HERE / "release" / "setup.iss"),
        ]
    )
    if proc.returncode != 0:
        raise RuntimeError(f"ISCC failed (exit {proc.returncode})")

    # What installed computers download to update themselves.
    archive = out_dir / f"weasel-rust-lab-{args.version}-update.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
        for path in sorted((root / "package").rglob("*")):
            if path.is_file():
                zf.write(path, path.relative_to(root / "package").as_posix())
    win_utils.write_json_atomic(
        out_dir / "update.json",
        {
            "version": args.version,
            "url": f"{args.download_url}/{archive.name}",
            "sha256": win_utils.sha256_file(archive).lower(),
        },
    )

    exe = out_dir / f"weasel-rust-lab-{args.version}-setup.exe"
    sha_line = f"{win_utils.sha256_file(exe).lower()}  {exe.name}\n"
    (Path(f"{exe}.sha256")).write_text(sha_line, encoding="ascii")
    print(exe)
    return 0


if __name__ == "__main__":
    sys.exit(main())
