use std::{env, path::PathBuf};

fn main() {
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let target = env::var("TARGET").unwrap();
    let mut compiler = find_msvc_tools::find(&target, "rc.exe")
        .expect("install the Windows SDK resource compiler (rc.exe)");
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("weasel-icons.res");

    for input in [
        "icons.rc",
        "../../include/resource.h",
        "../../resource/weasel.ico",
        "../../resource/en.ico",
        "../../resource/zh.ico",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    let status = compiler
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("icons.rc")
        .status()
        .expect("run the Windows SDK resource compiler");
    assert!(status.success(), "compiling Weasel IME icons failed");
    println!("cargo:rustc-link-arg-cdylib={}", resource.display());
}
