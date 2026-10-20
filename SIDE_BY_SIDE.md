# Weasel Lab side-by-side source profile

This branch is source preparation, not an installed or runtime-verified IME.
It must never replace, upgrade, stop or uninstall the original Weasel product.
The user chooses when to test Lab and when, separately, to remove the old product.

## Identity contract

| Surface | Lab identity |
| --- | --- |
| Display | 小狼毫實驗版 (Weasel Lab) / Weasel Lab (Experimental) |
| Product / distribution code | WeaselLab |
| Planned installation | `%ProgramFiles%\WeaselLab\weasel-lab-0.17.4-lab1` |
| User data | fixed `%APPDATA%\Rime-WeaselLab`; no registry override/fallback |
| Shared data | Lab executable directory `data` |
| Data ownership | both data roots require `.weasel-lab-owner` with the fixed installation ID |
| User / machine settings | `Software\WeaselLab\Frontend`, respective WOW64 views |
| Parent key | `Software\WeaselLab`; never `Software\Rime` |
| IPC window / pipe prefix | `WeaselLabIPCWindow_1.0` / `WeaselLabNamedPipe` |
| Server mutex prefix | `(WEASEL-LAB)Furandoru-` plus existing user suffix |
| Deployer mutexes | `WeaselLabDeployerMutex`, `WeaselLabDeployerExclusiveMutex` |
| Server / deployer / setup | `WeaselLabServer.exe`, `WeaselLabDeployer.exe`, `WeaselLabSetup.exe` |
| TSF / legacy IMM modules | `weasellab.dll` / `weasellab.ime`; architecture suffixes remain distinct |
| Legacy IMM UI window | `WeaselLabUIClass` |
| Service name | `WeaselLabInputService`; no service installation is performed here |
| Logs / WER | `%LOCALAPPDATA%\WeaselLab\logs`, `LocalDumps\WeaselLabServer.exe` |
| Planned startup value | `WeaselLabServer`, opt-in only; no value is written here |
| Planned uninstall entry | `...\Uninstall\WeaselLab`, separate from original |

Private COM CLSID, profile, language-bar, display-attribute and preserved-key GUIDs
are fixed in `include/WeaselLabIdentity.h`, shared by Setup and the TSF DLL.
`coexistence/identity.json` is the machine-readable contract. Windows system category,
compartment and language GUIDs intentionally retain their system-defined values.

## Data and learning

Seed only a fresh Lab staging tree from the quiescent 451-file verified backup.
Never open the old live user directory, point Lab at it, or copy from it during use.
Preserve all userdb values, dictionaries, mixins, Lua and UI options. Relocate copied
installation/sync metadata to the Lab tree and assign a distinct installation ID.
Audit all reachable Lua/config absolute paths before activation. The ownership marker
does not audit Lua. Do not create directory junctions or links to the old tree.

After seeding, old and Lab learning diverge. No automatic synchronization, merge or
write-back to the original is permitted. Each version retains its own userdb locks.

## Fail-closed packaging and update policy

The old NSIS upgrade/uninstall script, batch install/uninstall and generic schema
download helpers are blocked. Setup's install/uninstall entry points return policy
failure unless a separately reviewed build explicitly defines
`WEASEL_LAB_VALIDATED_INSTALLER`. CustomInstall cannot implicitly restart/deploy or
reassign the data root. The current NSIS file intentionally fails compilation.
This gate is **not** a completed Lab installer. No install or registration was run.

When the dedicated installer is implemented, it must refuse an existing destination,
check every target against an exact installation manifest and product ownership marker,
install only the new architecture-specific module basenames, use only the new COM/profile
IDs and registry keys, preserve the selected OS default, and never call the old updater
or uninstaller. Do not use NSIS `/D` or registry-derived paths without validating the
resolved absolute destination. Never schedule replacement/deletion at reboot.

The future uninstaller must check its fixed install root and owner before any action,
unregister only Lab GUIDs/modules, remove only Lab startup/uninstall values and its
manifest-owned program files. It preserves both old data and Lab learned data by default.
No recursive deletion of `%APPDATA%`, `Rime`, Program Files parent folders or shared
registry parents is allowed. Failure to unload/delete a Lab module must be reported,
without trying an old module or a process-name kill.

The upstream WinSparkle feed delivers an installer with the original product identity.
Lab therefore does not initialize automatic binary update; its manual UI explains the
need for a separately validated Lab package. This is a distribution isolation difference,
not a performance optimization. Rime features are not disabled to claim speed.

Setup retains `InstallLayoutOrTip` flags 0 for its own profile and never sets
`ILOT_DEFPROFILE`, `ILOT_DEFUSER4` or `ILOT_CLEANINSTALL`. `RegisterProfile` uses
`bEnabledByDefault=FALSE`; no `EnableLanguageProfileByDefault` call remains.
See [Microsoft InstallLayoutOrTip](https://learn.microsoft.com/en-us/windows/win32/tsf/installlayoutortip)
and [RegisterProfile](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofilemgr-registerprofile).

## Required verification before approval to run/install

1. Integrate IPC lifecycle fixes and original-equivalent/Caps policy builds. Complete x86
   and x64 compile/link and inspect final import/export tables and exact hashes.
2. Static-check every old identity absence and Lab target basename consistency. Inspect
   both WOW64 registry plans, default-selection calls, startup and ownership failure paths.
3. In a disposable Windows VM/account with original Weasel installed, record original
   files/registry/default/input profile and exact logical userdb state. Install only the
   Lab package after its precise safety approval; ensure two visible IMEs and two backends.
4. Activate each profile in x86/x64 text clients. Prove each client talks only to its own
   pipe/server, only its own data directory is opened/locked, and candidates/UI/Caps/Shift
   behave as specified. Failure or stopping of Lab cannot stop or redirect the old server.
5. Learn distinct synthetic phrases in each tree; compare exact logical states and confirm
   the other tree is unchanged. Run same-data/workload performance and learning gates.
6. Reject install into the original path, old-data junctions, altered markers, duplicate Lab
   registration, missing binaries and partial-install failures. Check rollback affects Lab only.
7. Uninstall Lab while old Weasel is active. Verify original profile/default/startup/server,
   registered modules, files and all userdb bytes remain intact; preserve Lab learned data.
8. Only then propose exact current-computer installation scope, hashes, changes and rollback
   to the user. Installation intent and this source change are not runtime safety approval.

True side-by-side behavior is still pending these runtime/install gates.
