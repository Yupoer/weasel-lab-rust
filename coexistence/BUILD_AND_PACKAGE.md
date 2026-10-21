# Isolated frontend build and package source

This workflow never runs a frontend, engine DLL, installer, regsvr32, deployer,
generator, service-control command or newly built test. Build success proves
compilation/linking only. Runtime, coexistence, UI, data, learning, performance,
installation/uninstallation and recovery validation are separate gates.

## Reproduce compile/link

Prerequisites are Microsoft VS 2022 v143 14.44.35207 with ATL and SDK 26100,
WTL/public WinSparkle files from this checkout, Boost 1.89.0 headers and matching
release static `/MT` libraries for each architecture. The local `weasel.props`
contains version 0.17.4.1 and v143; the four public Rime API headers are staged
under ignored `include`, and the corresponding official 1.17.0 import library
is staged under ignored `lib` (x86) or `lib64` (x64). An import library is not
proof that a particular engine implementation has been packaged or tested.

The build script accepts an explicitly staged dependency directory. It does not
download/build dependencies or retry denied tools. The approved dependency build
evidence belongs to the task workspace, not to user data or the repository.

Run `coexistence/Build-Frontend.ps1` with `-Platform x64` or `Win32`, `-Stage
Compile` or `Build`, a fresh `-EvidenceDirectory` in the task workspace, the
staged `-BoostRoot` and architecture-matched `-DependencyDirectory`. Project
order builds libraries before consumers; references are not recursively built.
Setup has only Win32 configurations upstream, so its cross-architecture controller
is built in the Win32 pass. x64 plus Win32 passes cover all nine projects.

`-CapsOsPassThrough` explicitly enables the Lab-only
`WEASEL_LAB_CAPS_OS_PASSTHROUGH=1` frontend policy. The switch defaults off and is
recorded in `build-inputs.json`. The intended no-toggle package must pair an ON
frontend build with the reviewed ON engine build; an OFF build remains available
as a controlled baseline, not as a completed no-toggle delivery.

The script audits project imports/custom commands, disables user/Directory.Build
imports and all pre/post events, uses `/m:1 /nr:false`, `/MT` project settings,
UTF-8 and `/Z7 /Y-`, and embeds no external debug PDB. This last diagnostic setting
avoids the observed external PDB manager mismatch; diagnostic PDBs are unavailable
in these images. It changes no input method feature or benchmark workload.

Fresh per-run `artifacts/<platform>` folders, logs, results and actual-file hashes
are retained. PE architecture is read from bytes, never by loading the module.
All project `Link.OutputFile` entries now use `$(OutDir)$(TargetName)$(TargetExt)`.
Previously TargetName printed Lab paths while the linker wrote old basenames;
the old workspace images remain evidence only. No virtualization explanation was
established and no current Program Files installation was involved.

## Build an inert package

`New-LabPackage.ps1 -InputsManifest <local.json> -Destination <fresh-workspace-dir>`
copies explicit hash-pinned files only. Input JSON has `capslock_toggles_ascii:
false`, `source_evidence` describing exact frontend/engine commits/builds, and a
`files` array of `{path, source, sha256}` objects. Every `source` must be an already
staged task-workspace file. User databases are not part of this payload.

The standard layout has x64 `WeaselLabServer.exe`, `WeaselLabDeployer.exe`,
`rime.dll`, `WinSparkle.dll`, Win32 `WeaselLabSetup.exe`, `start_service.bat`,
`x86/weasellab.dll`, `x64/weasellabx64.dll`, and the complete shared-data tree
under `data/`. Optional IMM build artifacts stay architecture-specific and are
not installed into Windows system directories or registered by this adapter.
The builder includes the controller/module, creates the shared owner marker,
rejects reparse paths, validates file hashes and PE machines, and emits
`package-manifest.json` beside `payload/`. It sets runtime/install-ready false.
An actual package still requires complete shared data, dependency closure and
the intended Caps engine build; the builder is not a substitute for those checks.

## Installer/uninstaller ownership

`Manage-Lab.ps1` defaults to a read-only plan. `LabPackage.psm1` has a source-level
`ReviewedRuntimeAdapterEnabled = false` gate. Arguments, environment variables,
registry keys and receipts cannot enable it. The old Setup/NSIS/upgrade/download
entry points retain their independent gates. Do not flip any gate merely because
the user wants eventual installation. First review exact hashes/effects and obtain
the necessary action-time safety approval for the intended isolated test context.

The native adapter source targets only the fixed Program Files Lab product root
and fixed independent user-data root. It refuses replacement/upgrade, links,
foreign/unexpected files or hashes, duplicate private COM registrations, unexpected
HKCU merged COM/Classes TIP entries, mismatched registry values and missing
ownership. It registers the two private TSF modules from their own install paths,
enables only the named Lab profile with InstallLayoutOrTip flags 0, and writes
only Lab frontend values in both registry views and its own uninstall entry.
It never starts/stops a server, creates startup/service entries, invokes an old
uninstaller/updater, selects a default, synchronizes, or writes original data.
Uninstall refuses a running Lab server rather than stopping it automatically.
Only exact manifest-owned files and values are removed; shared registry parents
and both original and Lab learned user data are preserved. Directories are removed
only when empty, with no recursive delete or reboot-delayed replacement/deletion.

