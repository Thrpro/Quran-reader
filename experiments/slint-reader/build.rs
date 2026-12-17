fn main() {
    // Recite (beta) needs the ONNX Runtime, which has no build for Intel Macs.
    println!("cargo::rustc-check-cfg=cfg(recite)");
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "macos" || target("CARGO_CFG_TARGET_ARCH") != "x86_64" {
        println!("cargo::rustc-cfg=recite");
    }
    // The ONNX Runtime library is built for macOS 13.4 and asks for the macOS
    // version through `__isPlatformVersionAtLeast`. That function lives in the
    // compiler's runtime library, which the linker adds by itself only when the
    // app targets 13.4 or later. The app targets macOS 11, so link it here.
    // Only the one small piece that provides it is taken (about 3 KB of code).
    if target("CARGO_CFG_TARGET_OS") == "macos" && target("CARGO_CFG_TARGET_ARCH") == "aarch64" {
        let clang = std::env::var("CC").unwrap_or_else(|_| "clang".into());
        let output = std::process::Command::new(&clang)
            .arg("--print-runtime-dir")
            .output()
            .expect("clang, to find the compiler runtime library (set CC)");
        let dir = String::from_utf8(output.stdout).expect("clang runtime directory");
        println!("cargo:rerun-if-env-changed=CC");
        println!("cargo:rustc-link-search=native={}", dir.trim());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        use std::{env, fs, path::PathBuf, process::Command};
        println!("cargo:rerun-if-changed=assets/app.ico");
        println!("cargo:rerun-if-changed=app.manifest");
        println!("cargo:rerun-if-env-changed=RC");
        let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        let quoted = |name: &str| root.join(name).to_string_lossy().replace('\\', "\\\\");
        let rc = out.join("reader.rc");
        fs::write(
            &rc,
            format!(
                "1 ICON \"{}\"\n1 24 \"{}\"\n",
                quoted("assets/app.ico"),
                quoted("app.manifest")
            ),
        )
        .unwrap();
        let compiler = env::var_os("RC").unwrap_or_else(|| {
            "C:/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/rc.exe".into()
        });
        let resource = out.join("reader.res");
        assert!(
            Command::new(compiler)
                .arg("/nologo")
                .arg("/fo")
                .arg(&resource)
                .arg(&rc)
                .status()
                .expect("Windows SDK resource compiler (set RC)")
                .success()
        );
        println!("cargo:rustc-link-arg={}", resource.display());
    }
    slint_build::compile_with_config(
        "ui/reader.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("Compile reading prototype UI");
}
