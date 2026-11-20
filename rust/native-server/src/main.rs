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

#[cfg(windows)]
#[derive(Clone, Copy)]
enum MenuAction {
    Settings,
    Dictionary,
    Sync,
    UserData,
    Program,
    Logs,
    Help,
    Discuss,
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
            "--help-page" => Self::Help,
            "--discuss" => Self::Discuss,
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
        use std::ffi::OsStr;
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
            Self::Help => return control::open(OsStr::new("https://rime.im/docs/")),
            Self::Discuss => return control::open(OsStr::new("https://rime.im/discuss/")),
            Self::CheckUpdate => {
                control::info("小狼毫 Rust 需要專用的更新安裝包。目前未提供自動更新。");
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
            Self::Restart => control::restart(&config, &control::logs(&config, installed)?),
            Self::RestartAndServe => {
                control::stop(&config)?;
                server::run(config)
            }
            Self::CompileSelection => staged_settings::compile(&config),
            Self::Exit => control::stop(&config),
            Self::Program | Self::Help | Self::Discuss | Self::CheckUpdate => unreachable!(),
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
