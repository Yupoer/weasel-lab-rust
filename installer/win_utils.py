"""Pure-stdlib Windows utilities shared across Weasel Rust build, install, and update scripts."""

from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import winreg
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Sequence
from xml.sax.saxutils import escape as xml_escape


def configure_stdio() -> None:
    """Ensure redirected Windows stdout/stderr never fail with CP950/ANSI UnicodeEncodeError."""
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            try:
                stream.reconfigure(encoding="utf-8", errors="replace")
            except Exception:
                pass


configure_stdio()

CREATE_NO_WINDOW = 0x08000000
ERROR_CANCELLED = 1223
FILE_ATTRIBUTE_REPARSE_POINT = 0x0400
INVALID_FILE_ATTRIBUTES = 0xFFFFFFFF
INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value
MOVEFILE_DELAY_UNTIL_REBOOT = 0x4
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
PROCESS_TERMINATE = 0x0001
SYNCHRONIZE = 0x00100000
TH32CS_SNAPPROCESS = 0x00000002
WAIT_OBJECT_0 = 0x00000000

GENERIC_READ = 0x80000000
GENERIC_WRITE = 0x40000000
FILE_SHARE_READ = 0x00000001
FILE_SHARE_WRITE = 0x00000002
OPEN_EXISTING = 3
FILE_ATTRIBUTE_NORMAL = 0x80
LOCKFILE_FAIL_IMMEDIATELY = 0x00000001
LOCKFILE_EXCLUSIVE_LOCK = 0x00000002

CERT_STORE_PROV_SYSTEM_W = 10
CERT_SYSTEM_STORE_CURRENT_USER = 1 << 16
CERT_SHA1_HASH_PROP_ID = 3
CERT_NAME_SIMPLE_DISPLAY_TYPE = 4

SW_HIDE = 0
SW_SHOWNORMAL = 1
SEE_MASK_NOCLOSEPROCESS = 0x00000040


def program_files_64() -> Path:
    return Path(os.environ.get("ProgramW6432") or os.environ["ProgramFiles"])


def program_files_32() -> Path:
    return Path(os.environ.get("ProgramFiles(x86)") or os.environ["ProgramFiles"])


def local_appdata() -> Path:
    return Path(os.environ["LOCALAPPDATA"])


def windir() -> Path:
    return Path(os.environ.get("WINDIR") or r"C:\Windows")


def program_dir() -> Path:
    return program_files_64() / "WeaselRustLab"


def user_data_root() -> Path:
    return local_appdata() / "WeaselRustLab"


def is_admin() -> bool:
    return bool(ctypes.windll.shell32.IsUserAnAdmin())


def current_session_id() -> int:
    sid = wt.DWORD(0)
    if not ctypes.windll.kernel32.ProcessIdToSessionId(os.getpid(), ctypes.byref(sid)):
        raise ctypes.WinError()
    return int(sid.value)


def current_user_name() -> str:
    secur32 = ctypes.windll.secur32
    size = wt.ULONG(256)
    buf = ctypes.create_unicode_buffer(size.value)
    if secur32.GetUserNameExW(2, buf, ctypes.byref(size)):
        return buf.value
    domain = os.environ.get("USERDOMAIN", "")
    user = os.environ.get("USERNAME", "")
    return f"{domain}\\{user}" if domain else user


def current_user_sid() -> str:
    advapi32 = ctypes.windll.advapi32
    kernel32 = ctypes.windll.kernel32
    TOKEN_QUERY = 0x0008
    TokenUser = 1

    class SID_AND_ATTRIBUTES(ctypes.Structure):
        _fields_ = [("Sid", ctypes.c_void_p), ("Attributes", wt.DWORD)]

    class TOKEN_USER(ctypes.Structure):
        _fields_ = [("User", SID_AND_ATTRIBUTES)]

    # Without these declarations ctypes passes the pseudo handle and the SID pointer as 32-bit ints.
    kernel32.GetCurrentProcess.restype = wt.HANDLE
    advapi32.OpenProcessToken.argtypes = [wt.HANDLE, wt.DWORD, ctypes.POINTER(wt.HANDLE)]
    advapi32.ConvertSidToStringSidW.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.LPWSTR)]
    token = wt.HANDLE()
    if not advapi32.OpenProcessToken(kernel32.GetCurrentProcess(), TOKEN_QUERY, ctypes.byref(token)):
        raise ctypes.WinError()
    try:
        needed = wt.DWORD(0)
        advapi32.GetTokenInformation(token, TokenUser, None, 0, ctypes.byref(needed))
        buf = (ctypes.c_ubyte * needed.value)()
        if not advapi32.GetTokenInformation(token, TokenUser, buf, needed, ctypes.byref(needed)):
            raise ctypes.WinError()
        tu = ctypes.cast(buf, ctypes.POINTER(TOKEN_USER)).contents
        sid_str = wt.LPWSTR()
        if not advapi32.ConvertSidToStringSidW(tu.User.Sid, ctypes.byref(sid_str)):
            raise ctypes.WinError()
        try:
            return sid_str.value
        finally:
            kernel32.LocalFree(sid_str)
    finally:
        kernel32.CloseHandle(token)


