# Lab-only manual return and removal plan

This is a reviewable future procedure, not permission to execute it. Nothing in
this document starts, stops, registers, unregisters or deletes an input method.
Installation/registration, manual trial selection and later removal have separate
exact action scopes. The current automatic Uninstall entry remains failclosed.

## Return to the previous typing experience

The original Weasel installation and data remain in place. If the trial is not
useful, the user can select the original input method or English in the Windows
input selector. This manual selection needs no original service restart,
redeployment, DLL replacement or data restore. Do not copy Lab dictionaries or
learning back to the original. The Lab server can be exited by the user through
its own menu; automation must not kill either server. If its identity cannot be
distinguished, leave it alone and use the sign-out route below instead.

This practical return route does not require immediate binary deletion. Leaving
isolated, inactive Lab files and learning data is preferable to unsafe cleanup.

## User-controlled Windows removal prerequisites

1. Save work in open applications. Select the original input method or English.
   Check Advanced keyboard settings: if Lab was manually made the default by the
   user, the user must select a non-Lab default before removal. The installer and
   cleanup tools never choose a default or restore one automatically.
2. In Windows 11 Settings, open **Time & language > Language & region**. Under the
   language containing Lab (normally Chinese Traditional/Taiwan), choose **Language
   options > Keyboards**, then Remove **Weasel Lab (Experimental)** / the exact Lab
   display name. Keep the original Weasel and all other keyboards. If Lab is shown
   under another display-language entry, locate that exact keyboard there. Do not
   remove the whole Chinese language or an original keyboard. Windows labels can
   vary; an ambiguous/missing Remove action is a reason to stop, not to edit other
   input methods or broad registry trees.
3. Only when the user explicitly chooses this later removal action, sign out and
   sign back in after the explicit Lab keyboard removal, without
   selecting or launching Lab again. This is a user action, not an automatic
   restart/sign-out command. Record which Windows account/session was used and
   that removal preceded the new session. The Lab installer creates no login
   startup entry and does not set a default. Sign-out ends the user's applications
   and original server session too; installation approval never authorizes this
   action, and no tool automates it. Other users who selected Lab must do
   the equivalent removal/sign-out first; do not inspect or change their profiles
   without authorization.

