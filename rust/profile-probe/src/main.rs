#[cfg(windows)]
mod probe;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    match probe::run() {
        Ok(()) => return std::process::ExitCode::SUCCESS,
        Err(error) => eprintln!("weasel-profile-probe: {error}"),
    }
    #[cfg(not(windows))]
    eprintln!("weasel-profile-probe requires Windows");

    std::process::ExitCode::FAILURE
}
