# Local reliability branch

Base: official rime/weasel 0.17.4, commit 9cc96e20dc71b80876b12f689bb5863c76c2a7ed.

Local change: remove build.bat's automatic `output\weaselserver.exe /q` invocation. A separately checked-out binary can still contact a live per-user server. Building must not shut down the user's current input method.

This change does not change the runtime IME, dictionaries, candidate ranking or configuration. It has been statically reviewed only; no compiler/toolchain is currently present and no build or new binary has been executed.

Never run install.bat, setup, deployer, start/stop scripts, or built WeaselServer on the current user session. Original build.bat also contains data-generation tools; removing its quit block does not make every build step approved for execution. First review and isolate each command. Use a separate Windows VM/account for TSF/UI tests and source-building tools that execute freshly built generators.

Track the local build-only patch separately from runtime fixes. Do not claim the source checkout's librime gitlink is the installed rime.dll: release CI can download upstream librime builds. Installed metadata reports 1.17.0, whose official source is independently checked out beside this tree. Verify binary provenance, ABI, merged plugin versions and dependency commits before calling a build equivalent.

See ../../PROGRESS.md, ../../BENCHMARK.md and ../../RESTORE.md for evidence, unresolved backup state and testing gates. Private data must never be committed or pushed.