def ensure_interactive_user() -> tuple[str, int]:
    name = current_user_name()
    session = current_session_id()
    if session == 0 or re.search(r"CodexSandbox|\\SYSTEM$", name, re.IGNORECASE):
        raise RuntimeError("Run this as the signed-in interactive user.")
    return name, session


def find_python(install_dir: Path | None = None) -> Path:
    if install_dir is not None:
        bundled = install_dir / "python" / "python.exe"
        if bundled.is_file():
            return bundled
    if sys.executable and Path(sys.executable).is_file():
        return Path(sys.executable)
    found = shutil.which("python.exe") or shutil.which("python")
    if found:
        return Path(found)
    raise RuntimeError("Python 3 executable was not found.")


def _probe_python_version(exe: Path) -> tuple[int, int] | None:
    if not exe.is_file():
        return None
    if "windowsapps" in str(exe).lower():
        return None
    try:
        proc = subprocess.run(
            [str(exe), "-c", "import sys; print(sys.version_info[0], sys.version_info[1])"],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=10,
            creationflags=CREATE_NO_WINDOW,
        )
        if proc.returncode != 0:
            return None
        parts = proc.stdout.strip().split()
        return (int(parts[0]), int(parts[1]))
    except Exception:
        return None


def find_system_python(
    min_version: tuple[int, int] = (3, 10),
    exclude_roots: Sequence[Path] = (),
) -> Path | None:
    excluded = [str(p.resolve()).lower() for p in exclude_roots if p.exists()]

    def is_excluded(candidate: Path) -> bool:
        resolved = str(candidate.resolve()).lower()
        return any(resolved.startswith(root) for root in excluded)

    candidates: list[Path] = []
    for name in ("python.exe", "python3.exe"):
        found = shutil.which(name)
        if found:
            candidates.append(Path(found))
    py_launcher = windir() / "py.exe"
    if py_launcher.is_file():
        try:
            proc = subprocess.run(
                [str(py_launcher), "-3", "-c", "import sys; print(sys.executable)"],
                capture_output=True,
                text=True,
                timeout=10,
                creationflags=CREATE_NO_WINDOW,
            )
            if proc.returncode == 0 and proc.stdout.strip():
                candidates.append(Path(proc.stdout.strip()))
        except Exception:
            pass
    for candidate in candidates:
        if not candidate.is_file() or is_excluded(candidate):
            continue
        version = _probe_python_version(candidate)
        if version is not None and version >= min_version:
            return candidate.resolve()
    return None


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest().upper()


def load_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8-sig"))


def write_text_atomic(path: Path, text: str, encoding: str = "utf-8") -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), prefix=f".{path.name}.", suffix=".tmp")
    tmp = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding=encoding, newline="\n") as f:
            f.write(text)
        os.replace(tmp, path)
    except Exception:
        tmp.unlink(missing_ok=True)
        raise


def write_json_atomic(path: Path, data: Any) -> None:
    write_text_atomic(path, json.dumps(data, ensure_ascii=False, indent=2) + "\n")


@dataclass
class ProcessInfo:
    pid: int
    session_id: int
    image_path: str


