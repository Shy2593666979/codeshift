use crate::{codex, db::Account, provider::AgentProvider, quota, scheduler};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use tungstenite::{Message, WebSocket};

pub enum Outcome {
    Verified,
    Pending(&'static str),
}

fn command() -> Result<Command> {
    let mut cmd = scheduler::program(AgentProvider::Codex)?;
    cmd.env("CODEX_HOME", std::path::absolute(codex::codex_dir()?)?);
    Ok(cmd)
}
struct Pipes(ChildStdin, ChildStdout);
impl Read for Pipes {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.1.read(b)
    }
}
impl Write for Pipes {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

// A blocked handshake or RPC must never leave the UI waiting indefinitely.
fn helper<T>(args: &[&str], rpc: bool, run: impl FnOnce(Pipes) -> Result<T>) -> Result<T> {
    let mut child = command()?
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pipes = Pipes(child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    let guard = thread::spawn(move || {
        for _ in 0..120 {
            if let Ok(Some(status)) = child.try_wait() {
                return status.success();
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    });
    let result = run(pipes);
    if rpc || result.is_err() {
        let _ = tx.send(());
    }
    let success = guard.join().unwrap_or(false);
    ensure!(rpc || success, "Codex 命令未完成");
    result
}
fn output_with_stderr(args: &[&str]) -> Result<(bool, String, String)> {
    let mut child = command()?
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let guard = thread::spawn(move || {
        for _ in 0..120 {
            if let Ok(Some(status)) = child.try_wait() {
                return status.success();
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    });
    let err_reader = thread::spawn(move || {
        let mut s = String::new();
        let _ = (&mut err).take(64 * 1024).read_to_string(&mut s);
        s
    });
    let mut stdout = String::new();
    let read_res = (&mut out).take(1024 * 1024).read_to_string(&mut stdout);
    if read_res.is_err() {
        let _ = tx.send(());
    }
    let stderr = err_reader.join().unwrap_or_default();
    let success = guard.join().unwrap_or(false);
    read_res?;
    Ok((success, stdout, stderr))
}
fn output(args: &[&str]) -> Result<String> {
    let (success, stdout, _) = output_with_stderr(args)?;
    ensure!(success, "Codex 命令未完成");
    Ok(stdout)
}
enum Link {
    Shared(Box<WebSocket<Pipes>>),
    Local(ChildStdin, BufReader<ChildStdout>),
}
impl Link {
    fn send(&mut self, v: Value) -> Result<()> {
        match self {
            Self::Shared(ws) => ws.send(Message::text(v.to_string()))?,
            Self::Local(input, _) => {
                writeln!(input, "{v}")?;
                input.flush()?
            }
        }
        Ok(())
    }
    fn call(&mut self, id: usize, method: &str, params: Value) -> Result<Value> {
        self.send(json!({"method":method,"params":params,"id":id}))?;
        loop {
            let msg: Value = match self {
                Self::Shared(ws) => match ws.read()? {
                    Message::Text(s) => serde_json::from_str(&s)?,
                    Message::Close(_) => bail!("连接已关闭"),
                    _ => continue,
                },
                Self::Local(_, out) => {
                    let mut s = String::new();
                    ensure!(
                        out.take(8 * 1024 * 1024).read_line(&mut s)? > 0,
                        "连接已关闭"
                    );
                    serde_json::from_str(&s)?
                }
            };
            if msg["id"] == id && msg.get("method").is_none() {
                return msg.get("result").cloned().context("Codex 未返回结果");
            }
        }
    }
    fn idle(&mut self) -> Result<bool> {
        let list = self.call(3, "thread/loaded/list", json!({"limit":100}))?;
        if !list["nextCursor"].is_null() {
            return Ok(false);
        }
        for (i, id) in list["data"]
            .as_array()
            .context("会话列表不可用")?
            .iter()
            .enumerate()
        {
            let info = self.call(
                4 + i,
                "thread/read",
                json!({"threadId":id.as_str().context("未知会话")?,"includeTurns":false}),
            )?;
            if info["thread"]["status"]["type"] != "idle" {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
#[derive(PartialEq, Debug)]
enum Match {
    Same,
    Different,
    Unknown,
}
fn compare(account: &Value, email: Option<&str>, ambiguous: bool) -> Match {
    if account["type"] != "chatgpt" || ambiguous {
        return Match::Unknown;
    }
    match (email, account["email"].as_str()) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => {
            if a.eq_ignore_ascii_case(b) {
                Match::Same
            } else {
                Match::Different
            }
        }
        _ => Match::Unknown,
    }
}
fn inspect(
    shared: bool,
    target: &Account,
    ambiguous: bool,
    check_idle: bool,
) -> Result<(Match, bool)> {
    let args = if shared {
        ["app-server", "proxy"]
    } else {
        ["--no-daemon", "app-server"]
    };
    helper(&args, true, |pipes| {
        let mut link = if shared {
            let (ws, _) = tungstenite::client("ws://localhost/", pipes)
                .map_err(|_| anyhow::anyhow!("无法连接 Codex 后台"))?;
            Link::Shared(Box::new(ws))
        } else {
            Link::Local(pipes.0, BufReader::new(pipes.1))
        };
        link.call(
            1,
            "initialize",
            json!({"clientInfo":{"name":"codeshift","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        link.send(json!({"method":"initialized","params":{}}))?;
        let info = link.call(2, "account/read", json!({"refreshToken":false}))?;
        let status = compare(&info["account"], target.email.as_deref(), ambiguous);
        let idle =
            shared && check_idle && status == Match::Different && link.idle().unwrap_or(false);
        Ok((status, idle))
    })
}
fn validate_config(s: &str) -> Result<()> {
    let cfg = s
        .trim_start_matches('\u{feff}')
        .parse::<toml::Table>()
        .map_err(|_| anyhow::anyhow!("无法解析 Codex 配置，已停止切换"))?;
    let file = |v: &toml::Value| v.as_str() == Some("file");
    ensure!(
        cfg.get("cli_auth_credentials_store").is_none_or(file)
            && cfg
                .get("profiles")
                .and_then(|v| v.as_table())
                .is_none_or(|profiles| profiles
                    .values()
                    .all(|p| p.get("cli_auth_credentials_store").is_none_or(file))),
        "Codex 使用非文件凭证存储。仅支持 file 模式，未修改凭证"
    );
    Ok(())
}
fn storage() -> Result<()> {
    let path = codex::codex_dir()?.join("config.toml");
    match fs::read_to_string(path) {
        Ok(s) => validate_config(&s),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => bail!("无法读取 Codex 配置，已停止切换"),
    }
}
fn is_stale_or_absent_daemon_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    // On Windows, Unix domain socket files (`app-server-control.sock`) remain on disk after
    // the daemon exits; connecting to a stale socket immediately fails with WSAECONNREFUSED (10061).
    lower.contains("os error 10061")
        || lower.contains("os error 2)")
        || lower.contains("os error 3)")
        || lower.contains("connection refused")
        || lower.contains("daemon is not running")
        || lower.contains("not running")
}

fn shared_running() -> Result<bool> {
    let (ok, stdout, stderr) = output_with_stderr(&["app-server", "daemon", "version"])?;
    if ok {
        let v: Value = serde_json::from_str(&stdout)?;
        ensure!(
            v["status"] == "running" && v["appServerVersion"].is_string(),
            "未知后台状态"
        );
        return Ok(true);
    }
    if is_stale_or_absent_daemon_error(&stderr) {
        return Ok(false);
    }
    ensure!(
        !codex::codex_dir()?
            .join("app-server-control/app-server-control.sock")
            .try_exists()?,
        "后台无响应"
    );
    Ok(false)
}
fn current(target: &Account) -> bool {
    codex::read_disk_auth()
        .meta
        .is_some_and(|m| m.canonical_hash == target.content_hash)
}
fn verify(target: &Account, ambiguous: bool, allow_restart: bool) -> Result<Outcome> {
    let shared = shared_running()?;
    let (status, idle) = inspect(shared, target, ambiguous, allow_restart)?;
    resolve(shared, status, allow_restart, idle, || {
        ensure!(current(target), "凭证已变更");
        storage()?;
        output(&["app-server", "daemon", "restart"])?;
        ensure!(shared_running()?, "后台尚未就绪");
        Ok(inspect(true, target, ambiguous, false)?.0)
    })
}

fn resolve(
    shared: bool,
    status: Match,
    allow_restart: bool,
    idle: bool,
    restart_and_check: impl FnOnce() -> Result<Match>,
) -> Result<Outcome> {
    use Outcome::*;
    match status {
        Match::Same => Ok(Verified),
        Match::Unknown => Ok(Pending("无法核对账号或工作区，请在 Codex 中确认")),
        Match::Different if !shared => Ok(Pending("CLI 读取的账号不同，请检查 Codex 配置")),
        Match::Different if !allow_restart => {
            Ok(Pending("后台仍在使用其他账号，点击「待生效」重试"))
        }
        Match::Different if !idle => Ok(Pending("会话运行中或状态未知，空闲后点击「待生效」重试")),
        Match::Different => {
            if restart_and_check()? == Match::Same {
                Ok(Verified)
            } else {
                Ok(Pending("后台仍未切换，请稍后重试"))
            }
        }
    }
}
pub fn apply(target: &Account, backup: &Path, ambiguous: bool, write: bool) -> Result<Outcome> {
    let home = codex::codex_dir()?;
    fs::create_dir_all(&home)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("codeswitcher.lock"))?;
    lock.try_lock().context("另一个窗口正在切换账号")?;
    storage()?;
    if write && !current(target) {
        codex::write_disk_auth(&target.auth_json, backup)?;
    }
    ensure!(current(target), "本地凭证已变更，请重新选择账号");
    if quota::is_demo_mode() {
        return Ok(Outcome::Verified);
    }
    if target.auth_mode == "API Key" {
        return Ok(Outcome::Pending(
            "已写入 API Key，后台无法核对具体密钥",
        ));
    }
    if ambiguous {
        return Ok(Outcome::Pending(
            "多个账号共用此邮箱，请在 Codex 中确认工作区",
        ));
    }
    let result = verify(target, ambiguous, write).unwrap_or(Outcome::Pending(
        "无法核对 Codex 后台，请检查 CLI 后重试",
    ));
    ensure!(current(target), "核对期间本地凭证已变化，请重新确认");
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_requires_explicit_idle_mismatch() {
        for (shared, status, click, idle) in [
            (true, Match::Different, false, true),
            (true, Match::Different, true, false),
            (false, Match::Different, true, true),
            (true, Match::Unknown, true, true),
        ] {
            let result =
                resolve(shared, status, click, idle, || panic!("unexpected restart")).unwrap();
            assert!(matches!(result, Outcome::Pending(_)));
        }
        assert!(matches!(
            resolve(true, Match::Same, true, true, || panic!(
                "unexpected restart"
            ))
            .unwrap(),
            Outcome::Verified
        ));
    }

    #[test]
    fn restart_requires_fresh_confirmation() {
        for after in [Match::Unknown, Match::Different, Match::Same] {
            let expected = after == Match::Same;
            let result = resolve(true, Match::Different, true, true, || Ok(after)).unwrap();
            assert_eq!(matches!(result, Outcome::Verified), expected);
        }
    }

    #[test]
    fn only_file_storage() {
        for s in ["", "cli_auth_credentials_store = 'file'"] {
            assert!(validate_config(s).is_ok())
        }
        for s in [
            "[",
            "cli_auth_credentials_store='auto'",
            "cli_auth_credentials_store='keyring'",
            "[profiles.work]\ncli_auth_credentials_store='keyring'",
        ] {
            assert!(validate_config(s).is_err())
        }
    }
    #[test]
    fn identity_requires_unique_email() {
        let v = json!({"type":"chatgpt","email":"a@b.c"});
        assert_eq!(compare(&v, Some("A@b.c"), false), Match::Same);
        assert_eq!(compare(&v, Some("x@b.c"), false), Match::Different);
        assert_eq!(compare(&v, Some("a@b.c"), true), Match::Unknown);
        assert_eq!(compare(&Value::Null, None, false), Match::Unknown);
    }

    #[test]
    fn stale_windows_socket_error_is_treated_as_not_running() {
        let win_cn = "Error: failed to connect to C:\\Users\\枯木逢春i\\.codex\\app-server-control\\app-server-control.sock\n\nCaused by:\n    由于目标计算机积极拒绝，无法连接。 (os error 10061)";
        assert!(is_stale_or_absent_daemon_error(win_cn));
        assert!(is_stale_or_absent_daemon_error(
            "No such file or directory (os error 2)"
        ));
        assert!(is_stale_or_absent_daemon_error(
            "Error: app-server daemon is not running"
        ));
        assert!(!is_stale_or_absent_daemon_error(
            "Error: timed out waiting for daemon (os error 10060)"
        ));
        assert!(!is_stale_or_absent_daemon_error(""));
    }
}
