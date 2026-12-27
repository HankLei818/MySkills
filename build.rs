use std::{env, fs, io, path::PathBuf, process::Command};

// A regular Windows terminal may have Rust on PATH, but not the SDK tools.
fn sdk_rc() -> Option<PathBuf> {
    let bin = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let host = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    fs::read_dir(bin)
        .ok()?
        .flatten()
        .map(|version| version.path().join(host).join("rc.exe"))
        .filter(|rc| rc.is_file())
        .max()
}

fn macos_menu() -> io::Result<()> {
    const SOURCE: &str = "src/ui/native_menu.m";
    println!("cargo:rerun-if-changed={SOURCE}");
    for key in ["MACOSX_DEPLOYMENT_TARGET", "SDKROOT", "DEVELOPER_DIR"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let (arch, minimum) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => ("arm64", "11.0"),
        "x86_64" => ("x86_64", "10.12"),
        other => return Err(io::Error::other(format!("Unsupported macOS arch: {other}"))),
    };
    let minimum = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| minimum.into());
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("native_menu.o");
    let status = Command::new("xcrun")
        .args(["--sdk", "macosx", "clang", "-fobjc-arc", "-arch", arch])
        .arg(format!("-mmacosx-version-min={minimum}"))
        .args(["-c", SOURCE, "-o"])
        .arg(&object)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "Compiling {SOURCE} failed: {status}"
        )));
    }
    // The UI lives in the binary, including its unit-test harness.
    let bin = env::var("CARGO_PKG_NAME").unwrap();
    println!("cargo:rustc-link-arg-bin={bin}={}", object.display());
    println!("cargo:rustc-link-arg-bin={bin}=-Wl,-framework,AppKit,-framework,Foundation,-lobjc");
    Ok(())
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => return macos_menu(),
        Ok("windows") => {}
        _ => return Ok(()),
    }

    const ICON: &str = "assets/MySkills.ico";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=PATH");
    if !std::path::Path::new(ICON).is_file() {
        println!("cargo:warning=Missing {ICON}, skipping the executable icon");
        return Ok(());
    }

    // Relative filenames keep the resource script independent of workspace encoding.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy(ICON, out.join("app.ico"))?;
    fs::write(out.join("app.rc"), "1 ICON \"app.ico\"\n")?;
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let triple = if arch == "x86" { "i686" } else { &arch };
    let cross = format!("{triple}-w64-mingw32-windres");
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let (tools, args, object) = if msvc {
        (
            ["rc.exe", "llvm-rc"],
            ["/nologo", "/fo", "app.res", "app.rc"],
            "app.res",
        )
    } else {
        (
            [cross.as_str(), "windres"],
            ["-O", "coff", "app.rc", "app.o"],
            "app.o",
        )
    };
    let sdk = if msvc { sdk_rc() } else { None };
    for tool in tools.into_iter().map(PathBuf::from).chain(sdk) {
        match Command::new(&tool).args(args).current_dir(&out).status() {
            Ok(status) if status.success() => {
                println!(
                    "cargo:rustc-link-arg-bin=myskills={}",
                    out.join(object).display()
                );
                return Ok(());
            }
            Ok(status) => {
                return Err(io::Error::other(format!(
                    "{} exited with {status}",
                    tool.display()
                )));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    println!("cargo:warning=Windows resource compiler unavailable, skipping the executable icon");
    Ok(())
}