def list_processes(image_name: str, session_id: int | None = None) -> list[ProcessInfo]:
    kernel32 = ctypes.windll.kernel32
    target = image_name.lower()
    if not target.endswith(".exe"):
        target += ".exe"

    class PROCESSENTRY32W(ctypes.Structure):
        _fields_ = [
            ("dwSize", wt.DWORD),
            ("cntUsage", wt.DWORD),
            ("th32ProcessID", wt.DWORD),
            ("th32DefaultHeapID", ctypes.POINTER(ctypes.c_ulong)),
            ("th32ModuleID", wt.DWORD),
            ("cntThreads", wt.DWORD),
            ("th32ParentProcessID", wt.DWORD),
            ("pcPriClassBase", wt.LONG),
            ("dwFlags", wt.DWORD),
            ("szExeFile", wt.WCHAR * 260),
        ]

    snap = kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if snap == INVALID_HANDLE_VALUE:
        raise ctypes.WinError()
    results: list[ProcessInfo] = []
    try:
        entry = PROCESSENTRY32W()
        entry.dwSize = ctypes.sizeof(PROCESSENTRY32W)
        if not kernel32.Process32FirstW(snap, ctypes.byref(entry)):
            return results
        while True:
            if entry.szExeFile.lower() == target:
                pid = int(entry.th32ProcessID)
                sid = wt.DWORD(0)
                if kernel32.ProcessIdToSessionId(pid, ctypes.byref(sid)):
                    if session_id is None or int(sid.value) == session_id:
                        img = _query_process_image(pid)
                        results.append(ProcessInfo(pid=pid, session_id=int(sid.value), image_path=img))
            if not kernel32.Process32NextW(snap, ctypes.byref(entry)):
                break
    finally:
        kernel32.CloseHandle(snap)
    return results


def _query_process_image(pid: int) -> str:
    kernel32 = ctypes.windll.kernel32
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return ""
    try:
        size = wt.DWORD(32768)
        buf = ctypes.create_unicode_buffer(size.value)
        if kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size)):
            return buf.value
        return ""
    finally:
        kernel32.CloseHandle(handle)


def stop_process(pid: int, timeout_s: float = 5.0) -> None:
    kernel32 = ctypes.windll.kernel32
    handle = kernel32.OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, False, pid)
    if not handle:
        raise ctypes.WinError()
    try:
        if not kernel32.TerminateProcess(handle, 1):
            raise ctypes.WinError()
        res = kernel32.WaitForSingleObject(handle, int(timeout_s * 1000))
        if res != WAIT_OBJECT_0:
            raise RuntimeError(f"Process {pid} did not exit within {timeout_s}s.")
    finally:
        kernel32.CloseHandle(handle)


def quote_win_args(args: Sequence[str]) -> str:
    return subprocess.list2cmdline([str(a) for a in args])


def run_elevated(executable: Path, args: Sequence[str], hidden: bool = True) -> int:
    class SHELLEXECUTEINFOW(ctypes.Structure):
        _fields_ = [
            ("cbSize", wt.DWORD),
            ("fMask", wt.ULONG),
            ("hwnd", wt.HWND),
            ("lpVerb", wt.LPCWSTR),
            ("lpFile", wt.LPCWSTR),
            ("lpParameters", wt.LPCWSTR),
            ("lpDirectory", wt.LPCWSTR),
            ("nShow", ctypes.c_int),
            ("hInstApp", wt.HINSTANCE),
            ("lpIDList", ctypes.c_void_p),
            ("lpClass", wt.LPCWSTR),
            ("hkeyClass", wt.HKEY),
            ("dwHotKey", wt.DWORD),
            ("hIcon", wt.HANDLE),
            ("hProcess", wt.HANDLE),
        ]

    shell32 = ctypes.windll.shell32
    kernel32 = ctypes.windll.kernel32
    info = SHELLEXECUTEINFOW()
    info.cbSize = ctypes.sizeof(SHELLEXECUTEINFOW)
    info.fMask = SEE_MASK_NOCLOSEPROCESS
    info.lpVerb = "runas"
    info.lpFile = str(executable)
    info.lpParameters = quote_win_args(args)
    info.nShow = SW_HIDE if hidden else SW_SHOWNORMAL
    if not shell32.ShellExecuteExW(ctypes.byref(info)):
        err = ctypes.GetLastError()
        if err == ERROR_CANCELLED:
            return ERROR_CANCELLED
        raise ctypes.WinError(err)
    try:
        kernel32.WaitForSingleObject(info.hProcess, 0xFFFFFFFF)
        code = wt.DWORD(1)
        if not kernel32.GetExitCodeProcess(info.hProcess, ctypes.byref(code)):
            raise ctypes.WinError()
        return int(code.value)
    finally:
        kernel32.CloseHandle(info.hProcess)


