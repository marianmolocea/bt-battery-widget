// Builds the icon into the exe with Windows' resource compiler (rc.exe from the Windows SDK; build.cmd puts it on PATH).
fn main() {
    println!("cargo:rerun-if-changed=icons/app.rc");
    println!("cargo:rerun-if-changed=icons/app.ico");
    let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.res");
    let status = std::process::Command::new("rc")
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg("icons/app.rc")
        .status()
        .expect("rc.exe not found: build with build.cmd, which sets up Visual Studio's tools");
    assert!(status.success(), "rc.exe could not compile icons/app.rc");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}
