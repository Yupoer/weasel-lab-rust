#[cfg(windows)]
mod control;
#[cfg(windows)]
mod data;
#[cfg(windows)]
mod deploy;
#[cfg(windows)]
mod dictionary;
#[cfg(windows)]
mod frontend;
#[cfg(windows)]
mod layout;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod schedule;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod staged_settings;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod zhuyin_direct;

/// Scheduled task registered by installer\enable_auto_update.py.
#[cfg(windows)]
const AUTO_UPDATE_TASK: &str = "WeaselRustAutoUpdate";

#[cfg(windows)]
#[derive(Clone, Copy)]
enum MenuAction {
    Settings,
    Dictionary,
    Sync,
    UserData,
    Program,
    Logs,
    CheckUpdate,
    ApplyUpdate,
    Redeploy,
    Restart,
    RestartAndServe,
    StartInstalled,
    CompileSelection,
    CompileRedeploy,
    Exit,
}

#[cfg(windows)]
impl MenuAction {
    fn parse(action: &str) -> Option<Self> {
        Some(match action {
            "--settings" => Self::Settings,
            "--dictionary" => Self::Dictionary,
            "--sync" => Self::Sync,
            "--open-user-data" => Self::UserData,
            "--open-program" => Self::Program,
            "--open-logs" => Self::Logs,
            "--check-update" => Self::CheckUpdate,
            "--apply-update" => Self::ApplyUpdate,
            "--redeploy" => Self::Redeploy,
            "--restart" => Self::Restart,
            control::RESTART_AND_SERVE => Self::RestartAndServe,
            control::START_INSTALLED => Self::StartInstalled,
            staged_settings::COMPILE_SELECTION => Self::CompileSelection,
            staged_settings::COMPILE_REDEPLOY => Self::CompileRedeploy,
            "--exit" => Self::Exit,
            _ => return None,
        })
    }