def run_robocopy(src: Path, dst: Path, extra_args: Sequence[str] = ()) -> None:
    robocopy = windir() / "System32" / "robocopy.exe"
    cmd = [
        str(robocopy),
        str(src),
        str(dst),
        "/E",
        "/XJ",
        "/COPY:DAT",
        "/DCOPY:DAT",
        "/R:0",
        "/W:0",
        "/NFL",
        "/NDL",
        "/NJH",
        "/NJS",
        "/NP",
        *extra_args,
    ]
    proc = subprocess.run(cmd, creationflags=CREATE_NO_WINDOW)
    if proc.returncode >= 8:
        raise RuntimeError(f"Robocopy failed ({proc.returncode}): {src}")


def build_task_xml(
    *,
    execute: str,
    arguments: str,
    user_id: str | None = None,
    description: str,
    run_level: str = "LeastPrivilege",
    at_logon_user: str | None = None,
    delay: str | None = None,
    execution_limit: str = "PT1H",
    start_when_available: bool = False,
    group_id: str | None = None,
    logon_type: str | None = "InteractiveToken",
    security_descriptor: str | None = None,
) -> str:
    triggers = ""
    if at_logon_user:
        delay_xml = f"<Delay>{xml_escape(delay)}</Delay>" if delay else ""
        triggers = (
            "  <Triggers>\n"
            "    <LogonTrigger>\n"
            f"      <Enabled>true</Enabled>\n"
            f"      <UserId>{xml_escape(at_logon_user)}</UserId>\n"
            f"      {delay_xml}\n"
            "    </LogonTrigger>\n"
            "  </Triggers>\n"
        )
    else:
        triggers = "  <Triggers />\n"
    swa = "true" if start_when_available else "false"
    if group_id:
        principal = f"      <GroupId>{xml_escape(group_id)}</GroupId>\n"
    else:
        principal = f"      <UserId>{xml_escape(user_id or '')}</UserId>\n"
        if logon_type:
            principal += f"      <LogonType>{xml_escape(logon_type)}</LogonType>\n"
    sddl = (
        f"    <SecurityDescriptor>{xml_escape(security_descriptor)}</SecurityDescriptor>\n"
        if security_descriptor
        else ""
    )
    return (
        '<?xml version="1.0" encoding="UTF-16"?>\n'
        '<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">\n'
        "  <RegistrationInfo>\n"
        f"    <Description>{xml_escape(description)}</Description>\n"
        f"{sddl}"
        "  </RegistrationInfo>\n"
        f"{triggers}"
        "  <Principals>\n"
        '    <Principal id="Author">\n'
        f"{principal}"
        f"      <RunLevel>{xml_escape(run_level)}</RunLevel>\n"
        "    </Principal>\n"
        "  </Principals>\n"
        "  <Settings>\n"
        "    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n"
        "    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n"
        "    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n"
        "    <AllowHardTerminate>true</AllowHardTerminate>\n"
        f"    <StartWhenAvailable>{swa}</StartWhenAvailable>\n"
        "    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\n"
        "    <AllowStartOnDemand>true</AllowStartOnDemand>\n"
        "    <Enabled>true</Enabled>\n"
        "    <Hidden>false</Hidden>\n"
        f"    <ExecutionTimeLimit>{xml_escape(execution_limit)}</ExecutionTimeLimit>\n"
        "  </Settings>\n"
        '  <Actions Context="Author">\n'
        "    <Exec>\n"
        f"      <Command>{xml_escape(execute)}</Command>\n"
        f"      <Arguments>{xml_escape(arguments)}</Arguments>\n"
        "    </Exec>\n"
        "  </Actions>\n"
        "</Task>\n"
    )


def scheduled_task_exists(name: str) -> bool:
    schtasks = windir() / "System32" / "schtasks.exe"
    proc = subprocess.run(
        [str(schtasks), "/Query", "/TN", name],
        capture_output=True,
        creationflags=CREATE_NO_WINDOW,
    )
    return proc.returncode == 0


