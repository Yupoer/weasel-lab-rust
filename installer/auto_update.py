"""Weasel Rust sign-in and on-demand auto-updater (pure Python stdlib).

Started by the WeaselRustAutoUpdate scheduled task (signed-in user, highest privileges,
registered by enable_auto_update.py). Fetches the configured branch; when behind, builds,
signs (if local code-signing cert exists), packages, installs with update_rust_machine.py,
and restarts the server through the non-elevated WeaselRustRestart task.
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wt
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

MUTEX_NAME = r"Local\WeaselRustAutoUpdate"


class SingleInstanceMutex:
    def __init__(self, name: str) -> None:
        self.name = name
        self.handle: int | None = None
        self.locked = False

    def try_acquire(self) -> bool:
        kernel32 = ctypes.windll.kernel32
        handle = kernel32.CreateMutexW(None, False, self.name)
        if not handle:
            raise ctypes.WinError()
        self.handle = handle
        wait = kernel32.WaitForSingleObject(handle, 0)
        if wait in (win_utils.WAIT_OBJECT_0, 0x00000080):  # WAIT_OBJECT_0 or WAIT_ABANDONED
            self.locked = True
            return True
        kernel32.CloseHandle(handle)
        self.handle = None
        return False

    def release(self) -> None:
        if self.handle is not None:
            kernel32 = ctypes.windll.kernel32
            if self.locked:
                kernel32.ReleaseMutex(self.handle)
                self.locked = False
            kernel32.CloseHandle(self.handle)
            self.handle = None


class Updater:
    def __init__(self) -> None:
        self.user_root = win_utils.user_data_root()
        self.root = self.user_root / "auto-update"
        self.config_path = self.root / "config.json"
        self.log_dir = self.root / "logs"
        self.log_path = self.log_dir / "auto-update.log"
        self.status_path = self.user_root / "update-status"
        self.state_path = self.user_root / "update-state.json"
        self.program = win_utils.program_dir()
        self.server = self.program / "weasel-native-server.exe"
        self.notifier = self.server
        self.log_dir.mkdir(parents=True, exist_ok=True)
        self.state: dict[str, Any] = {
            "phase": "idle",
            "percent": -1,
            "message": "",
            "installed_commit": "",
            "installed_short": "",
            "remote_commit": "",
            "remote_short": "",
            "behind": 0,
            "branch": "main",
            "updated_at": int(time.time()),
        }

    def write_log(self, message: str) -> None:
        with self.log_path.open("a", encoding="utf-8") as f:
            f.write(f"{win_utils.now_stamp()} {message}\n")

    def set_progress(
        self,
        percent: int,
        message: str,
        *,
        phase: str | None = None,
        installed_commit: str | None = None,
        remote_commit: str | None = None,
        behind: int | None = None,
        branch: str | None = None,
    ) -> None:
        if phase is not None:
            self.state["phase"] = phase
        if installed_commit is not None:
            self.state["installed_commit"] = installed_commit
            self.state["installed_short"] = installed_commit[:7]
        if remote_commit is not None:
            self.state["remote_commit"] = remote_commit
            self.state["remote_short"] = remote_commit[:7]
        if behind is not None:
            self.state["behind"] = behind
        if branch is not None:
            self.state["branch"] = branch
        self.state["percent"] = percent
        self.state["message"] = message
        self.state["updated_at"] = int(time.time())
        win_utils.write_text_atomic(self.status_path, f"{percent}\t{message}")
        win_utils.write_json_atomic(self.state_path, self.state)

    def send_notification(self, text: str, *, failure: bool = False) -> None:
        if not self.notifier.is_file():
            return
        flag = "--notify-error" if failure else "--notify"
        subprocess.run(
            [str(self.notifier), flag, text],
            creationflags=win_utils.CREATE_NO_WINDOW,
        )

    def invoke_step(self, name: str, cmd: list[str], env: dict[str, str] | None = None) -> str:
        out_path = self.log_dir / "step.out"
        err_path = self.log_dir / "step.err"
        with out_path.open("wb") as out_f, err_path.open("wb") as err_f:
            proc = subprocess.Popen(
                cmd,
                stdin=subprocess.DEVNULL,
                stdout=out_f,
                stderr=err_f,
                env=env,
                creationflags=win_utils.CREATE_NO_WINDOW,
            )
            exit_code = proc.wait()
        out_text = out_path.read_text(encoding="utf-8", errors="replace") if out_path.is_file() else ""
        err_text = err_path.read_text(encoding="utf-8", errors="replace") if err_path.is_file() else ""
        with self.log_path.open("a", encoding="utf-8") as log:
            if out_text:
                log.write(out_text)
                if not out_text.endswith("\n"):
                    log.write("\n")
            if err_text:
                log.write(err_text)
                if not err_text.endswith("\n"):
                    log.write("\n")
        if exit_code != 0:
            raise RuntimeError(f"{name} failed (exit {exit_code}); see {self.log_path}")
        return out_text.strip()

    def count_behind(self, git: str, source: Path, installed: str, branch: str, env: dict[str, str]) -> int:
        if not installed:
            return 1
        try:
            out = self.invoke_step(
                "git rev-list",
                [git, "-C", str(source), "rev-list", "--count", f"{installed}..origin/{branch}"],
                env=env,
            )
            return int(out)
        except Exception:
            return 1

    def invoke_build_with_progress(
        self,
        cmd: list[str],
        env: dict[str, str],
        installed_short: str,
        remote_short: str,
        branch: str,
        behind: int,
    ) -> None:
        step_map = {
            "[build-step 1/4]": (22, "建置輸入法服務中…"),
            "[build-step 2/4]": (36, "建置 64 位元輸入法中…"),
            "[build-step 3/4]": (48, "建置註冊工具中…"),
            "[build-step 4/4]": (58, "建置 32 位元輸入法中…"),
        }
        err_path = self.log_dir / "step.err"
        with err_path.open("wb") as err_f:
            proc = subprocess.Popen(
                cmd,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=err_f,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
                creationflags=win_utils.CREATE_NO_WINDOW,
            )
            assert proc.stdout is not None
            with self.log_path.open("a", encoding="utf-8") as log:
                for line in proc.stdout:
                    log.write(line)
                    for prefix, (pct, label) in step_map.items():
                        if line.startswith(prefix):
                            self.set_progress(
                                pct,
                                f"{label}（{installed_short} -> {remote_short}，落後 {branch} {behind} 個版本）",
                                phase="updating",
                            )
                            break
            exit_code = proc.wait()
        err_text = err_path.read_text(encoding="utf-8", errors="replace") if err_path.is_file() else ""
        if err_text:
            with self.log_path.open("a", encoding="utf-8") as log:
                log.write(err_text)
                if not err_text.endswith("\n"):
                    log.write("\n")
        if exit_code != 0:
            raise RuntimeError(f"build failed (exit {exit_code}); see {self.log_path}")

    def run(self, *, force: bool = False, check_only: bool = False) -> int:
        check_req = self.user_root / "check-update-requested"
        check_only_req = self.user_root / "check-only-requested"
        apply_req = self.user_root / "apply-update-requested"
        disabled_marker = self.user_root / "auto-update-disabled"

        manual_check = check_req.is_file()
        manual_check_only = check_only or check_only_req.is_file()
        manual_apply = apply_req.is_file()
        manual = manual_check or manual_check_only or manual_apply
        for marker in (check_req, check_only_req, apply_req):
            marker.unlink(missing_ok=True)

        auto_disabled = disabled_marker.is_file()
        # Even when automatic installation is disabled, a sign-in run performs a fast read-only
        # check so the right-click menu can advertise available updates without installing them.
        effective_check_only = manual_check_only or (auto_disabled and not force and not manual_apply)

        config = win_utils.load_json(self.config_path)
        source = Path(config["Source"])
        branch = str(config["Branch"])
        installed = str(config.get("InstalledCommit") or "")
        installed_short = installed[:7] if installed else "unknown"

        self.set_progress(
            5,
            f"正在檢查更新（目前 {installed_short}）…",
            phase="checking",
            installed_commit=installed,
            branch=branch,
        )

        env = os.environ.copy()
        cargo_bin = Path(os.environ.get("USERPROFILE", "")) / ".cargo" / "bin"
        env["PATH"] = f"{cargo_bin};{env.get('PATH', '')}"
        env["GIT_TERMINAL_PROMPT"] = "0"
        env["GCM_INTERACTIVE"] = "never"
        env["PYTHONUTF8"] = "1"
        env["PYTHONIOENCODING"] = "utf-8:replace"
        git = shutil.which("git.exe", path=env["PATH"]) or shutil.which("git", path=env["PATH"])
        if not git:
            raise RuntimeError("git.exe was not found on PATH.")

        fetched = False
        max_attempts = 2 if manual else 10
        retry_sleep = 5 if manual else 30
        for attempt in range(1, max_attempts + 1):
            try:
                self.invoke_step(
                    "git fetch",
                    [git, "-C", str(source), "fetch", "--no-progress", "--tags", "--force", "origin", branch],
                    env=env,
                )
                fetched = True
                break
            except Exception as error:
                self.write_log(f"fetch attempt {attempt} failed: {error}")
                if attempt < max_attempts:
                    time.sleep(retry_sleep)
        if not fetched:
            self.write_log("repository unreachable; skipped this sign-in")
            self.set_progress(-1, "無法連線到更新來源", phase="failed")
            if manual:
                self.send_notification("檢查更新失敗：無法連線到更新來源，請檢查網路後再試。", failure=True)
            return 0

        remote = self.invoke_step("git rev-parse", [git, "-C", str(source), "rev-parse", f"origin/{branch}"], env=env)
        short = remote[:7]
        behind = 0 if remote == installed else self.count_behind(git, source, installed, branch, env)

        if not force and remote == installed:
            self.write_log(f"up to date at {remote}")
            self.set_progress(
                100,
                f"目前已是最新版（{short}），落後 {branch} 0 個版本",
                phase="up_to_date",
                installed_commit=installed,
                remote_commit=remote,
                behind=0,
                branch=branch,
            )
            if manual:
                self.send_notification(f"目前已是最新版（{short}），落後 {branch} 0 個版本。")
            return 0

        if effective_check_only and not force and not manual_apply:
            self.write_log(f"update available: {installed_short} -> {short} ({behind} commits behind {branch})")
            self.set_progress(
                100,
                f"目前版本 {installed_short}，落後 {branch} {behind} 個版本（最新 {short}）",
                phase="available",
                installed_commit=installed,
                remote_commit=remote,
                behind=behind,
                branch=branch,
            )
            if manual:
                self.send_notification(
                    f"發現新版 {short}（目前 {installed_short}，落後 {branch} {behind} 個版本），可從右鍵選單或設定點擊更新。"
                )
            return 0

        self.write_log(f"updating to {remote} (behind {behind} on {branch})")
        if manual:
            self.send_notification(f"發現新版 {short}（落後 {branch} {behind} 個版本），正在建置並安裝。")
        self.set_progress(
            12,
            f"發現新版 {short}（目前 {installed_short}，落後 {branch} {behind} 個版本），取得原始碼…",
            phase="updating",
            installed_commit=installed,
            remote_commit=remote,
            behind=behind,
            branch=branch,
        )

        self.invoke_step(
            "git checkout",
            [git, "-C", str(source), "checkout", "--quiet", "--force", "-B", branch, f"origin/{branch}"],
            env=env,
        )
        self.invoke_step("git clean", [git, "-C", str(source), "clean", "--quiet", "-fd"], env=env)

        python_exe = str(Path(sys.executable).resolve())
        self.set_progress(
            20,
            f"開始建置（{installed_short} -> {short}，落後 {branch} {behind} 個版本）…",
            phase="updating",
        )
        self.invoke_build_with_progress(
            [python_exe, str(source / "coexistence" / "build_native_rust.py")],
            env,
            installed_short,
            short,
            branch,
            behind,
        )

        thumbprint = win_utils.find_code_signing_cert_thumbprint()
        if thumbprint:
            self.set_progress(68, "簽署輸入法元件中…", phase="updating")
            for arch in ("x64", "x86"):
                dll = source / ".audit" / "native-release" / arch / "weasel_rust_tip.dll"
                win_utils.sign_pe_file(dll, thumbprint)

        self.set_progress(75, "封裝更新檔中…", phase="updating")
        packages = self.root / "packages"
        package = packages / short
        if package.exists():
            shutil.rmtree(package)
        self.invoke_step(
            "package",
            [
                python_exe,
                str(source / "coexistence" / "new_rust_package.py"),
                "--release",
                str(source / ".audit" / "native-release"),
                "--rime-dll",
                str(self.program / "rime.dll"),
                "--output",
                str(package),
            ],
            env=env,
        )
        self.notifier = package / "weasel-native-server.exe"

        next_manifest = win_utils.load_json(package / "install-manifest.json")
        previous = [
            {
                "Path": entry["Path"],
                "Hash": win_utils.sha256_file(self.program / entry["Path"])
                if (self.program / entry["Path"]).is_file()
                else None,
            }
            for entry in next_manifest
        ]
        prev_by_path = {entry["Path"]: entry["Hash"] for entry in previous}
        changed = [entry for entry in next_manifest if entry["Hash"] != prev_by_path.get(entry["Path"])]

        if not changed:
            self.write_log(f"built {short}; installed files already match")
            self.set_progress(
                100,
                f"目前已是最新版（{short}），落後 {branch} 0 個版本",
                phase="up_to_date",
                installed_commit=remote,
                remote_commit=remote,
                behind=0,
            )
            if manual:
                self.send_notification(f"目前已是最新版（{short}）。")
        else:
            self.set_progress(84, "安裝更新中…", phase="updating")
            previous_path = self.root / "installed-manifest.json"
            win_utils.write_json_atomic(previous_path, previous)
            self.invoke_step(
                "install",
                [
                    python_exe,
                    str(source / "installer" / "update_rust_machine.py"),
                    "--package-root",
                    str(package),
                    "--previous-manifest",
                    str(previous_path),
                ],
                env=env,
            )
            changed_names = ", ".join(entry["Path"] for entry in changed)
            self.write_log(f"installed {short} ({changed_names})")

            before_pids = {
                p.pid
                for p in win_utils.list_processes("weasel-native-server.exe")
                if p.image_path.lower().startswith(str(self.program).lower())
            }
            self.set_progress(94, "重新啟動輸入法服務…", phase="updating")
            schtasks = win_utils.windir() / "System32" / "schtasks.exe"
            self.invoke_step("restart", [str(schtasks), "/run", "/tn", "WeaselRustRestart"], env=env)

            restarted = False
            for _ in range(30):
                time.sleep(1)
                current = win_utils.list_processes("weasel-native-server.exe")
                if any(p.pid not in before_pids and p.image_path.lower() == str(self.server).lower() for p in current):
                    restarted = True
                    break

            if restarted:
                self.write_log("server restarted")
                self.set_progress(
                    100,
                    f"已更新到最新版本（{short}）",
                    phase="updated",
                    installed_commit=remote,
                    remote_commit=remote,
                    behind=0,
                )
                self.send_notification(f"小狼毫 Rust 已更新到 {short}。重新開啟的程式會使用新版。")
            else:
                self.write_log("server did not restart")
                self.set_progress(-1, "已安裝，但服務沒有自動重新啟動；請登出再登入", phase="failed")
                self.send_notification(
                    f"小狼毫 Rust 已安裝 {short}，但服務沒有自動重新啟動。請登出再登入。",
                    failure=True,
                )

        config["InstalledCommit"] = remote
        win_utils.write_json_atomic(self.config_path, config)

        if packages.is_dir():
            pkg_dirs = sorted(
                [d for d in packages.iterdir() if d.is_dir()],
                key=lambda d: d.stat().st_mtime,
                reverse=True,
            )
            for old in pkg_dirs[3:]:
                shutil.rmtree(old, ignore_errors=True)
        rollbacks = sorted(
            [d for d in self.program.glob("rollback-*") if d.is_dir()],
            key=lambda d: d.name,
            reverse=True,
        )
        for old in rollbacks[3:]:
            shutil.rmtree(old, ignore_errors=True)
        return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Weasel Rust auto-updater.")
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--check-only", dest="check_only", action="store_true")
    args = parser.parse_args(argv)

    mutex = SingleInstanceMutex(MUTEX_NAME)
    if not mutex.try_acquire():
        return 0
    updater = Updater()
    try:
        return updater.run(force=args.force, check_only=args.check_only)
    except Exception as error:
        updater.write_log(f"failed: {error}")
        updater.set_progress(-1, f"更新失敗：{error}", phase="failed")
        updater.send_notification(f"小狼毫 Rust 自動更新失敗：{error}", failure=True)
        return 1
    finally:
        mutex.release()


if __name__ == "__main__":
    sys.exit(main())