The active/default Lab profile guard is not implemented or VM-validated yet.
`ReviewedUninstallProfileGuardEnabled` therefore remains a second source-level
false gate. Even enabling the general runtime adapter cannot perform uninstall.
Unregistering an active/default TIP can cause Windows to select a fallback without
an explicit SetDefault call; absence of such a call is not proof of no default
impact. A future approved test must verify detection and require manual profile
selection/default changes before removal, without automatically switching either
input method. This is an explicit uninstaller completion blocker.

Before installation, the independent Lab user tree must already be seeded and
audited from the verified dated backup. A marker alone does not audit Lua, absolute
YAML paths, hard links or synchronization targets. The data-seed audit contract and
exact logical database equality are mandatory pre-activation evidence; missing
evidence keeps the runtime gate closed. This installer never copies live userdb.

## Partial failure and recovery

The first freshly created Lab directory immediately receives an ownership receipt
containing the exact manifest and digest, before copying or native registration.
Progress/error status is persisted after every operation through a same-directory
atomic `next`-receipt rename. A failure stops and reports partial state; no process
kill, global rollback, old-version fallback or broad registry cleanup is attempted.
If creating that first directory itself fails, only empty Lab directories may have
been created and must be assessed explicitly.

For a valid receipt marked incomplete/uninstalling, cleanup may tolerate missing
manifest files, while every present file must still match its digest and all
unexpected files are refused. Unregistration is skipped only if no private COM
registration exists. A registered module that is missing or altered blocks cleanup:
restore exactly that file from the independently hash-verified original package,
with separate review/approval if needed, then regenerate/review the uninstall plan.
Malformed receipts, mismatched pending receipts, unknown files or foreign COM paths
also block native cleanup and require an explicit manifest-scoped recovery plan.
Learned user data is always retained. These failure/recovery paths need VM tests;
source implementation and pure tests are not proof of successful rollback.
The public controller and native adapter now share `Get-LabOwnedReceipt`, including
manifest digest, known status, pending-journal and present-file hash validation.
Pure tests cover that public preflight for complete and partial receipts.

## Exact unfinished feature/runtime gates

The schema-download UI currently explains that a Lab-only helper is unvalidated.
Copied existing schemas, dictionaries, Onion mixins, learning and UI configuration
must remain intact. This temporary distribution gate is a user-visible difference,
not a performance optimization or a finished equivalent experience. To restore the
user-invoked feature, implement and review `rime-install-lab` as a manifest-hashed
helper at the fixed owned Lab root, with no registry-selected/PATH helper or old
directory fallback. It must use only the independently audited Lab user/shared
roots, explicit download provenance, bounded UI/job reporting, and no write-back
or automatic synchronization to the original. No downloads/helper execution are
authorized by this source plan. Binary updates require an equivalent Lab-only
distribution path; the original WinSparkle feed remains blocked.

TSF install/user-directory menu actions now verify local Lab ownership and fixed roots
before filesystem access; the original `%APPDATA%/Rime` fallback is removed. Both
startup paths use a dedicated worker that holds a normal loader reference obtained
with `GetModuleHandleEx(FROM_ADDRESS)` before `CreateThread`. It owns no TSF object
or client state, releases all C++ objects and the independent startup semaphore,
then uses `FreeLibraryAndExitThread` so no worker code returns into an unloaded DLL.
Allocation/thread failures release their resources. The semaphore limits overlapping
launch workers. Reconnection is left to the next normal apartment-thread callback.
See [Microsoft FreeLibraryAndExitThread](https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-freelibraryandexitthread)
and [GetModuleHandleExW](https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-getmodulehandleexw).
These changes close source-level lifetime risks, but need focused
activation/deactivation/startup/unload UI regression.
It does not prove the reported live hang had this cause or that hangs are eliminated.

Rime backend/deployer traits explicitly use `rime.weasellab` and the independent
`%LOCALAPPDATA%/WeaselLab/logs` root. This root rejects unresolved/UNC/reparse paths;
error tips refer to that same root. No Windows Temp enumeration is performed.

Use `Test-Identity.ps1` and `Test-PackagePolicy.ps1` for static/pure checks. Then,
only in an approved disposable Windows environment, validate both architectures,
original/new concurrent profiles/backends, default selection, independent locks and
learning, Onion/Lua/UI/Caps/Shift behavior, dependency closure, partial failures,
uninstall/recovery and unchanged original files/registry/process/data. No current
computer runtime or installation has been performed by these scripts.
