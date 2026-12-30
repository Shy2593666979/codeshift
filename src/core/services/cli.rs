use crate::{codex, db::Account, provider::AgentProvider, quota, scheduler};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const LAUNCHER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/launcher.exe"));
const HEADER_LEGACY: &str = "CodeSwitcher-v1";
const HEADER_V1: &str = "CodeShift-v1";
const HEADER_V2_CODEX: &str = "CodeShift-v2-codex";
const HEADER_V2_AGY: &str = "CodeShift-v2-agy";

const RESERVED_CLIENTS: &[&str] = &["codex", "agy", "claude", "opencode"];
const RESERVED_SYSTEM: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "cd", "cls",
    "dir", "echo", "exit", "set", "start", "type", "copy", "del", "move", "ren", "mkdir", "rmdir",
    "ls", "cat", "rm", "cp", "mv", "pwd", "clear",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandBinding {
    pub name: String,
    pub account_id: i64,
    pub provider: AgentProvider,
}

pub fn validate_name(s: &str) -> std::result::Result<(), &'static str> {
    if s.is_empty() {
        return Err("请输入命令名称");
    }
    if s.len() > 40 {
        return Err("命令名称不能超过 40 个字符");
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("仅支持英文字母、数字、短横线 (-) 和下划线 (_)");
    }
    if !s.as_bytes()[0].is_ascii_alphanumeric() {
        return Err("必须以英文字母或数字开头");
    }
    let lower = s.to_ascii_lowercase();
    if RESERVED_CLIENTS.contains(&lower.as_str()) {
        return Err("不能与原客户端命令同名");
    }
    if RESERVED_SYSTEM.contains(&lower.as_str()) {
        return Err("不能使用系统或终端保留名称");
    }
    Ok(())
}

fn valid(s: &str) -> bool {
    validate_name(s).is_ok()
}
fn binding(root: &Path, name: &str) -> PathBuf {
    root.join("bindings").join(format!("{name}.link"))
}
fn binary(root: &Path, name: &str) -> PathBuf {
    root.join("bin").join(format!("{name}.exe"))
}
fn profile(root: &Path, id: i64) -> PathBuf {
    root.join("profiles").join(id.to_string())
}

pub fn list(root: &Path) -> Result<Vec<CommandBinding>> {
    let mut items = Vec::new();
    let dir = root.join("bindings");
    if !dir.try_exists()? {
        return Ok(items);
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|v| v.to_str()) != Some("link") {
            continue;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|v| v.to_str())
            .filter(|v| valid(v))
        else {
            continue;
        };
        let text = fs::read_to_string(&path)?;
        let mut parts = text.lines();
        let provider = match parts.next() {
            Some(HEADER_V2_AGY) => AgentProvider::Agy,
            Some(HEADER_V2_CODEX) => AgentProvider::Codex,
            Some(HEADER_LEGACY) | Some(HEADER_V1) => {
                if name.to_ascii_lowercase().starts_with("agy-") {
                    AgentProvider::Agy
                } else {
                    AgentProvider::Codex
                }
            }
            _ => bail!("命令配置损坏"),
        };
        items.push(CommandBinding {
            name: name.to_owned(),
            account_id: parts.next().context("命令缺少账号")?.parse()?,
            provider,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name).then(a.account_id.cmp(&b.account_id)));
    Ok(items)
}
pub fn ensure_unbound(root: &Path, id: i64) -> Result<()> {
    if let Some(item) = list(root)?.into_iter().find(|item| item.account_id == id) {
        bail!("请先在「CLI 命令」中解除 {} 的绑定", item.name)
    }
    Ok(())
}

