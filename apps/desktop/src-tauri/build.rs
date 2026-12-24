use std::{env, path::PathBuf, process::Command};

fn main() {
    tauri_build::build();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_macos();
    }
}

fn xcrun_path(args: &[&str]) -> PathBuf {
    let output = Command::new("xcrun")
        .args(["--sdk", "macosx"])
        .args(args)
        .output()
        .expect("macOS 构建需要 Xcode 命令行工具");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}

fn build_macos() {
    const SOURCES: [&str; 2] = ["native/TouchID.swift", "native/SystemLock.swift"];
    for source in SOURCES {
        println!("cargo:rerun-if-changed={source}");
    }
    for var in ["DEVELOPER_DIR", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    // CryptoKit 从 10.15 起提供，Apple Silicon 从 11.0 起支持。
    let (arch, minimum) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => ("arm64", (11, 0)),
        "x86_64" => ("x86_64", (10, 15)),
        arch => panic!("不支持的 macOS 架构 {arch}"),
    };
    let mut version = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    if (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) < minimum {
        version = format!("{}.{}", minimum.0, minimum.1);
    }
    println!("cargo:rustc-env=MACOSX_DEPLOYMENT_TARGET={version}");

    let sdk = xcrun_path(&["--show-sdk-path"]);
    let swiftc = xcrun_path(&["--find", "swiftc"]);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new(&swiftc)
        .arg("-sdk")
        .arg(&sdk)
        .arg("-target")
        .arg(format!("{arch}-apple-macosx{version}"))
        .args(["-parse-as-library", "-emit-library", "-static", "-O"])
        .args(["-module-name", "XianVaultNative"])
        .args(SOURCES)
        .arg("-o")
        .arg(out.join("libXianVaultNative.a"))
        .status()
        .expect("无法运行 swiftc");
    assert!(status.success(), "macOS 原生模块编译失败");

    // Swift 对象自带框架链接指令。静态兼容库来自工具链，运行时由系统提供。
    let toolchain = swiftc.ancestors().nth(2).unwrap();
    println!("cargo:rustc-link-search=native={}", out.display());
    println!(
        "cargo:rustc-link-search=native={}/lib/swift/macosx",
        toolchain.display()
    );
    println!(
        "cargo:rustc-link-search=native={}/usr/lib/swift",
        sdk.display()
    );
    println!("cargo:rustc-link-lib=static=XianVaultNative");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
