use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icons/app-logo.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_file = manifest_dir.join("assets").join("app.rc");
    let res_file = out_dir.join("app.res");

    println!("cargo:rerun-if-changed=src/core/providers/agy_env.rs");
    println!("cargo:rerun-if-changed=src/launcher/cli_launcher.rs");
    let launcher = Command::new(env::var_os("RUSTC").unwrap())
        .args([
            "--edition=2024",
            "--target",
            &env::var("TARGET").unwrap(),
            "-C",
            "opt-level=s",
            "-C",
            "strip=symbols",
        ])
        .arg(manifest_dir.join("src/launcher/cli_launcher.rs"))
        .arg("-o")
        .arg(out_dir.join("launcher.exe"))
        .status()
        .expect("compile CLI launcher");
    assert!(launcher.success(), "CLI launcher build failed");
    let rc_exe = find_rc_exe();
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res_file.display());
        }
        Ok(s) => {
            println!(
                "cargo:warning=rc.exe exited with status {s}; skipping Windows icon embedding"
            );
        }
        Err(err) => {
            println!(
                "cargo:warning=failed to run {:?} ({err}); skipping Windows icon embedding",
                rc_exe
            );
        }
    }
}

fn find_rc_exe() -> PathBuf {
    if let Ok(fxc) = env::var("GPUI_FXC_PATH") {
        let candidate = PathBuf::from(fxc).with_file_name("rc.exe");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("rc.exe")
}