def register_scheduled_task(
    *,
    name: str,
    execute: str,
    arguments: str,
    user_id: str | None = None,
    description: str,
    run_level: str = "LeastPrivilege",
    at_logon_user: str | None = None,
    delay: str | None = None,
    execution_limit: str = "PT1H",
    start_when_available: bool = False,
    group_id: str | None = None,
    logon_type: str | None = "InteractiveToken",
    security_descriptor: str | None = None,
) -> None:
    xml_text = build_task_xml(
        execute=execute,
        arguments=arguments,
        user_id=user_id,
        description=description,
        run_level=run_level,
        at_logon_user=at_logon_user,
        delay=delay,
        execution_limit=execution_limit,
        start_when_available=start_when_available,
        group_id=group_id,
        logon_type=logon_type,
        security_descriptor=security_descriptor,
    )
    schtasks = windir() / "System32" / "schtasks.exe"
    fd, tmp_name = tempfile.mkstemp(prefix="weasel-task-", suffix=".xml")
    tmp = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(xml_text.encode("utf-16"))
        proc = subprocess.run(
            [str(schtasks), "/Create", "/TN", name, "/XML", str(tmp), "/F"],
            capture_output=True,
            text=True,
            errors="replace",
            creationflags=CREATE_NO_WINDOW,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"schtasks /Create failed for {name}: {proc.stderr.strip() or proc.stdout.strip()}")
    finally:
        tmp.unlink(missing_ok=True)


def delete_scheduled_task(name: str) -> None:
    schtasks = windir() / "System32" / "schtasks.exe"
    subprocess.run(
        [str(schtasks), "/Delete", "/TN", name, "/F"],
        capture_output=True,
        creationflags=CREATE_NO_WINDOW,
    )


def move_file_delete_on_reboot(path: Path) -> None:
    if not ctypes.windll.kernel32.MoveFileExW(str(path), None, MOVEFILE_DELAY_UNTIL_REBOOT):
        raise ctypes.WinError()


def is_reparse_point(path: Path) -> bool:
    attrs = ctypes.windll.kernel32.GetFileAttributesW(str(path))
    return attrs != INVALID_FILE_ATTRIBUTES and bool(attrs & FILE_ATTRIBUTE_REPARSE_POINT)


def has_any_reparse_point(root: Path) -> bool:
    if is_reparse_point(root):
        return True
    for dirpath, dirnames, filenames in os.walk(root):
        base = Path(dirpath)
        for name in dirnames + filenames:
            if is_reparse_point(base / name):
                return True
    return False


def is_ntfs(path: Path) -> bool:
    drive = Path(path.anchor)
    fs_name = ctypes.create_unicode_buffer(64)
    if not ctypes.windll.kernel32.GetVolumeInformationW(
        str(drive), None, 0, None, None, None, fs_name, len(fs_name)
    ):
        raise ctypes.WinError()
    return fs_name.value.upper() == "NTFS"


def set_private_acl(path: Path, grants: Sequence[str], owner: str | None = None) -> None:
    icacls = windir() / "System32" / "icacls.exe"
    cmd = [str(icacls), str(path), "/inheritance:r"]
    for grant in grants:
        cmd.extend(["/grant:r", grant])
    proc = subprocess.run(cmd, capture_output=True, text=True, errors="replace", creationflags=CREATE_NO_WINDOW)
    if proc.returncode != 0:
        raise RuntimeError(f"icacls failed for {path}: {proc.stderr.strip() or proc.stdout.strip()}")
    if owner:
        proc = subprocess.run(
            [str(icacls), str(path), "/setowner", owner],
            capture_output=True,
            text=True,
            errors="replace",
            creationflags=CREATE_NO_WINDOW,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"icacls /setowner failed for {path}: {proc.stderr.strip() or proc.stdout.strip()}")


class _OVERLAPPED(ctypes.Structure):
    _fields_ = [
        ("Internal", ctypes.c_size_t),
        ("InternalHigh", ctypes.c_size_t),
        ("Offset", wt.DWORD),
        ("OffsetHigh", wt.DWORD),
        ("hEvent", wt.HANDLE),
    ]


