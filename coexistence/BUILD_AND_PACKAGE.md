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

`Manage-Lab.ps1` defaults to a read-only plan. The runtime adapter is closed by
default. `Invoke-LabPlan` may open only its current invocation after validating a
separately reviewed exact action specification and its externally approved SHA256.
No generic enable flag, environment variable, registry key or receipt authorizes
an action. The old Setup/NSIS/upgrade/download entry points retain independent gates.

The narrow trial workflow is concrete: stage the final pinned package and separate
candidate user seed; run the necessary IPC no-replay/bounded-failure, Caps no-toggle
and representative candidate/commit/data-preservation smoke under their own exact
approval; review an Install action specification; obtain exact action-time approval;
then invoke the fixed-root installer with that specification's digest. Broad learning,
all-schema and performance qualification are deferred, and no 2x claim is implied.

`New-LabActionSpec -Manifest ... -Context ... -Action Install -TargetUserSid ...
-ComputerName ... -ExpiresUtc <UTC> -ReviewReference ... -SeedDescriptorSha256 ...`
is pure plan generation.
It does not run the adapter or provide consent. The resulting JSON binds the
manifest digest, canonical operation-plan digest, controller/module byte hashes,
fixed roots, target user SID, host, expiry (at most 24 hours when used), action and
no-original/default/startup effects. The reviewer approves that exact file SHA256.
`Manage-Lab.ps1 -Action Install -PackageDirectory ... -ActionSpecPath ...
-ExpectedActionSpecSha256 ... -SeedDescriptorPath ...` verifies it again; changed code, data plan, target,
action or expiry fails before native effects. The controller must already be
explicitly elevated; it never triggers UAC or switches users itself. The digest
check binds externally obtained approval; the JSON is not an authentication or
consent mechanism and must never be autoissued and immediately executed by an agent.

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

The active/default Lab profile guard is not implemented yet.
`ReviewedUninstallProfileGuardEnabled` therefore remains a second source-level
false gate. Even enabling the general runtime adapter cannot perform uninstall.
Unregistering an active/default TIP can cause Windows to select a fallback without
an explicit SetDefault call; absence of such a call is not proof of no default
impact. `ITfInputProcessorProfileMgr::GetActiveProfile` in the controller would
observe only that calling thread and cannot prove that another application is not
using Lab. A thread HKL language check also cannot identify one TSF service among
several sharing the Chinese locale. Therefore the code refuses removal rather than
pretending those queries prove safety. Manual prerequisites are that the user
select another profile in relevant applications, ensure Lab is not the Windows
default and stop only the Lab server. Those prerequisites alone are not machine
verified by this controller. An exact future uninstall action remains blocked until
adequate active/default evidence is implemented/reviewed; no automatic selection,
default restore, old-server stop or old-profile removal is permitted. This is the
specific remaining trial-uninstaller technical blocker, not a demand for exhaustive
production qualification. Installation and manual trial activation have separate
approval scopes and do not authorize uninstall or default changes.

This host has no `C:/Program Files/PowerShell/7/pwsh.exe`; its current PS7 tool
interpreter is under the user's `.cache/codex-runtimes/` tree. That path is not a
durable elevated uninstall controller. The trial therefore writes only its own
display/location/identity metadata and ownership receipts, with no UninstallString.
It does not install another PowerShell or port to Windows PowerShell 5.1. Installation
may be invoked by the current exact reviewed tool action, but automatic uninstall
is unavailable until a durable reviewed controller and safe active/default evidence
are provided. Do not describe this trial as fully reversible or runtime-validated.
That is an automatic-uninstaller limitation, not a reason to conflate an otherwise
reviewable trial Install with an unsafe action. The separate
[Lab-only manual return/removal plan](MANUAL_REMOVAL.md) documents user-controlled
keyboard removal and sign-out, required post-removal default/profile/module/server
and ownership evidence, and a separately approved manifest-scoped cleanup route.
It does not enable the automatic Uninstall gate or execute cleanup. A one-time
reviewed manual invocation need not create a persistent elevated cache entry.

