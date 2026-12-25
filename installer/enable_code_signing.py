"""Create and trust a local code-signing certificate for Weasel Rust TIP DLLs (requires Administrator)."""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import win_utils  # noqa: E402

COMMON_NAME = "Weasel Rust Local Code Signing"


def create_cert_with_certreq(cer_path: Path) -> None:
    inf_text = (
        "[Version]\n"
        'Signature="$Windows NT$"\n'
        "\n"
        "[NewRequest]\n"
        f'Subject = "CN={COMMON_NAME}"\n'
        "KeySpec = 2\n"
        "KeyLength = 3072\n"
        "Exportable = FALSE\n"
        "MachineKeySet = FALSE\n"
        "SMIME = FALSE\n"
        "PrivateKeyArchive = FALSE\n"
        "UserProtected = FALSE\n"
        "UseExistingKeySet = FALSE\n"
        'ProviderName = "Microsoft Software Key Storage Provider"\n'
        "ProviderType = 0\n"
        "RequestType = Cert\n"
        "KeyUsage = 0x80\n"
        "HashAlgorithm = sha256\n"
        "ValidityPeriod = Years\n"
        "ValidityPeriodUnits = 10\n"
        "\n"
        "[EnhancedKeyUsageExtension]\n"
        "OID=1.3.6.1.5.5.7.3.3\n"
    )
    with tempfile.TemporaryDirectory(prefix="weasel-cert-") as tmp:
        inf_path = Path(tmp) / "request.inf"
        inf_path.write_text(inf_text, encoding="ascii")
        certreq = win_utils.windir() / "System32" / "certreq.exe"
        proc = subprocess.run(
            [str(certreq), "-new", "-q", str(inf_path), str(cer_path)],
            capture_output=True,
            text=True,
            errors="replace",
        )
        if proc.returncode != 0:
            raise RuntimeError(f"certreq failed: {proc.stderr.strip() or proc.stdout.strip()}")


def export_existing_cert(thumbprint: str, cer_path: Path) -> None:
    certutil = win_utils.windir() / "System32" / "certutil.exe"
    proc = subprocess.run(
        [str(certutil), "-user", "-exportPFX", "-?"],
        capture_output=True,
    )
    _ = proc
    # Export public certificate only from CurrentUser\My using certutil -user -store / decode or CryptoAPI.
    import ctypes
    import ctypes.wintypes as wt

    crypt32 = ctypes.windll.crypt32
    store = crypt32.CertOpenStore(
        ctypes.c_void_p(win_utils.CERT_STORE_PROV_SYSTEM_W),
        0,
        None,
        win_utils.CERT_SYSTEM_STORE_CURRENT_USER,
        "MY",
    )
    if not store:
        raise ctypes.WinError()
    try:
        ctx = None
        while True:
            ctx = crypt32.CertEnumCertificatesInStore(store, ctx)
            if not ctx:
                break
            sha1 = (ctypes.c_ubyte * 20)()
            size = wt.DWORD(20)
            if crypt32.CertGetCertificateContextProperty(
                ctx, win_utils.CERT_SHA1_HASH_PROP_ID, sha1, ctypes.byref(size)
            ):
                if bytes(sha1[: size.value]).hex().upper() == thumbprint.upper():
                    raw = ctypes.string_at(ctx.contents.pbCertEncoded, ctx.contents.cbCertEncoded)
                    cer_path.write_bytes(raw)
                    return
    finally:
        crypt32.CertCloseStore(store, 0)
    raise RuntimeError(f"Certificate {thumbprint} not found in CurrentUser\\My.")


def main() -> int:
    if not win_utils.is_admin():
        raise RuntimeError("Run this script as Administrator.")

    with tempfile.TemporaryDirectory(prefix="weasel-signing-") as tmp:
        cer_path = Path(tmp) / "weasel-rust-signing.cer"
        thumbprint = win_utils.find_code_signing_cert_thumbprint(COMMON_NAME)
        if not thumbprint:
            create_cert_with_certreq(cer_path)
            thumbprint = win_utils.find_code_signing_cert_thumbprint(COMMON_NAME)
            if not thumbprint:
                raise RuntimeError("Created certificate was not found in CurrentUser\\My.")
        else:
            export_existing_cert(thumbprint, cer_path)

        certutil = win_utils.windir() / "System32" / "certutil.exe"
        for store in ("Root", "TrustedPublisher"):
            proc = subprocess.run(
                [str(certutil), "-addstore", "-f", store, str(cer_path)],
                capture_output=True,
                text=True,
                errors="replace",
            )
            if proc.returncode != 0:
                raise RuntimeError(f"certutil -addstore {store} failed: {proc.stderr.strip() or proc.stdout.strip()}")

    print(f"Trusted code-signing certificate {thumbprint}")
    proc = subprocess.run([sys.executable, str(HERE / "auto_update.py"), "--force"])
    return proc.returncode


if __name__ == "__main__":
    sys.exit(main())