class WinFileLock:
    """Exclusive byte-range lock on byte 0..1 using Win32 LockFileEx."""

    def __init__(self, path: Path) -> None:
        self.path = path
        self.handle: int | None = None

    def acquire(self) -> None:
        kernel32 = ctypes.windll.kernel32
        handle = kernel32.CreateFileW(
            str(self.path),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        if handle == INVALID_HANDLE_VALUE:
            raise ctypes.WinError()
        ov = _OVERLAPPED()
        if not kernel32.LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            ctypes.byref(ov),
        ):
            err = ctypes.GetLastError()
            kernel32.CloseHandle(handle)
            raise ctypes.WinError(err)
        self.handle = handle

    def release(self) -> None:
        if self.handle is not None:
            kernel32 = ctypes.windll.kernel32
            ov = _OVERLAPPED()
            kernel32.UnlockFileEx(self.handle, 0, 1, 0, ctypes.byref(ov))
            kernel32.CloseHandle(self.handle)
            self.handle = None


def install_layout_or_tip(api_tip: str, flags: int) -> bool:
    input_dll = ctypes.WinDLL("input.dll", use_last_error=True)
    input_dll.InstallLayoutOrTip.argtypes = [wt.LPCWSTR, wt.DWORD]
    input_dll.InstallLayoutOrTip.restype = wt.BOOL
    return bool(input_dll.InstallLayoutOrTip(api_tip, flags))


def read_user_input_state() -> dict[str, Any]:
    key_path = r"Control Panel\International\User Profile"
    default_tip: str | None = None
    languages: list[dict[str, Any]] = []
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key_path) as root:
        try:
            default_tip, _ = winreg.QueryValueEx(root, "InputMethodOverride")
        except FileNotFoundError:
            default_tip = None
        try:
            lang_tags, _ = winreg.QueryValueEx(root, "Languages")
        except FileNotFoundError:
            lang_tags = []
        for tag in lang_tags:
            tips_with_order: list[tuple[int, str]] = []
            try:
                with winreg.OpenKey(root, tag) as sub:
                    idx = 0
                    while True:
                        try:
                            name, val, vtype = winreg.EnumValue(sub, idx)
                        except OSError:
                            break
                        idx += 1
                        if vtype == winreg.REG_DWORD and re.match(r"^[0-9A-Fa-f]{4}:", name):
                            tips_with_order.append((int(val), name))
            except FileNotFoundError:
                pass
            tips_with_order.sort(key=lambda item: item[0])
            languages.append({"Tag": tag, "Tips": [name for _, name in tips_with_order]})
    return {"Default": default_tip, "Languages": languages}


def find_signtool() -> Path | None:
    found = shutil.which("signtool.exe")
    if found:
        return Path(found)
    kits_bin = program_files_32() / "Windows Kits" / "10" / "bin"
    if not kits_bin.is_dir():
        return None
    candidates = sorted(
        kits_bin.glob("*/x64/signtool.exe"),
        key=lambda p: tuple(int(x) for x in p.parents[1].name.split(".") if x.isdigit()),
        reverse=True,
    )
    return candidates[0] if candidates else None


class _FILETIME(ctypes.Structure):
    _fields_ = [("dwLowDateTime", wt.DWORD), ("dwHighDateTime", wt.DWORD)]


class _CRYPTOAPI_BLOB(ctypes.Structure):
    _fields_ = [("cbData", wt.DWORD), ("pbData", ctypes.c_void_p)]


class _CERT_INFO_PARTIAL(ctypes.Structure):
    _fields_ = [
        ("dwVersion", wt.DWORD),
        ("SerialNumber", _CRYPTOAPI_BLOB),
        ("SignatureAlgorithm_ObjId", ctypes.c_char_p),
        ("SignatureAlgorithm_Params", _CRYPTOAPI_BLOB),
        ("Issuer", _CRYPTOAPI_BLOB),
        ("NotBefore", _FILETIME),
        ("NotAfter", _FILETIME),
    ]


class _CERT_CONTEXT(ctypes.Structure):
    _fields_ = [
        ("dwCertEncodingType", wt.DWORD),
        ("pbCertEncoded", ctypes.POINTER(ctypes.c_ubyte)),
        ("cbCertEncoded", wt.DWORD),
        ("pCertInfo", ctypes.POINTER(_CERT_INFO_PARTIAL)),
        ("hCertStore", ctypes.c_void_p),
    ]


