#[cfg(all(windows, target_arch = "x86_64"))]
mod package;
#[cfg(all(windows, target_arch = "x86_64", feature = "disposable-vm"))]
mod vm;

use std::process::ExitCode;

#[cfg(all(windows, target_arch = "x86_64"))]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::Path;

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, root] if command == "plan" => package::Package::read(Path::new(root))?.plan(),
        #[cfg(feature = "disposable-vm")]
        [command] if command == "register-vm" => vm::change(vm::Action::Register)?,
        #[cfg(feature = "disposable-vm")]
        [command] if command == "unregister-vm" => vm::change(vm::Action::Unregister)?,
        #[cfg(feature = "disposable-vm")]
        [command] if command == "update-tray-vm" => vm::change(vm::Action::SetTraySupport(true))?,
        #[cfg(feature = "disposable-vm")]
        [command, flag] if command == "update-tray-vm" && flag == "--remove" => {
            vm::change(vm::Action::SetTraySupport(false))?
        }
        _ => {
            eprintln!("Usage: weasel-native-register plan <absolute package directory>");
            #[cfg(feature = "disposable-vm")]
            eprintln!(
                "For the disposable Windows VM: register-vm | unregister-vm | update-tray-vm [--remove]"
            );
            return Err("invalid command".into());
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    #[cfg(all(windows, target_arch = "x86_64"))]
    match run() {
        Ok(()) => return ExitCode::SUCCESS,
        Err(error) => eprintln!("Weasel Rust registration: {error}"),
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    eprintln!("Weasel Rust registration requires an x64 Windows build.");
    ExitCode::FAILURE
}
