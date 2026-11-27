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
mod server;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod staged_settings;
#[cfg(windows)]
mod tray;

/// Scheduled task registered by installer\enable-auto-update.ps1.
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
    ToggleAutoUpdate,
    CheckUpdate,
    Redeploy,
    Restart,
    RestartAndServe,
    CompileSelection,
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
            weasel_native_protocol::menu::TOGGLE_AUTO_UPDATE => Self::ToggleAutoUpdate,
            "--check-update" => Self::CheckUpdate,
            "--redeploy" => Self::Redeploy,
            "--restart" => Self::Restart,
            control::RESTART_AND_SERVE => Self::RestartAndServe,
            staged_settings::COMPILE_SELECTION => Self::CompileSelection,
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
            Self::ToggleAutoUpdate => {
                let marker = weasel_native_protocol::menu::auto_update_disabled_marker()
                    .ok_or_else(|| io::Error::other("LOCALAPPDATA is required"))?;
                return if marker.exists() {
                    std::fs::remove_file(marker)
                } else {
                    std::fs::write(marker, b"")
                };
            }
            Self::CheckUpdate => {
                use std::os::windows::process::CommandExt;
                // A manual check runs even while sign-in auto-update is off; auto-update.ps1 consumes this.
                let marker = weasel_native_protocol::menu::auto_update_disabled_marker()
                    .ok_or_else(|| io::Error::other("LOCALAPPDATA is required"))?
                    .with_file_name("check-update-requested");
                std::fs::write(marker, b"")?;
                let schtasks = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_default())
                    .join(r"System32\schtasks.exe");
                let started = std::process::Command::new(schtasks)
                    .args(["/run", "/tn", AUTO_UPDATE_TASK])
                    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()?
                    .success();
                control::info(if started {
                    "正在背景檢查更新，完成後會自動安裝並重新啟動。"
                } else {
                    "尚未啟用自動更新。請以系統管理員執行 installer\\enable-auto-update.ps1。"
                });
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
            Self::Settings => settings::run(&config, |deployment| match deployment {
                SettingsDeployment::CompileSchemes => {
                    let stage = staged_settings::Stage::prepare(&config)?;
                    control::redeploy(
                        &config,
                        ControlAction::PublishSchemaBuild {
                            stage_id: stage.id(),
                        },
                        false,
                    )?;
                    if let Err(error) = stage.finish() {
                        eprintln!(
                            "Settings applied, but the private build could not be removed: {error}"
                        );
                    }
                    Ok(())
                }
                SettingsDeployment::SchemaList => {
                    control::redeploy(&config, ControlAction::DeploySchemaList, false)
                }
                SettingsDeployment::Appearance => {
                    control::redeploy(&config, ControlAction::DeployAppearance, false)
                }
            }),
            Self::Dictionary => dictionary::show(&config),
            Self::Sync => control::sync(&config),
            Self::UserData => control::open(config.user.as_os_str()),
            Self::Logs => {
                let logs = control::logs(&config, installed)?;
                std::fs::create_dir_all(&logs)?;
                control::open(logs.as_os_str())
            }
            Self::Redeploy => control::redeploy(&config, ControlAction::Redeploy, installed),
            Self::Restart => {
                control::restart(&config, &control::logs(&config, installed)?)?;
                if installed {
                    control::info("小狼毫 Rust 已重新啟動。");
                }
                Ok(())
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
            Self::Exit => control::stop(&config),
            Self::Program | Self::ToggleAutoUpdate | Self::CheckUpdate => unreachable!(),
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