    fn run(
        self,
        args: impl Iterator<Item = std::ffi::OsString>,
        installed: bool,
    ) -> std::io::Result<()> {
        use std::io;
        use weasel_native_protocol::ControlAction;
        use weasel_rime_engine::settings::SettingsDeployment;
        match self {
            Self::Program => {
                let exe = std::env::current_exe()?;
                return control::open(
                    exe.parent()
                        .ok_or_else(|| io::Error::other("program directory unavailable"))?
                        .as_os_str(),
                );
            }
            Self::CheckUpdate | Self::ApplyUpdate => {
                use std::os::windows::process::CommandExt;
                use weasel_native_protocol::update::UpdateState;

                let apply = matches!(self, Self::ApplyUpdate);
                if weasel_native_protocol::update::installed_release().is_some() {
                    // The script records progress and failures where the settings page reads them.
                    control::release_update(if apply { "request" } else { "check" })?.wait()?;
                    return Ok(());
                }
                let marker_name = if apply {
                    "apply-update-requested"
                } else {
                    "check-only-requested"
                };
                // A manual request runs even while sign-in auto-update is off; auto_update.py consumes this.
                let marker = control::auto_update_disabled_marker()?.with_file_name(marker_name);
                std::fs::write(marker, b"")?;

                let status = control::update_status_path()?;
                let initial_msg = if apply {
                    "準備開始更新…"
                } else {
                    "正在檢查更新…"
                };
                std::fs::write(&status, format!("5\t{initial_msg}"))?;

                let existing = UpdateState::read_installed();
                let current_short = env!("WEASEL_BUILD_COMMIT").to_owned();
                let initial_state = UpdateState {
                    phase: if apply { "updating" } else { "checking" }.to_owned(),
                    percent: 5,
                    message: initial_msg.to_owned(),
                    installed_commit: existing
                        .as_ref()
                        .map(|s| s.installed_commit.clone())
                        .unwrap_or_default(),
                    installed_short: existing
                        .as_ref()
                        .filter(|s| !s.installed_short.is_empty())
                        .map(|s| s.installed_short.clone())
                        .unwrap_or(current_short),
                    remote_commit: existing
                        .as_ref()
                        .map(|s| s.remote_commit.clone())
                        .unwrap_or_default(),
                    remote_short: existing
                        .as_ref()
                        .map(|s| s.remote_short.clone())
                        .unwrap_or_default(),
                    behind: existing.as_ref().map(|s| s.behind).unwrap_or(0),
                    branch: existing
                        .as_ref()
                        .filter(|s| !s.branch.is_empty())
                        .map(|s| s.branch.clone())
                        .unwrap_or_else(|| "main".to_owned()),
                    updated_at: UpdateState::now_unix_secs(),
                };
                let _ = initial_state.write_installed();

                let schtasks = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_default())
                    .join(r"System32\schtasks.exe");
                let started = std::process::Command::new(schtasks)
                    .args(["/run", "/tn", AUTO_UPDATE_TASK])
                    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()?
                    .success();
                if !started {
                    std::fs::write(&status, "-1\t尚未啟用自動更新")?;
                    let failed = UpdateState {
                        phase: "failed".to_owned(),
                        percent: -1,
                        message: "尚未啟用自動更新".to_owned(),
                        updated_at: UpdateState::now_unix_secs(),
                        ..initial_state
                    };
                    let _ = failed.write_installed();
                    control::info(
                        "尚未啟用自動更新。請以系統管理員執行 python installer\\enable_auto_update.py。",
                    );
                } else if apply {
                    control::info("正在背景下載、建置並安裝更新，完成後會自動重啟。");
                }
                return Ok(());
            }
            _ => (),
        }
        let config = if installed {
            data::Config::installed()?
        } else {
            data::Config::read(args)?
        };
        match self {
            Self::Settings => settings::run(&config, |deployment| {
                control::deploying(|| match deployment {
                    SettingsDeployment::CompileSchemes => {
                        let stage = staged_settings::Stage::prepare(&config)?;
                        control::redeploy(
                            &config,
                            ControlAction::PublishSchemaBuild {
                                stage_id: stage.id(),
                            },
                        )?;
                        if let Err(error) = stage.finish() {
                            eprintln!(
                                "Settings applied, but the private build could not be removed: {error}"
                            );
                        }
                        Ok(())
                    }
                    SettingsDeployment::SchemaList => {
                        control::redeploy(&config, ControlAction::DeploySchemaList)
                    }
                    SettingsDeployment::Appearance => {
                        control::redeploy(&config, ControlAction::DeployAppearance)
                    }
                })
            }),
            Self::Dictionary => dictionary::show(&config),
            Self::Sync => control::sync(&config),
            Self::UserData => control::open(config.user.as_os_str()),
            Self::Logs => {
                let logs = control::logs(&config, installed)?;
                std::fs::create_dir_all(&logs)?;
                control::open(logs.as_os_str())
            }
            Self::Redeploy => control::deploying(|| {
                let _ = zhuyin_direct::ensure_installed(&config.shared, &config.user);
                let build_dir = config.user.join("build");
                let has_build = build_dir.join("default.yaml").is_file();
                let changes = has_build
                    .then(|| deploy::last_build_time(&config))
                    .flatten()
                    .map(|at| deploy::changed_sources(&config, at));
                if changes.as_ref().is_some_and(|c| c.is_empty()) {
                    return control::redeploy(&config, ControlAction::Redeploy);
                }
                if changes
                    .as_ref()
                    .is_some_and(|c| !c.reach_schemas(&build_dir).unwrap_or(true))
                {
                    return control::redeploy(&config, ControlAction::DeployAppearance);
                }
                // Compile in an isolated child process so the live server keeps answering keys.
                let stage = staged_settings::Stage::prepare_redeploy(&config, changes.as_ref())?;
                control::redeploy(
                    &config,
                    ControlAction::PublishSchemaBuild {
                        stage_id: stage.id(),
                    },
                )?;
                if let Err(error) = stage.finish() {
                    eprintln!(
                        "Redeploy applied, but the private build could not be removed: {error}"
                    );
                }
                Ok(())
            }),
            Self::Restart => {
                control::restart(&config, &control::logs(&config, installed)?)?;
                if installed {
                    control::info("小狼毫 Rust 已重新啟動。");
                }
                Ok(())
            }
            Self::StartInstalled => {
                control::ensure_running(&config, &control::logs(&config, installed)?)
            }
            Self::RestartAndServe => {
                control::stop(&config)?;
                // The successor's tray icon appears once it serves; announce the restart there.
                std::thread::spawn(|| {
                    let banner = tray::banner("小狼毫 Rust 已重新啟動。", false);
                    for _ in 0..50 {
                        if tray::notify_resident(&banner) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                });
                server::run(config)
            }
            Self::CompileSelection => staged_settings::compile(&config),
            Self::CompileRedeploy => staged_settings::compile_redeploy(&config),
            Self::Exit => control::stop(&config),
            Self::Program | Self::CheckUpdate | Self::ApplyUpdate => unreachable!(),
        }
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    let popup = args.peek().is_some_and(|arg| arg == "--menu");
    let action = args
        .peek()
        .and_then(|arg| arg.to_str())
        .and_then(MenuAction::parse);
    let mut app_command = false;
    let result = if popup {
        args.next();
        app_command = true;
        let mut coordinate = || args.next()?.to_str()?.parse::<i32>().ok();
        match (coordinate(), coordinate(), args.next()) {
            (Some(x), Some(y), None) => tray::show_menu(x, y),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "expected two screen coordinates",
            )),
        }
    } else if args
        .peek()
        .is_some_and(|arg| arg == "--notify" || arg == "--notify-error")
    {
        // Used by the auto-update scripts to report through the same Windows notification.
        let error = args.next().is_some_and(|arg| arg == "--notify-error");
        match (args.next(), args.next()) {
            (Some(text), None) => {
                tray::notify(&text.to_string_lossy(), error);
                Ok(())
            }
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "expected one notification message",
            )),
        }
    } else if let Some(action) = action {
        args.next();
        app_command = args.peek().is_none();
        action.run(args, app_command)
    } else {
        data::Config::read(args).and_then(server::run)
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            if app_command {
                control::show_error(&error);
            }
            eprintln!("Weasel Rust server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The Weasel Rust server requires Windows.");
    std::process::exit(1);
}
