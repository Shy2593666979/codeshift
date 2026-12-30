use crate::{
    db::{Account, Database},
    provider::{AgentProvider, ParsedAuthMeta},
    quota::QuotaWindow,
    scheduler::Session,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageStatus {
    Ready(Vec<QuotaWindow>),
    NotSignedIn,
    Error(String),
}

pub fn default_dir() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("主目录不可用")?
        .join(".gemini/antigravity-cli"))
}
pub fn meta(raw: &str) -> Result<ParsedAuthMeta> {
    ensure!(
        raw == "default" || (raw.len() == 32 && raw.bytes().all(|b| b.is_ascii_hexdigit())),
        "无效的 agy 环境标识"
    );
    Ok(ParsedAuthMeta {
        canonical_hash: format!("agy:{raw}"),
        pretty_json: raw.into(),
        auth_mode: if raw == "default" { "本机" } else { "独立" }.into(),
        email: None,
        plan_type: None,
        account_id: None,
        api_key_preview: None,
        token_expires_at: None,
    })
}
pub fn binary() -> Result<PathBuf> {
    let local = dirs::data_local_dir().context("无法读取本地目录")?;
    for dir in ["CodeShift", "CodeSwitcher"] {
        let private = local.join(dir).join("runtime/agy.exe");
        if private.is_file() {
            return Ok(private);
        }
    }
    let sys = local.join("agy/bin/agy.exe");
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|d| d.is_absolute())
        .map(|d| d.join("agy.exe"))
        .chain([sys])
        .find(|p| p.is_file())
        .context("未安装 agy")
}
pub fn supported(s: &str) -> bool {
    s.split_whitespace().any(|v|{let mut parts=v.trim_start_matches('v').split('.').take(3).map(|s|s.parse::<u32>());matches!((parts.next(),parts.next(),parts.next()),(Some(Ok(a)),Some(Ok(b)),Some(Ok(c))) if (a,b,c)>=(1,5,22))})
}
pub fn inspect() -> Result<String> {
    let mut cmd = Command::new(binary()?);
    cmd.arg("--version");
    let v = String::from_utf8(capture(cmd, 8)?)?.trim().to_string();
    ensure!(
        supported(&v),
        "当前 agy {v}，独立登录与额度查询需要 1.5.22 或更新版本"
    );
    Ok(v)
}
pub fn is_not_signed_in(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("please sign in")
        || lower.contains("not signed in")
        || lower.contains("not logged into")
        || lower.contains("without arguments to sign in")
}
struct Captured {
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}
fn capture_output(mut cmd: Command, secs: u64) -> Result<Captured> {
    let mut child = cmd
        .creation_flags(0x08000000)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let out_pipe = child.stdout.take().unwrap();
    let err_pipe = child.stderr.take().unwrap();
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = out_pipe.take(2_000_000).read_to_end(&mut buf);
        let _ = out_tx.send(buf);
    });
    std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = err_pipe.take(65_536).read_to_end(&mut buf);
        let _ = err_tx.send(buf);
    });
    let start = Instant::now();
    let success = loop {
        if let Some(s) = child.try_wait()? {
            break s.success();
        }
        if start.elapsed() > Duration::from_secs(secs) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("agy 查询超时")
        }
        std::thread::sleep(Duration::from_millis(80));
    };
    let stdout = out_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let stderr = err_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Ok(Captured {
        success,
        stdout,
        stderr,
    })
}
fn capture(cmd: Command, secs: u64) -> Result<Vec<u8>> {
    let out = capture_output(cmd, secs)?;
    ensure!(out.success, "请确认登录和网络连接");
    Ok(out.stdout)
}
#[derive(Clone)]
pub struct Profile {
    pub name: String,
    pub key: String,
    pub home: Option<PathBuf>,
}
pub fn profile(root: &Path, a: &Account) -> Result<Profile> {
    ensure!(a.provider == "agy", "账号不匹配");
    meta(&a.auth_json)?;
    Ok(Profile {
        name: a.name.clone(),
        key: a.auth_json.clone(),
        home: (a.auth_json != "default").then(|| root.join("agy").join(&a.auth_json)),
    })
}
pub fn profiles(db: &Database) -> Vec<Profile> {
    let mut items: Vec<_> = db
        .list_accounts("agy")
        .unwrap_or_default()
        .iter()
        .filter_map(|a| profile(&db.cli_root(), a).ok())
        .collect();
    if !items.iter().any(|a| a.key == "default") {
        items.push(Profile {
            name: "本机 agy".into(),
            key: "default".into(),
            home: None,
        })
    }
    items
}
impl Profile {
    pub fn configure(&self, cmd: &mut Command) -> Result<()> {
        if let Some(home) = &self.home {
            crate::agy_env::isolate(cmd, home)?;
        }
        cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        Ok(())
    }
    pub fn launch(&self) -> Result<()> {
        let mut cmd = Command::new(binary()?);
        self.configure(&mut cmd)?;
        cmd.current_dir(dirs::home_dir().context("主目录不可用")?)
            .creation_flags(0x10)
            .spawn()?;
        Ok(())
    }
    pub fn login(&self) -> Result<Child> {
        let mut cmd = Command::new(binary()?);
        self.configure(&mut cmd)?;
        Ok(cmd
            .arg("login")
            .current_dir(dirs::home_dir().context("主目录不可用")?)
            .creation_flags(0x10)
            .spawn()?)
    }
    pub fn usage(&self) -> UsageStatus {
        let mut cmd = match binary() {
            Ok(bin) => Command::new(bin),
            Err(e) => return UsageStatus::Error(e.to_string()),
        };
        if let Err(e) = self.configure(&mut cmd) {
            return UsageStatus::Error(e.to_string());
        }
        cmd.env("AGY_CLI_NONINTERACTIVE_HEADLESS", "1")
            .args(["usage", "--json"]);
        let captured = match capture_output(cmd, 30) {
            Ok(c) => c,
            Err(e) => return UsageStatus::Error(e.to_string()),
        };
        if !captured.success {
            let stderr = String::from_utf8_lossy(&captured.stderr);
            if is_not_signed_in(&stderr) {
                return UsageStatus::NotSignedIn;
            }
            return UsageStatus::Error("网络或服务异常，请重试".into());
        }
        match parse_usage(&captured.stdout) {
            Ok(windows) => UsageStatus::Ready(windows),
            Err(e) => UsageStatus::Error(e.to_string()),
        }
    }
}
fn parse_usage(bytes: &[u8]) -> Result<Vec<QuotaWindow>> {
    let v: Value = serde_json::from_slice(bytes)?;
    let mut out = vec![];
    let groups = v
        .pointer("/command/data/groups")
        .or_else(|| v.get("groups"))
        .and_then(Value::as_array)
        .context("暂无额度数据")?;
    for group in groups {
        for b in group["buckets"].as_array().into_iter().flatten() {
            if b["disabled"].as_bool() == Some(true) {
                continue;
            }
            let Some(f) = b["remaining_fraction"]
                .as_f64()
                .filter(|x| (0.0..=1.0).contains(x))
            else {
                continue;
            };
            let label = match group["name"].as_str().unwrap_or("") {
                "Gemini Models" => "Gemini",
                "Claude and GPT models" => "Claude/GPT",
                "" => b["name"].as_str().or(b["id"].as_str()).unwrap_or("额度"),
                other => other,
            };
            let window = match b["window"].as_str().unwrap_or("") {
                "weekly" => "周",
                "5h" => "5H",
                other => other,
            };
            out.push(QuotaWindow {
                label: format!("{label} {window}").trim().to_string(),
                remaining_pct: (100. * f).round() as u8,
                reset_at: b["reset_time"]
                    .as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.timestamp()),
            });
        }
    }
    ensure!(!out.is_empty(), "暂无可用额度分组");
    Ok(out)
}
pub fn sessions(profiles: &[Profile]) -> Result<Vec<Session>> {
    let mut out = vec![];
    for p in profiles {
        let dir = match &p.home {
            None => default_dir()?,
            Some(h) => h.join(".gemini/antigravity-cli"),
        };
        let file = dir.join("conversation_summaries.db");
        if !file.try_exists()? {
            continue;
        }
        let db = rusqlite::Connection::open_with_flags(
            file,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut stmt=db.prepare("SELECT conversation_id,title,workspace_uris,unixepoch(last_modified_time) FROM conversation_summaries WHERE coalesce(parent_conversation_id,'')='' ORDER BY last_modified_time DESC")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let raw: String = r.get(2)?;
            let uris = serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default();
            let Some(path) = uris
                .iter()
                .find_map(|u| reqwest::Url::parse(u).ok()?.to_file_path().ok())
            else {
                continue;
            };
            let title: String = r.get(1)?;
            out.push(Session {
                agent: AgentProvider::Agy,
                id: format!("{}:{id}", p.key),
                cwd: path.to_string_lossy().into_owned(),
                title: format!(
                    "{} · {}",
                    p.name,
                    if title.is_empty() { &id } else { &title }
                ),
                updated: r.get(3)?,
            });
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.updated));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_and_quota() -> Result<()> {
        assert!(!supported("1.5.15"));
        assert!(supported("1.5.22"));
        assert!(supported("1.6.4"));
        let windows=parse_usage(br#"{"status":"ok","command":{"data":{"groups":[{"name":"Gemini","buckets":[{"remaining_fraction":0.42,"reset_time":"2027-01-01T00:00:00Z"},{"disabled":true,"remaining_fraction":0},{"remaining_fraction":0.0}]}]}}}"#)?;
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].remaining_pct, 42);
        assert!(windows[0].reset_at.is_some());
        assert_eq!(windows[1].remaining_pct, 0);
        assert!(parse_usage(b"{}").is_err());
        assert!(is_not_signed_in(
            "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in."
        ));
        assert!(is_not_signed_in(
            "Error: not signed in; run 'agy.exe login' to sign in"
        ));
        assert!(is_not_signed_in("You are not logged into Antigravity."));
        assert!(!is_not_signed_in("dial tcp 142.250.1.1:443: i/o timeout"));
        Ok(())
    }
    #[test]
    fn profiles_and_sessions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Database::open_in_dir(tmp.path().into())?;
        for n in 1..=2 {
            let a = db.create_account(
                "agy",
                &crate::db::AccountDraft {
                    name: format!("test{n}"),
                    auth_json: format!("{n:032x}"),
                    notes: String::new(),
                },
            )?;
            let p = profile(&db.cli_root(), &a)?;
            let mut cmd = Command::new("mock");
            p.configure(&mut cmd)?;
            let dir = p.home.unwrap().join(".gemini/antigravity-cli");
            let c = rusqlite::Connection::open(dir.join("conversation_summaries.db"))?;
            c.execute_batch(r#"CREATE TABLE conversation_summaries(conversation_id,title,workspace_uris,last_modified_time,parent_conversation_id);
 INSERT INTO conversation_summaries VALUES('same-id','title','["file:///D:/my%20workspace"]','2026-11-17 07:51:57.5821702+00:00','');"#)?;
        }
        let mut ps = profiles(&db);
        ps.retain(|p| p.home.is_some());
        let list = sessions(&ps)?;
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].id, list[1].id);
        assert!(list[0].cwd.ends_with("my workspace"));
        assert!(list[0].updated.is_some());
        assert!(meta("../invalid").is_err());
        Ok(())
    }
    #[test]
    fn migrate_legacy_jobs() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = rusqlite::Connection::open(tmp.path().join("codeswitcher.db"))?;
        db.execute_batch("CREATE TABLE scheduled_jobs(id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT CHECK(agent IN ('codex','claude-code','opencode')),sid,title,cwd,due,prompt,demo,status,detail);INSERT INTO scheduled_jobs VALUES(8,'codex','a','test','project',123,'test',0,'等待中','');")?;
        drop(db);
        let db = Database::open_in_dir(tmp.path().into())?;
        assert_eq!(
            db.conn
                .query_row("SELECT id FROM scheduled_jobs", [], |r| r.get::<_, i64>(0))?,
            8
        );
        db.conn.execute("INSERT INTO scheduled_jobs(agent,sid,title,cwd,due,prompt,demo) VALUES('agy','default:id','t','p',123,'p',0)",[])?;
        Ok(())
    }
}
