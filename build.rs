use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=CIALLO_DISTRIBUTION");
    println!("cargo:rustc-check-cfg=cfg(ciallo_distribution)");
    if env::var_os("CIALLO_DISTRIBUTION").as_deref() == Some(std::ffi::OsStr::new("1")) {
        println!("cargo:rustc-cfg=ciallo_distribution");
    }
    println!("cargo:rerun-if-changed=assets/ciallo.rc");
    println!("cargo:rerun-if-changed=assets/icons/ciallo.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let source = out.join("ciallo.rc");
    let resource = out.join("ciallo.res");
    let parts = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"), ",",
        env!("CARGO_PKG_VERSION_MINOR"), ",",
        env!("CARGO_PKG_VERSION_PATCH"), ",0"
    );
    let script = include_str!("assets/ciallo.rc")
        .replace("@VERSION_PARTS@", parts)
        .replace("@VERSION@", env!("CARGO_PKG_VERSION"));
    fs::write(&source, script).expect("write the Ciallo resource script");

    let result = Command::new(resource_compiler()).arg("/nologo")
        .arg("/fo").arg(&resource).arg(&source)
        .status().expect("run the Windows SDK resource compiler (rc.exe)");
    assert!(result.success(), "could not compile the Ciallo Windows resources");
    println!("cargo:rustc-link-arg={}", resource.display());
}

fn resource_compiler() -> PathBuf {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    if let Some(bin) = env::var_os("WindowsSdkVerBinPath") {
        let exe = PathBuf::from(bin).join(arch).join("rc.exe");
        if exe.is_file() {
            return exe;
        }
    }

    let installed = env::var_os("ProgramFiles(x86)").and_then(|directory| {
        fs::read_dir(PathBuf::from(directory).join("Windows Kits/10/bin")).ok()
    });
    installed.into_iter().flatten().flatten()
        .map(|entry| entry.path().join(arch).join("rc.exe"))
        .filter(|path| path.is_file())
        .max()
        .unwrap_or_else(|| PathBuf::from("rc.exe"))
}