def find_code_signing_cert_thumbprint(common_name: str = "Weasel Rust Local Code Signing") -> str | None:
    crypt32 = ctypes.windll.crypt32
    crypt32.CertOpenStore.argtypes = [ctypes.c_void_p, wt.DWORD, ctypes.c_void_p, wt.DWORD, wt.LPCWSTR]
    crypt32.CertOpenStore.restype = ctypes.c_void_p
    crypt32.CertEnumCertificatesInStore.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    crypt32.CertEnumCertificatesInStore.restype = ctypes.POINTER(_CERT_CONTEXT)
    crypt32.CertGetNameStringW.argtypes = [
        ctypes.c_void_p,
        wt.DWORD,
        wt.DWORD,
        ctypes.c_void_p,
        wt.LPWSTR,
        wt.DWORD,
    ]
    crypt32.CertGetNameStringW.restype = wt.DWORD
    crypt32.CertGetCertificateContextProperty.argtypes = [
        ctypes.c_void_p,
        wt.DWORD,
        ctypes.c_void_p,
        ctypes.POINTER(wt.DWORD),
    ]
    crypt32.CertGetCertificateContextProperty.restype = wt.BOOL
    crypt32.CertCloseStore.argtypes = [ctypes.c_void_p, wt.DWORD]

    store = crypt32.CertOpenStore(
        ctypes.c_void_p(CERT_STORE_PROV_SYSTEM_W),
        0,
        None,
        CERT_SYSTEM_STORE_CURRENT_USER,
        "MY",
    )
    if not store:
        return None
    best: tuple[int, str] | None = None
    try:
        ctx = None
        while True:
            ctx = crypt32.CertEnumCertificatesInStore(store, ctx)
            if not ctx:
                break
            name_buf = ctypes.create_unicode_buffer(256)
            crypt32.CertGetNameStringW(
                ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, name_buf, len(name_buf)
            )
            if name_buf.value != common_name:
                continue
            sha1 = (ctypes.c_ubyte * 20)()
            size = wt.DWORD(20)
            if not crypt32.CertGetCertificateContextProperty(
                ctx, CERT_SHA1_HASH_PROP_ID, sha1, ctypes.byref(size)
            ):
                continue
            not_after = ctx.contents.pCertInfo.contents.NotAfter
            expiry = (not_after.dwHighDateTime << 32) | not_after.dwLowDateTime
            thumb = bytes(sha1[: size.value]).hex().upper()
            if best is None or expiry > best[0]:
                best = (expiry, thumb)
    finally:
        crypt32.CertCloseStore(store, 0)
    return best[1] if best else None


def sign_pe_file(path: Path, thumbprint: str) -> None:
    signtool = find_signtool()
    if not signtool:
        raise RuntimeError("signtool.exe was not found in PATH or Windows Kits.")
    proc = subprocess.run(
        [str(signtool), "sign", "/fd", "SHA256", "/sha1", thumbprint, "/s", "My", str(path)],
        capture_output=True,
        text=True,
        errors="replace",
        creationflags=CREATE_NO_WINDOW,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"Signing {path.name} failed: {proc.stderr.strip() or proc.stdout.strip()}")


def find_msvc_and_sdk(architecture: str) -> tuple[Path, Path, Path]:
    pf32 = program_files_32()
    vswhere = pf32 / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    proc = subprocess.run(
        [
            str(vswhere),
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
        ],
        capture_output=True,
        text=True,
        errors="replace",
        creationflags=CREATE_NO_WINDOW,
    )
    vs = proc.stdout.strip()
    if not vs:
        raise RuntimeError("Visual Studio with C++ desktop tools is required.")
    msvc_root = Path(vs) / "VC" / "Tools" / "MSVC"
    toolsets = sorted(
        [
            d
            for d in msvc_root.iterdir()
            if d.is_dir() and (d / "bin" / "Hostx64" / architecture / "cl.exe").is_file()
        ],
        key=lambda d: tuple(int(x) for x in d.name.split(".") if x.isdigit()),
        reverse=True,
    )
    if not toolsets:
        raise RuntimeError(f"No {architecture} MSVC compiler found.")
    kits = pf32 / "Windows Kits" / "10"
    sdks = sorted(
        [
            d
            for d in (kits / "Include").iterdir()
            if d.is_dir() and (d / "winrt" / "wrl" / "client.h").is_file()
        ],
        key=lambda d: tuple(int(x) for x in d.name.split(".") if x.isdigit()),
        reverse=True,
    )
    if not sdks:
        raise RuntimeError("A Windows SDK with WRL headers is required.")
    return toolsets[0], kits, sdks[0]


def now_stamp() -> str:
    return datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
