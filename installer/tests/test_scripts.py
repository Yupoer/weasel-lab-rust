"""Unit tests for the Python build, packaging, updater, and installer scripts."""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "installer"))
sys.path.insert(0, str(ROOT))

import enable_rust_user  # noqa: E402
import extract_changelog  # noqa: E402
import install_weasel_rust  # noqa: E402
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


class InstallHelperTests(unittest.TestCase):
    def test_should_install_bundled_python_when_missing_system_python(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            dest = base / "Program"
            bundled = base / "payload-py"
            bundled.mkdir()
            (bundled / "python.exe").write_bytes(b"")

            with mock.patch.object(win_utils, "find_system_python", return_value=None):
                self.assertTrue(install_weasel_rust.should_install_bundled_python(dest, bundled))
            with mock.patch.object(win_utils, "find_system_python", return_value=Path(r"C:\Python313\python.exe")):
                self.assertFalse(install_weasel_rust.should_install_bundled_python(dest, bundled))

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
