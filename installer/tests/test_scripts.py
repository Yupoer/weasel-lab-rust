"""Unit tests for the Python build, packaging, updater, and installer scripts."""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "installer"))
sys.path.insert(0, str(ROOT))

import enable_rust_user  # noqa: E402
import extract_changelog  # noqa: E402
import install_weasel_rust  # noqa: E402
import release_update  # noqa: E402
import stage_rust_user_data  # noqa: E402
import update_rust_machine  # noqa: E402
import win_utils  # noqa: E402


class WinUtilsTests(unittest.TestCase):
    def test_load_json_accepts_utf8_bom_and_atomic_write_roundtrips(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "data.json"
            p.write_bytes(b"\xef\xbb\xbf" + b'{"Branch": "main", "InstalledCommit": "abc1234"}')
            loaded = win_utils.load_json(p)
            self.assertEqual(loaded["Branch"], "main")
            win_utils.write_json_atomic(p, {"Branch": "main", "Behind": 3})
            self.assertFalse(p.read_bytes().startswith(b"\xef\xbb\xbf"))
            self.assertEqual(win_utils.load_json(p)["Behind"], 3)

    def test_build_task_xml_produces_valid_task_scheduler_xml(self) -> None:
        xml_text = win_utils.build_task_xml(
            execute=r"C:\Windows\System32\conhost.exe",
            arguments='--headless "C:\\Python\\python.exe" "C:\\src\\auto_update.py"',
            user_id=r"PC\User",
            description="Auto update test",
            run_level="HighestAvailable",
            at_logon_user=r"PC\User",
            delay="PT1M",
        )
        root = ET.fromstring(xml_text)
        ns = {"t": "http://schemas.microsoft.com/windows/2004/02/mit/task"}
        self.assertEqual(root.findtext(".//t:RunLevel", namespaces=ns), "HighestAvailable")
        self.assertEqual(root.findtext(".//t:Delay", namespaces=ns), "PT1M")
        self.assertIn("auto_update.py", root.findtext(".//t:Arguments", namespaces=ns) or "")

    def test_task_xml_for_the_system_and_group_update_tasks(self) -> None:
        ns = {"t": "http://schemas.microsoft.com/windows/2004/02/mit/task"}
        system = ET.fromstring(
            win_utils.build_task_xml(
                execute="python.exe",
                arguments="apply",
                user_id="S-1-5-18",
                logon_type=None,
                security_descriptor=release_update.APPLY_TASK_SDDL,
                description="apply",
            )
        )
        self.assertEqual(system.findtext(".//t:UserId", namespaces=ns), "S-1-5-18")
        self.assertIsNone(system.find(".//t:LogonType", ns))
        self.assertEqual(
            system.findtext(".//t:SecurityDescriptor", namespaces=ns), release_update.APPLY_TASK_SDDL
        )
        group = ET.fromstring(
            win_utils.build_task_xml(
                execute="conhost.exe", arguments="--restart", group_id="S-1-5-32-545", description="restart"
            )
        )
        self.assertEqual(group.findtext(".//t:GroupId", namespaces=ns), "S-1-5-32-545")
        self.assertIsNone(group.find(".//t:UserId", ns))


class FreshComputerTests(unittest.TestCase):
    def test_data_step_completes_over_the_empty_root_a_failed_run_left(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            shared = base / "shared"
            shared.mkdir()
            (shared / "default.yaml").write_text("config_version: '1.0'\n", encoding="utf-8")
            root = base / "Local" / "WeaselRustLab"
            root.mkdir(parents=True)
            with (
                mock.patch.dict(os.environ, {"LOCALAPPDATA": str(base / "Local")}),
                # Hosted CI runners are not an interactive session.
                mock.patch.object(win_utils, "ensure_interactive_user", return_value=("PC\\User", 1)),
            ):
                self.assertEqual(stage_rust_user_data.main(["--shared-source", str(shared)]), 0)
            self.assertTrue((root / "runtime" / "shared" / "default.yaml").is_file())

    def test_current_user_sid_returns_a_sid(self) -> None:
        self.assertRegex(win_utils.current_user_sid(), r"^S-1-\d+(-\d+)+$")


class UpdateMachineTests(unittest.TestCase):
    def _populate_release(self, root: Path, content_tag: bytes) -> list[dict[str, str]]:
        (root / "x64").mkdir(parents=True, exist_ok=True)
        (root / "x86").mkdir(parents=True, exist_ok=True)
        manifest: list[dict[str, str]] = []
        for rel in update_rust_machine.ALL_FILES:
            path = root / rel
            data = content_tag + rel.encode("utf-8") if rel in update_rust_machine.UPDATABLE else b"static-" + rel.encode("utf-8")
            path.write_bytes(data)
            manifest.append({"Path": rel, "Hash": win_utils.sha256_file(path)})
        win_utils.write_json_atomic(root / "install-manifest.json", manifest)
        return manifest

    def test_update_replaces_changed_files_and_retires_legacy_ps1(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            installed = base / "installed"
            package = base / "package"
            prev_manifest = self._populate_release(installed, b"v1-")
            (installed / "start-rust-server.ps1").write_text("# legacy", encoding="utf-8")
            self._populate_release(package, b"v2-")

            backup = update_rust_machine.update_installation(
                package,
                installed,
                prev_manifest,
                run_register=False,
            )
            self.assertTrue((installed / "weasel-native-server.exe").read_bytes().startswith(b"v2-"))
            self.assertFalse((installed / "start-rust-server.ps1").exists())
            self.assertTrue((backup / "start-rust-server.ps1").is_file())
            self.assertTrue((backup / "weasel-native-server.exe").read_bytes().startswith(b"v1-"))


class ReleaseUpdateTests(unittest.TestCase):
    """A published release, served from a folder, applied to an installed copy."""

    def _release(self, base: Path, installed: str, latest: str, sha256: str | None = None) -> Path:
        program, package, feed = base / "program", base / "package", base / "feed"
        for root, version in ((program, installed), (package, latest)):
            (root / "x64").mkdir(parents=True)
            (root / "x86").mkdir(parents=True)
            for rel in update_rust_machine.ALL_FILES:
                (root / rel).write_text(f"{version} {rel}" if rel in update_rust_machine.UPDATABLE else rel, encoding="utf-8")
            win_utils.write_json_atomic(
                root / "version.json", {"version": version, "feed": (feed / "update.json").as_uri()}
            )
        win_utils.write_json_atomic(
            package / "install-manifest.json",
            [{"Path": rel, "Hash": win_utils.sha256_file(package / rel)} for rel in update_rust_machine.ALL_FILES],
        )
        feed.mkdir()
        archive = feed / "update.zip"
        with zipfile.ZipFile(archive, "w") as zf:
            for path in package.rglob("*"):
                zf.write(path, path.relative_to(package).as_posix())
        win_utils.write_json_atomic(
            feed / "update.json",
            {"version": latest, "url": archive.as_uri(), "sha256": sha256 or win_utils.sha256_file(archive)},
        )
        return program

    def _apply(self, program: Path) -> tuple[int, dict]:
        def install(package: Path, previous_manifest: Path) -> None:
            update_rust_machine.update_installation(
                package, program, win_utils.load_json(previous_manifest), run_register=False
            )

        with (
            mock.patch.object(release_update, "install", side_effect=install),
            mock.patch.object(release_update, "restart_server", return_value=True),
        ):
            code = release_update.apply(program)
        return code, win_utils.load_json(program / "update-state.json")

    def test_apply_installs_a_newer_release_and_names_it(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            program = self._release(Path(tmp), "v0.1.9", "v0.1.10")
            code, state = self._apply(program)
            self.assertEqual(code, 0, state["message"])
            self.assertEqual((state["phase"], state["message"]), ("updated", "已安裝版本 v0.1.10"))
            self.assertEqual(win_utils.load_json(program / "version.json")["version"], "v0.1.10")
            self.assertIn("v0.1.10", (program / "weasel-native-server.exe").read_text(encoding="utf-8"))
            self.assertFalse((program / "updates").exists())

    def test_apply_keeps_the_installed_version_when_the_download_does_not_match(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            program = self._release(Path(tmp), "v0.1.9", "v0.1.10", sha256="0" * 64)
            code, state = self._apply(program)
            self.assertEqual((code, state["phase"]), (1, "failed"))
            self.assertIn("v0.1.9", (program / "weasel-native-server.exe").read_text(encoding="utf-8"))
            self.assertFalse((program / "updates").exists())

    def test_apply_never_installs_an_older_release(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            program = self._release(Path(tmp), "v0.1.10", "v0.1.9")
            code, state = self._apply(program)
            self.assertEqual((code, state["phase"]), (0, "up_to_date"))
            self.assertIn("v0.1.10", (program / "weasel-native-server.exe").read_text(encoding="utf-8"))

    def test_check_reports_a_newer_release_and_an_unreachable_feed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            program = self._release(Path(tmp), "v0.1.9", "v0.1.10")
            state_path = Path(tmp) / "user" / "update-state.json"
            self.assertEqual(release_update.check(program, state_path), "available")
            self.assertEqual(win_utils.load_json(state_path)["remote_short"], "v0.1.10")
            (Path(tmp) / "feed" / "update.json").unlink()
            self.assertEqual(release_update.check(program, state_path), "failed")

    def test_extract_refuses_a_path_outside_the_destination(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "bad.zip"
            with zipfile.ZipFile(archive, "w") as zf:
                zf.writestr("../outside.txt", "x")
            with self.assertRaises(RuntimeError):
                release_update.extract_package(archive, Path(tmp) / "dest")


class InstallHelperTests(unittest.TestCase):
    def test_bundled_python_is_installed_even_when_the_computer_has_python(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            dest = base / "Program"
            bundled = base / "payload-py"
            bundled.mkdir()
            (bundled / "python.exe").write_bytes(b"")

            with mock.patch.object(win_utils, "find_system_python", return_value=Path(r"C:\Python313\python.exe")):
                self.assertTrue(install_weasel_rust.should_install_bundled_python(dest, bundled))
            self.assertFalse(install_weasel_rust.should_install_bundled_python(dest, None))

    def test_user_step_records_a_python_that_outlives_setup(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            system_py = Path(r"C:\Python313\python.exe")
            with (
                mock.patch.object(win_utils, "is_admin", return_value=False),
                mock.patch.object(win_utils, "program_dir", return_value=base / "Program"),
                mock.patch.object(win_utils, "list_processes", return_value=[]),
                mock.patch.object(win_utils, "find_system_python", return_value=system_py),
                mock.patch.object(install_weasel_rust.subprocess, "run") as run,
            ):
                run.return_value.returncode = 0
                code = install_weasel_rust.main(
                    ["--package-root", str(base), "--python-runtime", str(base / "setup-python"), "--step", "User"]
                )
            self.assertEqual(code, 0)
            self.assertEqual({call.args[0][0] for call in run.call_args_list}, {str(system_py)})

    def test_confirm_originals_ignores_only_weasel_rust_tip(self) -> None:
        before = {"Default": "0409:00000409", "Languages": [{"Tag": "zh-Hant-TW", "Tips": ["0404:old"]}]}
        after = {
            "Default": "0409:00000409",
            "Languages": [{"Tag": "zh-Hant-TW", "Tips": ["0404:old", enable_rust_user.TIP]}],
        }
        enable_rust_user.confirm_originals(before, after)

    def test_extract_changelog_matches_and_rejects_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            cl = base / "CHANGELOG.md"
            out = base / "RELEASE_CHANGELOG.md"
            cl.write_text('<a name="v1.0.0"></a>\n- Fixed bug\n<a name="v0.9.0"></a>\n- Older\n', encoding="utf-8")
            self.assertEqual(extract_changelog.extract_changelog(cl, out, "v1.0.0"), 0)
            self.assertEqual(out.read_text(encoding="utf-8").strip(), "- Fixed bug")
            self.assertEqual(extract_changelog.extract_changelog(cl, out, "v2.0.0"), 1)


if __name__ == "__main__":
    unittest.main()