Before installation, the independent candidate user tree must be staged and
audited from the verified dated backup. A marker alone does not audit Lua, absolute
YAML paths, hard links or synchronization targets. The candidate seed descriptor
must bind its dated snapshot, fresh byte-copy inventory, exact unchanged nine-DB
state, independent owner/sync identity, minimal installation.yaml relocations and
explicitly selected Lua deltas. Necessary startup/writable-path closure review and
representative data preservation smoke remain trial evidence. Full all-schema,
long-learning and first-sync qualification are deferred. This installer never copies
live userdb. Its exact reviewed Install operation explicitly includes importing the
336-file descriptor inventory into a fresh independent user root. Source files and
the completed destination are hash-verified, file writes use CreateNew byte copies,
the owner marker is copied last, and each copied file is recorded in the install
receipt before registration. Existing or partial user roots are preserved and block
a fresh install. Failure leaves the independent seed/receipt for explicit recovery;
uninstall never deletes learned user data. No import is authorized by merely
generating an action specification.
The user has explicitly accepted the October 20 dated dictionary/learning seed for
this trial. It is not current live weights, and no fresh original-server stop or
synchronization is required or authorized by that acceptance. Custom binary/runtime,
AppData import and installation approvals remain separate.

## Three-phase current-account trial installation (v2)

This is a concrete candidate plan, not installation approval. Classic machine TSF
registration needs an explicitly approved administrator phase. Only user is enabled;
this is not represented as a proven HKCU-only installation. The two fresh roots are
`C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1` and
`C:\Program Files (x86)\WeaselLab\weasel-lab-0.17.4-lab1`.
The x86 DLL/IMM files and x86 Setup executable map to the second root; other files
map to the first. Both private frontend registry views point to the owned x64
backend in the first root. The logical package remains 109 hash-pinned files.

1. **Seed**, the user's ordinary token only: verify the exact 336-file dated descriptor,
   create fresh `C:\Users\example\AppData\Roaming\Rime-WeaselLab`, copy with
   CreateNew and hash verification, owner marker last, journal every copied file.
2. **Machine**, an actual elevated administrator token, possibly another SID:
   create the two fresh version roots; create a missing `WeaselLab` family parent
   only when absent. Existing parents are read-only checked and unsafe permissions
   cause refusal, never a parent/global ACL rewrite. New roots/files have protected
   administrator ownership: SYSTEM/Administrators full control, Authenticated Users,
   ALL APPLICATION PACKAGES and ALL RESTRICTED APPLICATION PACKAGES read/execute.
   Copy the 109 pinned files and register only private Lab COM/TIP/category identities
   using System32/SysWOW64 regsvr32. Registration creates five disabled LANGID
   profiles (0804,0404,0c04,1404,1004) and 16 categories per architecture. Registration
   makes the TIP globally discoverable with default-enabled FALSE; only the separate
   user phase enables 0404. This is not private machine registration for one user.
   No administrator
   AppData is resolved/copied and no profile is enabled for the administrator.
3. **Enable**, the user's ordinary token only: require complete matching Seed and
   protected Machine receipts, both root/file ownership policies, all installed
   hashes and exact HKLM COM/frontend paths; reject HKCU private COM shadows.
   Enable only Lab 0404 using System32 input.dll InstallLayoutOrTip flags 0.

`Manage-Lab.ps1 -Action PlanInstall -Phase Seed|Machine|Enable -PackageDirectory
<sealed-v2> -SeedDescriptorPath <pinned-descriptor>` produces a read-only plan.
Each actual `-Action Install` additionally requires its own `-ActionSpecPath` and
`-ExpectedActionSpecSha256`, separately approved at action time. `New-LabPhaseSpec`
binds phase, common transaction, user SID, EXAMPLE-PC, fixed roots, payload/module/
controller/seed hashes, canonical operation plan, role and UTC expiry (at most 24h).
Machine binds the exact Seed spec SHA; Enable binds both predecessor spec SHAs.
A digest or expiry alone is not human consent. No automatic UAC relaunch exists.
The previous combined Install entry is disabled; there is no upgrade/overwrite.

Machine persists an administratively protected receipt, exact actor and target SID,
spec digests and every completed operation. A pending journal/partial transaction
blocks Enable and requires explicit recovery. User receipts cannot supply arbitrary
machine commands or select different roots. No phase starts/selects Lab, creates a
startup/service entry, changes default, syncs or writes back to original data.
Later manual Lab selection can load the custom TSF DLL and start its independent
server; that runtime/manual-trial scope remains a separate necessary approval.

After any future approved Enable, root will perform a read-only comparison with
`evidence/USER-INPUT-PROFILE-BASELINE-20261021.json`: non-Lab old Weasel 0404 and
English 0409 entries and the null default override must remain unchanged. Flags 0
states intent; it does not replace host verification. If comparison differs, stop
and report; do not automatically restore/change a default or other input method.

The current automatic uninstaller remains closed, without an ephemeral cached
PowerShell UninstallString. See MANUAL_REMOVAL.md for a separately approved manual
route covering both roots and preserving all Lab learning. UI coexistence and
removal are not yet verified on this host; no production-readiness/2x claim is made.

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