Microsoft documents the keyboard removal UI in [Manage language and keyboard/input
layout settings](https://support.microsoft.com/en-us/windows/hardware/input-devices/manage-the-language-and-keyboard-input-layout-settings-in-windows).

## Evidence required before any binary cleanup

Collect these read-only facts on the actual host after the preceding user actions.
Current restricted-tool process visibility is not proof of host-wide absence.
Do not retry previously denied original Rime/event/Temp access for these checks.

| Evidence | Required result and stop condition |
| --- | --- |
| Current user input-method list | The exact Lab CLSID/profile pair is absent from every `Get-WinUserLanguageList` InputMethodTips entry. Preserve all non-Lab entries. If the query is unavailable or incomplete, stop. |
| Current user default | `Get-WinDefaultInputMethodOverride` must not identify Lab. If it returns no override, Windows derives the choice from the user language list; that complete list must contain no Lab entry. If an explicit Lab override or conflicting evidence remains, the user must correct it in Settings; no automated Set command is used. |
| Private TIP enablement | Read only the private Lab CLSID/profile's per-user TIP keys in both registry views for all five registered language IDs (0804, 0404, 0c04, 1404, 1004). Every Lab profile is absent or explicitly disabled. Missing/unknown values do not override a contradictory enabled user-list/default result. Do not enumerate or modify original Rime keys or other profiles. |
| Lab server | No `WeaselLabServer.exe` process belonging to the planned Lab root is running. An unreadable/ambiguous matching process blocks cleanup; no process is killed. |
| Lab-loaded modules | No process has `weasellab.dll`, `weasellabx64.dll`, `weasellab.ime` or `weasellabx64.ime` loaded from the Lab root. Gather module evidence covering applicable interactive sessions/architectures, with access errors and coverage recorded. A sandbox listing, just the current PowerShell thread, or a silent no-match from a limited query is insufficient. Any loaded module or unresolved visibility blocks cleanup. Do not kill its host. |
| Installed ownership | `Get-LabOwnedReceipt` verifies private identity, manifest digest, valid status, pending receipt consistency, no reparse ancestry/unexpected files and every present file hash. A complete installation requires every owned file; only a valid partial receipt permits missing files. |
| Private COM ownership | For each architecture, exact Lab CLSID InprocServer32 points to the expected Lab DLL and its manifest hash. Unexpected HKCU merged COM/TIP entries or a different path blocks cleanup. No recursive cleanup of shared Classes/TIP parents. |
| Private frontend values | Existing values under `Software\WeaselLab\Frontend` and Lab's own uninstall metadata match the receipt/plan. A changed value blocks deletion; no original registry value is read or changed. |

The International queries are read-only Windows commands. They may be run through
the Windows-provided International module in a supported host; this is not a port
of the custom installer to Windows PowerShell 5.1. Microsoft describes
[the user language list](https://learn.microsoft.com/en-us/powershell/module/international/get-winuserlanguagelist)
and [default override/fallback behavior](https://learn.microsoft.com/en-us/powershell/module/international/get-windefaultinputmethodoverride).

Built-in elevated x64 `tasklist /m <exact-Lab-module-name>` output can support module
evidence; repeat for all four names and applicable architectures. As Microsoft
documents, `/m` [filters tasks by loaded DLL modules](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/tasklist).
Its no-match output alone is not proof that inaccessible processes or sessions
were inspected. If adequate coverage is unavailable, retain the inactive files
and arrange a separately reviewed host inspection; do not weaken the check.

## Exact Lab identity and allowed cleanup effects

- x64/backend install root: `C:\Program Files\WeaselLab\weasel-lab-0.17.4-lab1`.
- x86 install root: `C:\Program Files (x86)\WeaselLab\weasel-lab-0.17.4-lab1`.
  The 109-file logical manifest maps `x86/*` and `WeaselLabSetup.exe` to this root;
  all other paths map to the x64/backend root. Receipt and every owned file must
  be verified with the same two-root context using `Get-LabOwnedReceipt -Context`.
  Module-absence and cleanup evidence must cover both roots. Do not use the old
  single-root uninstall plan against a v2 installation; the automatic gate stays
  closed. Never recursively delete either family/Program Files parent.
- Preserved user root: `%APPDATA%\Rime-WeaselLab`. The full path differs on each
  computer and account; resolve it as the user who installed Lab.
- Installation identity: `{8089EBCF-BBAD-4B83-B260-6230F9671D2C}`.
- CLSID: `{7EC5F598-3354-4E6E-8FB5-2981D6B1EA65}`.
- Profile: `{4B15104A-50FE-4180-869A-73A46F958F28}`. DLL registration internally
  creates five language registrations (`0804`, `0404`, `0c04`, `1404`, `1004`) and
  16 TSF categories per architecture, initially disabled. The trial controller
  enables only `0404` with flags 0. The removal evidence must cover all five;
  the two top-level RegisterLabTsf operations are not just two registry writes.
- x86 module: `x86/weasellab.dll`; x64 module: `x64/weasellabx64.dll`.
- Private frontend key: `Software\WeaselLab\Frontend`, both views.
- Own metadata key: `Software\Microsoft\Windows\CurrentVersion\Uninstall\WeaselLab`.

Once all evidence passes, generate a fresh exact removal plan and obtain separate
approval for its hashes, effects and privileged invocation. Do not flip the
automatic Uninstall source gate merely because the manual prerequisites are claimed.
The existing controller validates receipt/files/registry ownership but does not yet
automatically establish the user/session/default/module evidence above. A one-time
reviewed manual cleanup can supply that evidence and perform only these operations:

1. Recheck the evidence immediately before cleanup. User-removed/disabled Lab must
   remain removed; do not activate it or run an additional profile/default switch.
2. Unregister only the hash-verified Lab TSF DLLs from their owned paths, using the
   Windows System32 x64 and SysWOW64 x86 `regsvr32.exe /u` respectively. This executes
   the custom DLL's unregister code and therefore needs its own precise approval.
   Their owned unregister implementation removes the five private language-profile
   registrations and private TSF category registrations; it must not be replaced
   with broad registry deletion. Verify each result before continuing. A missing registered DLL must first be
   restored from its exact reviewed package, under separate approval if needed.
3. Remove only exact matching owned Lab frontend/metadata values and empty Lab
   keys, then only manifest-listed files after immediately rechecking each hash.
   Never delete a shared registry parent, unexpected file or nonmatching value.
4. Preserve **all Lab user data**, including new learning and partial seed data.
   Remove the installation receipt last and directories only when empty. No
   recursive delete, forced unload, process kill, reboot-delayed removal, original
   unregistration or original data restore is used.
5. Recheck the private Lab COM/profile/registry entries and owned-file results.
   Keep the removal evidence and original install/package manifest. On any failure,
   stop and record the remaining state; leave the original input method in place.

A manual, action-specific trusted controller invocation does not require a permanent
cache-based elevated UninstallString. A durable automatic uninstaller is a deferred
convenience feature. It must not be described as an existing capability or used to
claim this cleanup has run. The reviewable trial installation's independent approval
can proceed separately when its own necessary tests/ownership checks pass.

## Partial installation or registration failure

An incomplete receipt records completed installation operations and each copied
seed file. Do not rerun Install over either existing root or silently remove a
partial seed. If no Lab profile was enabled or loaded, collect evidence of that
fact; do not assume it from a failed exit code. If any profile/native operation may
have succeeded, follow the same user-removal/sign-out and absence checks above.
Then approve only the cleanup needed for manifest-owned state actually present.
Missing/altered registered modules, conflicting receipts or foreign registry paths
require exact restoration/investigation before cleanup. Lab user data is retained.
If no adequate native evidence is available, leaving isolated inactive partial
files and receipts is the failclosed recovery state, not a completed rollback.
