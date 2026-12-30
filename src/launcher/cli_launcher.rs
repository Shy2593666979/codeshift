//! Standalone console launcher. No shell interpolation and no GUI dependency.
#[path = "../core/providers/agy_env.rs"]
mod agy_env;
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::{self, Command},
};

fn sync_config(from: &Path, home: &Path) -> io::Result<()> {
    let dest = home.join("config.toml");
    let data = match fs::read(from.join("config.toml")) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    if fs::read(&dest).ok().as_ref() != Some(&data) {
        let tmp = home.join(format!("config-{}.tmp", process::id()));
        let mut f = fs::File::create_new(&tmp)?;
        f.write_all(&data)?;
        drop(f);
        fs::rename(tmp, dest)?;
    }
    Ok(())
}
fn run() -> io::Result<i32> {
    let exe = env::current_exe()?;
    let root = exe.parent().unwrap().parent().unwrap();
    let name = exe.file_stem().unwrap().to_string_lossy();
    let data = fs::read_to_string(root.join("bindings").join(format!("{name}.link")))?;
    let mut lines = data.lines();
    let invalid =
        || io::Error::other("Invalid binding. Edit and save the command in CodeShift.");
    let is_agy = match lines.next() {
        Some("CodeShift-v2-agy") => true,
        Some("CodeShift-v2-codex") => false,
        Some("CodeShift-v1") | Some("CodeSwitcher-v1") => {
            name.to_ascii_lowercase().starts_with("agy-")
        }
        _ => return Err(invalid()),
    };
    let id = lines
        .next()
        .ok_or_else(invalid)?
        .parse::<u64>()
        .map_err(|_| invalid())?;
    let source = Path::new(lines.next().ok_or_else(invalid)?);
    let program = Path::new(lines.next().ok_or_else(invalid)?);
    if !source.is_absolute() || !program.is_absolute() {
        return Err(invalid());
    }
    if is_agy {
        let mut cmd = Command::new(program);
        if source != root {
            if source.parent() != Some(&root.join("agy")) {
                return Err(invalid());
            }
            agy_env::isolate(&mut cmd, source)?;
        }
        return Ok(cmd
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
            .args(env::args_os().skip(1))
            .status()?
            .code()
            .unwrap_or(1));
    }
    let home = root.join("profiles").join(id.to_string());
    if !home.join("auth.json").is_file() {
        return Err(io::Error::other(
            "Missing credentials. Save the command again in CodeShift.",
        ));
    }
    sync_config(source, &home)?;
    let mut cmd = Command::new(program);
    if let Some(js) = lines.next().filter(|_| lines.clone().next().is_some()) {
        cmd.arg(js);
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|v| v == "login" || v == "logout")
        && !args.get(1).is_some_and(|v| v == "status")
    {
        return Err(io::Error::other(
            "Use CodeShift to change the bound account.",
        ));
    }
    let status = cmd
        .env("CODEX_HOME", &home)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .args(["--no-daemon", "-c", "cli_auth_credentials_store=\"file\""])
        .args(args)
        .status()?;
    Ok(status.code().unwrap_or(1))
}
fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(e) => {
            eprintln!("CodeShift: {e}");
            process::exit(1)
        }
    }
}