fn check_name(root: &Path, name: &str, editing: bool) -> Result<()> {
    if let Err(reason) = validate_name(name) {
        bail!("{reason}");
    }
    if !editing {
        ensure!(
            !binding(root, name).try_exists()? && !binary(root, name).try_exists()?,
            "命令已存在"
        );
    }
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        for ext in ["exe", "cmd", "bat", "com", "ps1"] {
            if editing && dir == root.join("bin") && ext == "exe" {
                continue;
            }
            ensure!(
                !dir.join(format!("{name}.{ext}")).is_file(),
                "系统已有同名命令，请换个名称"
            );
        }
    }
    if let Some(docs) = dirs::document_dir() {
        for folder in ["WindowsPowerShell", "PowerShell"] {
            for file in ["Microsoft.PowerShell_profile.ps1", "profile.ps1"] {
                if let Ok(text) = fs::read_to_string(docs.join(folder).join(file)) {
                    for line in text.lines() {
                        let lower = line
                            .trim_start_matches('\u{feff}')
                            .trim()
                            .to_ascii_lowercase();
                        if ["function ", "set-alias ", "new-alias ", "sal "]
                            .iter()
                            .any(|s| lower.starts_with(s))
                            && lower
                                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                                .any(|w| w == name)
                        {
                            bail!("PowerShell 已定义 {name}，请换个名称")
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
fn powershell() -> Result<Command> {
    let mut cmd = Command::new(
        PathBuf::from(env::var_os("SystemRoot").context("找不到 Windows 目录")?)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    );
    cmd.creation_flags(0x08000000)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]);
    Ok(cmd)
}
fn install_path(bin: &Path) -> Result<()> {
    ensure!(!bin.to_string_lossy().contains(';'), "命令目录不能含分号");
    let status=powershell()?.env("CS_BIN",bin).arg(r#"
$ErrorActionPreference='Stop'
$key=[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
$raw=[string]$key.GetValue('Path','',[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
if (([Environment]::ExpandEnvironmentVariables($raw) -split ';') -notcontains $env:CS_BIN) {
  $kind=[Microsoft.Win32.RegistryValueKind]::ExpandString
  if ($key.GetValueNames() -contains 'Path') { $kind=$key.GetValueKind('Path') }
  if ($raw -and !$raw.EndsWith(';')) { $raw+=';' }
  $key.SetValue('Path',$raw+$env:CS_BIN,$kind)
  $key.Close()
  Add-Type -Name Settings -Namespace CS -MemberDefinition '[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr hwnd,uint msg,UIntPtr wp,string lp,uint flags,uint timeout,out UIntPtr result);'
  $result=[UIntPtr]::Zero
  [CS.Settings]::SendMessageTimeout([IntPtr]65535,26,[UIntPtr]::Zero,'Environment',2,1000,[ref]$result) | Out-Null
}
"#).output()?.status;
    ensure!(status.success(), "用户 PATH 更新失败，请检查系统权限");
    Ok(())
}
fn atomic(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}
fn cleanup(root: &Path, id: i64) -> Result<()> {
    if list(root)?.iter().any(|item| item.account_id == id) {
        return Ok(());
    }
    for file in ["auth.json", "config.toml"] {
        let path = profile(root, id).join(file);
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
fn remove_inner(root: &Path, name: &str) -> Result<()> {
    let item = list(root)?
        .into_iter()
        .find(|item| item.name == name)
        .context("命令不存在")?;
    let exe = binary(root, name);
    if exe.try_exists()? {
        ensure!(
            fs::read(&exe)? == LAUNCHER || owned_launcher(root, name, &exe)?,
            "命令文件已被替换，已保留"
        );
        fs::remove_file(exe).context("请关闭正在使用该命令的终端后重试")?;
    }
    fs::remove_file(binding(root, name))?;
    cleanup(root, item.account_id)
}
fn owned_launcher(root: &Path, name: &str, exe: &Path) -> Result<bool> {
    use sha2::{Digest, Sha256};
    let digest = format!("{:x}", Sha256::digest(fs::read(exe)?));
    Ok(fs::read_to_string(binding(root, name))?.lines().last() == Some(digest.as_str()))
}
fn lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let f = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("update.lock"))?;
    f.try_lock().context("正在修改命令，请稍后再试")?;
    Ok(f)
}
pub fn remove(root: &Path, name: &str) -> Result<()> {
    let _lock = lock(root)?;
    remove_inner(root, name)
}
pub fn save(root: &Path, old: Option<&str>, name: &str, a: &Account) -> Result<()> {
    ensure!(!quota::is_demo_mode(), "演示模式不安装终端命令");
    if a.provider == "agy" {
        crate::agy::inspect()?;
        let profile = crate::agy::profile(root, a)?;
        let mut cmd = Command::new(crate::agy::binary()?);
        profile.configure(&mut cmd)?;
        return install(
            root,
            old,
            name,
            a,
            profile.home.as_deref().unwrap_or(root),
            &cmd,
            true,
        );
    }
    let home = std::path::absolute(codex::codex_dir()?)?;
    let cmd = scheduler::program(AgentProvider::Codex)?;
    install(root, old, name, a, &home, &cmd, true)
}
fn install(
    root: &Path,
    old: Option<&str>,
    name: &str,
    a: &Account,
    source: &Path,
    cmd: &Command,
    register: bool,
) -> Result<()> {
    use sha2::{Digest, Sha256};
    let agy = a.provider == "agy";
    ensure!(agy || a.provider == "codex", "不支持此客户端");
    let expected_provider = if agy {
        AgentProvider::Agy
    } else {
        AgentProvider::Codex
    };
    let header = if agy {
        HEADER_V2_AGY
    } else {
        HEADER_V2_CODEX
    };
    let _lock = lock(root)?;
    let entries = list(root)?;
    let prev = old
        .map(|s| {
            entries
                .iter()
                .find(|item| item.name == s)
                .context("原命令已不存在")
        })
        .transpose()?;
    if let Some(prev_item) = prev {
        ensure!(prev_item.provider == expected_provider, "原命令客户端不匹配");
    }
    let same = old.is_some_and(|v| v.eq_ignore_ascii_case(name));
    check_name(root, name, same)?;
    let bin = root.join("bin");
    let home = profile(root, a.id);
    for dir in [&bin, &home, &root.join("bindings")] {
        fs::create_dir_all(dir)?;
    }
    let exe = binary(root, name);
    let exists = exe.try_exists()?;
    if exists {
        ensure!(
            same && owned_launcher(root, name, &exe)?,
            "命令文件冲突，未覆盖"
        );
    }
    let update_exe = exists && fs::read(&exe)? != LAUNCHER;
    let skills = source.join("skills");
    let link = home.join("skills");
    if !agy && skills.is_dir() {
        if !link.try_exists()? {
            let ok=powershell()?.env("CS_SOURCE",&skills).env("CS_LINK",&link)
                .arg("$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:CS_LINK -Target $env:CS_SOURCE | Out-Null").output()?.status.success();
            ensure!(ok, "无法共享 Skills 目录")
        }
        ensure!(
            fs::canonicalize(&link)? == fs::canonicalize(&skills)?,
            "此账号已关联其他 Skills 目录"
        );
    }
    let auth = home.join("auth.json");
    let fresh = !agy && !auth.try_exists()?;
    if !agy && !fresh && !entries.iter().any(|item| item.account_id == a.id) {
        bail!("发现未关联的凭证，请检查独立目录后重试")
    }
    let mut text = format!(
        "{header}\n{}\n{}\n{}\n",
        a.id,
        source.display(),
        cmd.get_program().to_string_lossy()
    );
    for arg in cmd.get_args() {
        text.push_str(&format!("{}\n", arg.to_string_lossy()));
    }
    text.push_str(&format!("{:x}\n", Sha256::digest(LAUNCHER)));
    let mut created_exe = false;
    let mut created_auth = false;
    let result = (|| -> Result<()> {
        if fresh {
            atomic(&auth, a.auth_json.as_bytes(), false)?;
            created_auth = true;
        }
        if !exists {
            atomic(&exe, LAUNCHER, false)?;
            created_exe = true;
        } else if update_exe {
            atomic(&exe, LAUNCHER, true).context("请关闭正在使用该命令的终端后重试")?;
        }
        if register {
            install_path(&bin)?;
        }
        atomic(&binding(root, name), text.as_bytes(), same)?;
        Ok(())
    })();
    if let Err(e) = result {
        if created_exe && fs::read(&exe).is_ok_and(|b| b == LAUNCHER) {
            let _ = fs::remove_file(&exe);
        }
        if created_auth {
            let _ = fs::remove_file(&auth);
        }
        return Err(e);
    }
    if let Some(prev_item) = prev {
        if !same {
            if let Err(e) = remove_inner(root, &prev_item.name) {
                let _ = remove_inner(root, name);
                return Err(e);
            }
        } else if prev_item.account_id != a.id {
            cleanup(root, prev_item.account_id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{AccountDraft, Database};
    #[test]
    fn names_are_shell_safe() {
        for n in [
            "",
            "codex",
            "agy",
            "claude",
            "opencode",
            "con",
            "NUL",
            "dir",
            "-bad",
            "_bad",
            "codex-..",
            "codex-a.exe",
            "codex-a & b",
            "codex-../hello",
            "codex-1|dir",
            "中文命令",
            "a1234567890123456789012345678901234567890",
        ] {
            assert!(!valid(n), "expected invalid: {n}");
        }
        for n in ["codex-work_1", "work", "cx1", "my_agy", "2fast-cli"] {
            assert!(valid(n), "expected valid: {n}");
        }
    }
    #[test]
    fn agy_alias_lifecycle() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Database::open_in_dir(tmp.path().join("profiles db"))?;
        let root = db.cli_root();
        let mock = tmp.path().join("mock.rs");
        let exe = tmp.path().join("test.exe");
        fs::write(
            &mock,
            r#"fn main(){
         let h=std::env::var("USERPROFILE").unwrap();
         assert_eq!(std::env::var("HOME").unwrap(),h);
         assert_eq!(std::env::var("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").unwrap(),"1");
         assert!(std::env::var_os("GEMINI_API_KEY").is_none());
         assert_eq!(std::env::args().nth(1).unwrap(),"test & space");
         println!("{h}");
        }"#,
        )?;
        assert!(
            Command::new("rustc")
                .arg(mock)
                .arg("-o")
                .arg(&exe)
                .status()?
                .success()
        );
        let cmd = Command::new(exe);
        let add = |old: Option<&str>, name: &str, n: usize| -> Result<()> {
            let a = db.create_account(
                "agy",
                &AccountDraft {
                    name: n.to_string(),
                    notes: String::new(),
                    auth_json: format!("{n:032x}"),
                },
            )?;
            let home = crate::agy::profile(&root, &a)?.home.unwrap();
            install(&root, old, name, &a, &home, &cmd, false)?;
            assert!(db.delete_account(a.id).is_err());
            let result = Command::new(binary(&root, name))
                .env("GEMINI_API_KEY", "fake")
                .arg("test & space")
                .output()?;
            assert!(result.status.success());
            assert_eq!(Path::new(String::from_utf8(result.stdout)?.trim()), home);
            Ok(())
        };
        add(None, "agy-test-771", 1)?;
        add(None, "studio-772", 2)?;
        add(Some("agy-test-771"), "custom_agy_773", 3)?;
        assert!(!binary(&root, "agy-test-771").exists());
        let bindings = list(&root)?;
        assert_eq!(bindings.len(), 2);
        assert!(bindings.iter().all(|b| b.provider == AgentProvider::Agy));
        remove(&root, "studio-772")?;
        remove(&root, "custom_agy_773")?;
        assert!(list(&root)?.is_empty());
        Ok(())
    }
    #[test]
    fn isolated_alias_lifecycle() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("CLI test");
        let source = dir.path().join("base");
        fs::create_dir_all(source.join("skills"))?;
        fs::write(source.join("skills/sample"), "skill")?;
        fs::write(source.join("config.toml"), "model = 'test'")?;
        let db = Database::open_in_dir(dir.path().join("db"))?;
        let make = |n: &str| {
            db.create_account(
                "codex",
                &AccountDraft {
                    name: n.into(),
                    notes: String::new(),
                    auth_json: format!(r#"{{"OPENAI_API_KEY":"demo-{n}"}}"#),
                },
            )
        };
        let a = make("a")?;
        let b = make("b")?;
        let script = dir.path().join("mock.rs");
        let program = dir.path().join("mock.exe");
        fs::write(
            &script,
            r#"fn main(){
            let h=std::path::PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
            assert_eq!(std::fs::read_to_string(h.join("skills/sample")).unwrap(),"skill");
            assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(),["--no-daemon","-c","cli_auth_credentials_store=\"file\"","resume","hello world & x"]);
            assert!(std::env::var_os("OPENAI_API_KEY").is_none());
            println!("{}",std::fs::read_to_string(h.join("auth.json")).unwrap());
            std::process::exit(17)
        }"#,
        )?;
        ensure!(
            Command::new("rustc")
                .arg(script)
                .arg("-o")
                .arg(&program)
                .status()?
                .success(),
            "mock build"
        );
        let cmd = Command::new(program);
        let add = |old: Option<&str>, name: &str, a: &Account| {
            install(&root, old, name, a, &source, &cmd, false)
        };
        let n1 = "codex-test-cs-9871";
        let n2 = "work-cs-9872";
        let n3 = "cx_cs_9873";
        add(None, n1, &a)?;
        add(None, n2, &b)?;
        assert!(add(None, n1, &b).is_err());
        let launch = |n: &str| {
            Command::new(binary(&root, n))
                .current_dir(&source)
                .env("OPENAI_API_KEY", "wrong")
                .args(["resume", "hello world & x"])
                .stdout(std::process::Stdio::piped())
                .spawn()
        };
        let one = launch(n1)?;
        let two = launch(n2)?;
        for (proc, key) in [(one, "demo-a"), (two, "demo-b")] {
            let output = proc.wait_with_output()?;
            assert_eq!(output.status.code(), Some(17));
            assert!(String::from_utf8(output.stdout)?.contains(key));
        }
        assert!(ensure_unbound(&root, a.id).is_err());
        fs::write(profile(&root, a.id).join("history.jsonl"), "history")?;
        add(Some(n1), n3, &a)?;
        assert!(!binary(&root, n1).exists());
        fs::write(source.join("config.toml"), "new")?;
        add(Some(n3), n3, &b)?;
        let output = launch(n3)?.wait_with_output()?;
        assert!(String::from_utf8(output.stdout)?.contains("demo-b"));
        assert_eq!(
            fs::read_to_string(profile(&root, b.id).join("config.toml"))?,
            "new"
        );
        assert!(!profile(&root, a.id).join("auth.json").exists());
        assert!(profile(&root, a.id).join("history.jsonl").exists());
        remove(&root, n3)?;
        assert!(profile(&root, b.id).join("auth.json").exists());
        remove(&root, n2)?;
        assert!(list(&root)?.is_empty());
        assert!(!profile(&root, b.id).join("auth.json").exists());
        assert!(!source.join("auth.json").exists());
        Ok(())
    }
}
