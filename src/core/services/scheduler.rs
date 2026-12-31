use crate::{
    codex,
    db::Database,
    provider::{self, AgentProvider as Agent},
    quota,
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Local, NaiveDateTime, TimeZone};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub agent: Agent,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub updated: Option<i64>,
}

fn read_index(path: &Path, sql: &str, agent: Agent) -> Result<Vec<Session>> {
    if !path.is_file() {
        return Ok(vec![]);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(Session {
            agent,
            id: r.get(0)?,
            title: r.get(1)?,
            cwd: r.get(2)?,
            updated: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn claude_session(path: &Path) -> Option<Session> {
    let id = path.file_stem()?.to_str()?;
    let file = BufReader::new(fs::File::open(path).ok()?.take(4 * 1024 * 1024));
    let mut cwd = None;
    let mut title = None;
    for line in file.lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v["sessionId"] != id || v["isSidechain"] == true {
            continue;
        }
        if let Some(dir) = v["cwd"].as_str() {
            cwd = Some(dir.to_owned());
        }
        if v["type"] == "user" && v["isMeta"] != true {
            let msg = &v["message"]["content"];
            if let Some(t) = msg.as_str().or_else(|| msg[0]["text"].as_str()) {
                title = Some(t.chars().take(100).collect());
            }
        }
        if cwd.is_some() && title.is_some() {
            break;
        }
    }
    Some(Session {
        agent: Agent::ClaudeCode,
        id: id.into(),
        title: title.unwrap_or_else(|| id.into()),
        cwd: cwd?,
        updated: path
            .metadata()
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|v| v.as_secs() as i64),
    })
}

#[cfg(test)]
pub fn sessions(agent: Agent) -> Result<Vec<Session>> {
    sessions_for(
        agent,
        &[crate::agy::Profile {
            key: "default".into(),
            name: "本机 agy".into(),
            home: None,
        }],
    )
}
pub fn sessions_for(agent: Agent, profiles: &[crate::agy::Profile]) -> Result<Vec<Session>> {
    if quota::is_demo_mode() {
        return Ok([
            "优化账号切换逻辑与额度刷新",
            "检查构建结果",
            "检查构建结果",
            "跟进上次评审中的问题，补充定时任务的执行日志和异常状态提示，并核对所有测试用例",
        ]
        .into_iter()
        .enumerate()
        .map(|(n, t)| Session {
            agent,
            id: format!("demo-{n}"),
            title: t.into(),
            cwd: ["CodeShift", "Web Console", "API Server", "CodeShift"][n].into(),
            updated: Some(Local::now().timestamp() - [300, 4800, 86400, 172800][n]),
        })
        .collect());
    }
    let mut list = match agent {
        Agent::Agy => crate::agy::sessions(profiles)?,
        Agent::Codex => {
            let home = codex::codex_dir()?;
            if !home.is_dir() {
                return Ok(vec![]);
            }
            let path = fs::read_dir(home)?
                .flatten()
                .map(|e| e.path())
                .filter_map(|p| {
                    let version = p
                        .file_name()?
                        .to_str()?
                        .strip_prefix("state_")?
                        .strip_suffix(".sqlite")?
                        .parse::<u32>()
                        .ok()?;
                    Some((version, p))
                })
                .max_by_key(|e| e.0);
            let Some((_, path)) = path else {
                return Ok(vec![]);
            };
            read_index(
                &path,
                "SELECT id,coalesce(nullif(title,''),id),cwd,updated_at FROM threads WHERE archived=0 AND source NOT LIKE '%subagent%' ORDER BY updated_at DESC",
                agent,
            )?
        }
        Agent::OpenCode => read_index(
            &provider::opencode_dir()?.join("opencode.db"),
            "SELECT id,coalesce(nullif(title,''),id),directory,CAST(time_updated/1000 AS INTEGER) FROM session WHERE parent_id IS NULL AND time_archived IS NULL ORDER BY time_updated DESC",
            agent,
        )?,
        Agent::ClaudeCode => {
            let dir = provider::claude_dir()?.join("projects");
            if !dir.is_dir() {
                return Ok(vec![]);
            }
            let mut files = vec![];
            for project in fs::read_dir(dir)?.flatten() {
                if let Ok(entries) = fs::read_dir(project.path()) {
                    for f in entries.flatten() {
                        if f.path().extension().is_some_and(|e| e == "jsonl") {
                            files.push((f.metadata()?.modified()?, f.path()));
                        }
                    }
                }
            }
            files.sort_by_key(|f| std::cmp::Reverse(f.0));
            files
                .iter()
                .filter_map(|(_, p)| claude_session(p))
                .collect()
        }
    };
    for s in &mut list {
        if let Some(path) = s.cwd.strip_prefix(r"\\?\") {
            if path.as_bytes().get(1) == Some(&b':') {
                s.cwd = path.to_owned();
            }
        }
        s.title = s
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
    }
    Ok(list)
}

pub fn parse_time(text: &str) -> Result<i64> {
    let time = NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M")
        .context("时间格式应为 YYYY-MM-DD HH:MM")?;
    let time = Local
        .from_local_datetime(&time)
        .single()
        .context("该本地时间无效或有歧义")?
        .timestamp();
    ensure!(time > Local::now().timestamp(), "请选择未来的时间");
    Ok(time)
}

pub(crate) fn program(agent: Agent) -> Result<Command> {
    let (name, script) = match agent {
        Agent::Agy => return Ok(Command::new(crate::agy::binary()?)),
        Agent::Codex => ("codex", "@openai/codex/bin/codex.js"),
        Agent::ClaudeCode => ("claude", "@anthropic-ai/claude-code/cli.js"),
        Agent::OpenCode => ("opencode", "opencode-ai/bin/opencode"),
    };
    let dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|d| d.is_absolute())
        .collect();
    for dir in &dirs {
        let exe = dir.join(format!("{name}.exe"));
        if exe.is_file() {
            return Ok(Command::new(exe));
        }
        let js = dir.join("node_modules").join(script);
        if js.is_file() && dir.join(format!("{name}.cmd")).is_file() {
            if agent == Agent::Codex {
                let (pkg, arch) = if cfg!(target_arch = "aarch64") {
                    ("arm64", "aarch64")
                } else {
                    ("x64", "x86_64")
                };
                let root = dir.join("node_modules/@openai/codex");
                let bin = format!("vendor/{arch}-pc-windows-msvc/bin/codex.exe");
                for path in [
                    root.join(format!("node_modules/@openai/codex-win32-{pkg}"))
                        .join(&bin),
                    root.join(&bin),
                ] {
                    if path.is_file() {
                        return Ok(Command::new(path));
                    }
                }
            }
            let node = dirs
                .iter()
                .map(|p| p.join("node.exe"))
                .find(|p| p.is_file())
                .context("未找到 node.exe")?;
            let mut cmd = Command::new(node);
            cmd.arg(js);
            return Ok(cmd);
        }
    }
    if agent == Agent::Codex
        && let Ok(codex_dir) = crate::codex::codex_dir()
    {
        let managed = codex_dir.join("packages/app-server-daemon/current/bin/codex.exe");
        if managed.is_file() {
            return Ok(Command::new(managed));
        }
    }
    bail!("未找到 {}，请安装并加入 PATH", agent.display_name())
}

fn resume(cmd: &mut Command, s: &Session, prompt: &str) -> Result<()> {
    let id = if s.agent == Agent::Agy {
        s.id.split_once(':').context("agy 会话缺少账号")?.1
    } else {
        &s.id
    };
    ensure!(
        !id.starts_with('-')
            && !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "无效的会话 ID"
    );
    match s.agent {
        Agent::Codex => cmd.args(["exec", "resume", "--skip-git-repo-check", &s.id, "-"]),
        Agent::ClaudeCode => cmd.args(["--print", "--resume", &s.id]),
        Agent::Agy => cmd
            .env("AGY_CLI_NONINTERACTIVE_HEADLESS", "1")
            .args(["--conversation", id])
            .arg(format!("--print={prompt}")),
        Agent::OpenCode => cmd.args(["run", "--session", &s.id]),
    };
    cmd.current_dir(&s.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(())
}

fn run(s: &Session, prompt: &str, profiles: &[crate::agy::Profile]) -> Result<()> {
    ensure!(Path::new(&s.cwd).is_dir(), "原项目目录不存在");
    ensure!(
        sessions_for(s.agent, profiles)?
            .iter()
            .any(|v| v.id == s.id && v.cwd == s.cwd),
        "原会话已不存在或目录已变更"
    );
    let mut cmd = program(s.agent)?;
    if s.agent == Agent::Agy {
        let (key, _) = s.id.split_once(':').context("无效的 agy 会话")?;
        let profile = profiles
            .iter()
            .find(|p| p.key == key)
            .context("原 agy 账号已移除")?;
        if profile.home.is_some() {
            crate::agy::inspect()?;
        }
        profile.configure(&mut cmd)?;
    }
    resume(&mut cmd, s, prompt)?;
    if s.agent == Agent::Agy {
        let status = cmd.stdin(Stdio::null()).status().context("无法启动 agy")?;
        ensure!(status.success(), "agy 执行失败，请核对登录、会话和权限");
        return Ok(());
    }
    let mut child = cmd.spawn().context("无法启动客户端")?;
    let sent = child
        .stdin
        .take()
        .context("无法传入任务")?
        .write_all(prompt.as_bytes());
    let status = child.wait()?;
    sent?;
    ensure!(
        status.success(),
        "客户端退出码 {}，请检查登录、权限及会话状态",
        status.code().unwrap_or(-1)
    );
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
pub struct Job {
    pub id: i64,
    pub session: Session,
    pub due: i64,
    pub prompt: String,
    pub status: String,
    pub detail: String,
}

impl Database {
    pub fn jobs(&self) -> Result<Vec<Job>> {
        let mut st=self.conn.prepare("SELECT id,agent,sid,title,cwd,due,prompt,status,detail FROM scheduled_jobs WHERE demo=? ORDER BY status IN ('等待中','执行中') DESC, CASE WHEN status='等待中' THEN due ELSE -due END")?;
        let rows = st.query_map([quota::is_demo_mode()], |r| {
            Ok(Job {
                id: r.get(0)?,
                session: Session {
                    agent: Agent::from_id(&r.get::<_, String>(1)?),
                    id: r.get(2)?,
                    title: r.get(3)?,
                    cwd: r.get(4)?,
                    updated: None,
                },
                due: r.get(5)?,
                prompt: r.get(6)?,
                status: r.get(7)?,
                detail: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn schedule(&self, s: &Session, due: i64, prompt: &str) -> Result<()> {
        ensure!(due > Local::now().timestamp(), "请选择未来的时间");
        ensure!(!prompt.trim().is_empty(), "请填写任务需求");
        if !quota::is_demo_mode() {
            ensure!(Path::new(&s.cwd).is_dir(), "会话的项目目录不存在");
            program(s.agent)?;
        }
        self.conn.execute(
            "INSERT INTO scheduled_jobs(agent,sid,title,cwd,due,prompt,demo) VALUES(?,?,?,?,?,?,?)",
            params![
                s.agent.id(),
                s.id,
                s.title,
                s.cwd,
                due,
                prompt.trim(),
                quota::is_demo_mode()
            ],
        )?;
        Ok(())
    }
    pub fn cancel_job(&self, id: i64) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE scheduled_jobs SET status='已取消' WHERE id=? AND status='等待中' AND demo=?",
            params![id, quota::is_demo_mode()],
        )?;
        ensure!(changed == 1, "任务已开始或状态已变化，无法取消");
        Ok(())
    }

    pub fn remove_job(&self, job: &Job) -> Result<()> {
        let changed=self.conn.execute(
            "DELETE FROM scheduled_jobs WHERE id=? AND status=? AND demo=? AND status NOT IN ('等待中','执行中')",
            params![job.id,job.status,quota::is_demo_mode()])?;
        ensure!(changed == 1, "任务状态已变化，无法移除记录");
        Ok(())
    }
    // A lock belongs to the dispatcher, not the CLI. Never replay an interrupted
    // submission: its message may already have reached the original conversation.
    fn job_lock(&self, id: i64) -> Result<Option<fs::File>> {
        let path = Path::new(self.conn.path().context("无法定位数据库")?)
            .with_extension(format!("job-{id}.lock"));
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(err)) => Err(err.into()),
        }
    }
    pub fn recover_jobs(&self) -> Result<()> {
        let mut st = self
            .conn
            .prepare("SELECT id FROM scheduled_jobs WHERE status='执行中' AND demo=?")?;
        let ids = st
            .query_map([quota::is_demo_mode()], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            if let Some(_lock) = self.job_lock(id)? {
                self.conn.execute("UPDATE scheduled_jobs SET status='待核对',detail='上次运行中断，请在原会话核对执行结果' WHERE id=? AND status='执行中'",[id])?;
            }
        }
        Ok(())
    }
    fn claim(&self, id: i64, now: i64) -> Result<bool> {
        Ok(self.conn.execute("UPDATE scheduled_jobs SET status='执行中' WHERE id=? AND due<=? AND status='等待中' AND demo=? AND NOT EXISTS(SELECT 1 FROM scheduled_jobs b WHERE b.sid=scheduled_jobs.sid AND b.agent=scheduled_jobs.agent AND b.demo=scheduled_jobs.demo AND b.status='执行中')",params![id,now,quota::is_demo_mode()])?==1)
    }
    pub fn tick_jobs(&self) -> Result<bool> {
        let now = Local::now().timestamp();
        let due=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM scheduled_jobs WHERE status='等待中' AND due<=? AND demo=?)",params![now,quota::is_demo_mode()],|r|r.get::<_,bool>(0))?;
        if !due {
            return Ok(false);
        }
        let mut changed = false;
        for job in self
            .jobs()?
            .into_iter()
            .filter(|j| j.status == "等待中" && j.due <= now)
        {
            let Some(lock) = self.job_lock(job.id)? else {
                continue;
            };
            if !self.claim(job.id, now)? {
                continue;
            }
            changed = true;
            let path = self.conn.path().context("任务数据库不可用")?.to_owned();
            let profiles = if job.session.agent == Agent::Agy {
                crate::agy::profiles(self)
            } else {
                vec![]
            };
            let demo = quota::is_demo_mode();
            thread::spawn(move || {
                let _guard = lock;
                let result = if demo {
                    Ok(())
                } else {
                    run(&job.session, &job.prompt, &profiles)
                };
                let (status, detail) = match result {
                    Ok(()) if demo => ("已模拟", String::new()),
                    Ok(()) => ("已完成", String::new()),
                    Err(e) => ("失败", format!("{e:#}")),
                };
                if let Ok(db) = Connection::open(path) {
                    let _ = db.execute(
                        "UPDATE scheduled_jobs SET status=?,detail=? WHERE id=?",
                        params![status, detail, job.id],
                    );
                }
            });
        }
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
