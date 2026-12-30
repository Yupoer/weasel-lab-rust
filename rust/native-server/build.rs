use std::{env, path::PathBuf};

fn main() {
    // The settings 維護 page shows the latest v* release tag and commit this build came from.
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let commit = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let version = git(&["describe", "--tags", "--abbrev=0", "--match", "v*"])
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    println!("cargo:rustc-env=WEASEL_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=WEASEL_BUILD_VERSION={version}");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/tags");
    println!("cargo:rerun-if-changed=../../.git/packed-refs");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let target = env::var("TARGET").unwrap();
    let mut compiler = find_msvc_tools::find(&target, "rc.exe")
        .expect("install the Windows SDK resource compiler (rc.exe)");
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("weasel-dialogs.res");
    for input in [
        "dialogs.rc",
        "dialogs.manifest",
        "resource.h",
        "../assets/weasel.ico",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    let status = compiler
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("dialogs.rc")
        .status()
        .expect("run the Windows SDK resource compiler");
    assert!(status.success(), "compiling Weasel dialog resources failed");
    println!("cargo:rustc-link-arg-bin=weasel-native-server=/MANIFEST:NO");
    println!(
        "cargo:rustc-link-arg-bin=weasel-native-server={}",
        resource.display()
    );
}
