use crate::db::Database;
use crate::provider::{self, AgentProvider};
use crate::quota;
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
};

pub struct MoveProgress {
    percent: AtomicU8,
    ceiling: AtomicU8,
    phase: Mutex<&'static str>,
}

impl MoveProgress {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            percent: AtomicU8::new(2),
            ceiling: AtomicU8::new(10),
            phase: Mutex::new("正在检查进程与目标路径…"),
        })
    }

    pub fn set(&self, percent: u8, ceiling: u8, phase: &'static str) {
        self.percent.store(percent.min(100), Ordering::Relaxed);
        self.ceiling.store(ceiling.min(100), Ordering::Relaxed);
        if let Ok(mut guard) = self.phase.lock() {
            *guard = phase;
        }
    }

    pub fn snapshot(&self) -> (u8, u8, &'static str) {
        let p = self.percent.load(Ordering::Relaxed);
        let c = self.ceiling.load(Ordering::Relaxed);
        let phase = self.phase.lock().map(|g| *g).unwrap_or("迁移中…");
        (p, c, phase)
    }
}
#[derive(Clone)]
pub struct Location {
    pub agent: AgentProvider,
    pub name: String,
    pub path: PathBuf,
}
#[derive(Clone, Default)]
pub struct Stats {
    pub sizes: [u64; 4],
    pub files: u64,
    pub links: u64,
}
impl Stats {
    pub fn total(&self) -> u64 {
        self.sizes.iter().sum()
    }
}
#[derive(Clone)]
pub struct Row {
    pub loc: Location,
    pub stats: Stats,
    pub link: Option<PathBuf>,
    pub backups: Vec<PathBuf>,
    pub backup_bytes: u64,
    pub error: String,
}
pub fn locations(db: &Database) -> Vec<Location> {
    let root = db.cli_root();
    let mut list = Vec::<Location>::new();
    let mut add = |agent: AgentProvider, name: String, path: PathBuf| {
        if !path.is_absolute() || path.file_name().is_none() {
            return;
        }
        if let Some(found) = list.iter_mut().find(|x| x.path == path) {
            found.name.push_str(&format!(" · {name}"));
            return;
        }
        list.push(Location { agent, name, path });
    };
    if quota::is_demo_mode() {
        return list;
    }
    for a in [
        AgentProvider::Codex,
        AgentProvider::ClaudeCode,
        AgentProvider::Agy,
        AgentProvider::OpenCode,
    ] {
        if let Ok(path) = provider::provider_dir(a) {
            add(a, a.display_name().into(), path)
        }
        if a == AgentProvider::Codex {
            if let Some(home) = dirs::home_dir() {
                let path = home.join(".codex");
                if Some(&path) != crate::codex::codex_dir().ok().as_ref() && path.is_dir() {
                    add(a, "Codex · 默认目录".into(), path)
                }
            }
            if let Some(home) = dirs::home_dir() {
                if let Ok(entries) = fs::read_dir(home) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with(".codex-")
                            && !name.contains(".codeshift-")
                            && !name.contains(".codeswitcher-")
                            && (path.join("sessions").is_dir() || path.join("auth.json").is_file())
                            && Some(&path) != crate::codex::codex_dir().ok().as_ref()
                        {
                            add(a, format!("Codex · {name}"), path);
                        }
                    }
                }
            }
            for item in crate::cli::list(&root).unwrap_or_default() {
                if item.provider == AgentProvider::Codex {
                    add(
                        a,
                        item.name,
                        root.join("profiles").join(item.account_id.to_string()),
                    )
                }
            }
        }
        if a == AgentProvider::Agy {
            for profile in crate::agy::profiles(db) {
                if let Some(home) = profile.home {
                    add(a, profile.name, home.join(".gemini/antigravity-cli"))
                }
            }
        }
    }
    list
}
pub fn size(bytes: u64) -> String {
    let mut n = bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if n < 1024. || unit == "TB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1024.;
    }
    unreachable!()
}
pub fn category(path: &Path) -> usize {
    let s = path.to_string_lossy().to_lowercase();
    if [
        ".db",
        ".sqlite",
        ".sqlite3",
        ".db-wal",
        ".db-shm",
        ".sqlite-wal",
        ".sqlite-shm",
    ]
    .iter()
    .any(|x| s.ends_with(x))
    {
        1
    } else if s.split(['/', '\\']).any(|x| {
        matches!(
            x,
            "sessions"
                | "archived_sessions"
                | "projects"
                | "conversations"
                | "session"
                | "history.jsonl"
        )
    }) {
        0
    } else if s.contains("cache") || s.starts_with("tmp\\") {
        2
    } else {
        3
    }
}
fn reparse(m: &fs::Metadata) -> bool {
    m.file_attributes() & 0x400 != 0
}
const SOCKETS: [&str; 2] = [
    "app-server-daemon/daemon-updater.sock",
    "app-server-control/app-server-control.sock",
];
fn runtime_socket(root: &Path, rel: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW},
    };
    if !SOCKETS.iter().any(|name| Path::new(name) == rel) {
        return false;
    }
    let path: Vec<u16> = root
        .join(rel)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    // Only IO_REPARSE_TAG_AF_UNIX is transient. Never skip a regular file by name.
    unsafe {
        let mut info: WIN32_FIND_DATAW = std::mem::zeroed();
        let handle = FindFirstFileW(path.as_ptr(), &mut info);
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        FindClose(handle);
        info.dwFileAttributes & 0x400 != 0 && info.dwReserved0 == 0x80000023
    }
}
fn digest(path: &Path) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().into())
}
pub fn inspect(root: &Path, compare: Option<&Path>) -> Result<Stats> {
    let mut stats = Stats::default();
    let mut todo = vec![PathBuf::new()];
    while let Some(relative) = todo.pop() {
        let mut count = 0;
        for entry in fs::read_dir(root.join(&relative))? {
            let entry = entry?;
            let rel = relative.join(entry.file_name());
            let path = entry.path();
            let meta = entry.metadata()?;
            if reparse(&meta) && runtime_socket(root, &rel) {
                continue;
            }
            count += 1;
            if let Some(other) = compare {
                let copy = other.join(&rel);
                let m = copy.symlink_metadata()?;
                ensure!(
                    reparse(&meta) == reparse(&m) && meta.is_dir() == m.is_dir(),
                    "目录类型变化"
                );
                if reparse(&meta) {
                    ensure!(
                        fs::read_link(&path)? == fs::read_link(&copy)?,
                        "链接校验失败"
                    )
                } else if meta.is_file() {
                    ensure!(
                        meta.len() == m.len() && digest(&path)? == digest(&copy)?,
                        "文件内容变化，请退出客户端后重试"
                    )
                }
            }
            if reparse(&meta) {
                stats.links += 1
            } else if meta.is_dir() {
                todo.push(rel)
            } else {
                stats.files += 1;
                stats.sizes[category(&rel)] += meta.len()
            }
        }
        if let Some(other) = compare {
            ensure!(
                fs::read_dir(other.join(&relative))?
                    .collect::<std::io::Result<Vec<_>>>()?
                    .len()
                    == count,
                "目录内容发生变化"
            )
        }
    }
    Ok(stats)
}
fn is_backup_for(src: &Path, candidate: &Path) -> bool {
    let (Some(src_parent), Some(cand_parent)) = (src.parent(), candidate.parent()) else {
        return false;
    };
    if src_parent != cand_parent {
        return false;
    }
    let Some(base) = src.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(name) = candidate.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let prefix_new = format!("{base}.codeshift-");
    let prefix_old = format!("{base}.codeswitcher-");
    (name.starts_with(&prefix_new) || name.starts_with(&prefix_old)) && name.ends_with("-backup")
}

pub fn find_backups(src: &Path) -> (Vec<PathBuf>, u64) {
    let Some(parent) = src.parent() else {
        return (Vec::new(), 0);
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return (Vec::new(), 0);
    };
    let mut found = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_backup_for(src, &path) {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if meta.is_dir() && !reparse(&meta) {
            if let Ok(stats) = inspect(&path, None) {
                total = total.saturating_add(stats.total());
            }
            found.push(path);
        }
    }
    (found, total)
}

pub fn clean_backups(src: &Path, backups: &[PathBuf]) -> Result<usize> {
    let src_meta = src.symlink_metadata().context("无法访问源目录")?;
    ensure!(
        reparse(&src_meta) && src.canonicalize().is_ok_and(|p| p.is_dir()),
        "目录尚未完成有效迁移，已停止清理备份"
    );
    let mut removed = 0usize;
    for b in backups {
        ensure!(is_backup_for(src, b), "非法的备份目录路径");
        if !b.try_exists()? {
            continue;
        }
        let meta = b.symlink_metadata().context("无法读取备份目录属性")?;
        ensure!(meta.is_dir() && !reparse(&meta), "拒绝删除链接目录");
        fs::remove_dir_all(b).with_context(|| format!("无法删除备份 {}", display(b)))?;
        removed += 1;
    }
    Ok(removed)
}

pub fn scan(loc: Location) -> Row {
    let mut row = Row {
        loc,
        stats: Stats::default(),
        link: None,
        backups: Vec::new(),
        backup_bytes: 0,
        error: String::new(),
    };
    let path = &row.loc.path;
    if !path.is_dir() {
        row.error = "目录不存在或不可访问".into();
        return row;
    }
    if path.symlink_metadata().is_ok_and(|m| reparse(&m)) {
        match fs::read_link(path) {
            Ok(target) => {
                row.link = Some(target);
                let (backups, backup_bytes) = find_backups(path);
                row.backups = backups;
                row.backup_bytes = backup_bytes;
            }
            Err(_) => {
                row.error = "无法读取链接".into();
                return row;
            }
        }
    }
    match inspect(path, None) {
        Ok(s) => row.stats = s,
        Err(e) => row.error = e.to_string(),
    }
    row
}
fn system(tool: &str) -> Result<Command> {
    let mut c = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").context("找不到 Windows 目录")?)
            .join("System32")
            .join(tool),
    );
    c.creation_flags(0x08000000);
    Ok(c)
}
fn ps(a: &Path, b: &Path, script: &str) -> Result<()> {
    let status = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .env("CS_FROM", a)
        .env("CS_TO", b)
        .arg(format!("$ErrorActionPreference='Stop'; {script}"))
        .output()?
        .status;
    ensure!(
        status.success(),
        "Windows 操作失败，请检查目录权限和磁盘格式"
    );
    Ok(())
}
fn process_names(agent: AgentProvider) -> &'static str {
    match agent {
        AgentProvider::Codex => "codex,codex-desktop,codex-code-mode-host",
        AgentProvider::ClaudeCode => "claude,claude-code",
        AgentProvider::OpenCode => "opencode,opencode-desktop",
        AgentProvider::Agy => "agy,antigravity",
    }
}

pub fn running_process_count(agent: AgentProvider) -> usize {
    let names = process_names(agent);
    let Ok(mut cmd) = system("WindowsPowerShell/v1.0/powershell.exe") else {
        return 0;
    };
    let Ok(out) = cmd
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "(@(Get-Process -Name {names} -ErrorAction SilentlyContinue)).Count"
        ))
        .output()
    else {
        return 0;
    };
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<usize>()
        .unwrap_or(0)
}

pub fn idle(agent: AgentProvider) -> Result<()> {
    let count = running_process_count(agent);
    ensure!(
        count == 0,
        "检测到 {} 仍在后台运行（{} 个进程），请退出或点击「全部关闭」后重试",
        agent.display_name(),
        count
    );
    Ok(())
}

pub fn stop_agent_processes(agent: AgentProvider) -> Result<usize> {
    let before = running_process_count(agent);
    if before == 0 {
        return Ok(0);
    }
    if agent == AgentProvider::Codex {
        if let Ok(mut cmd) = crate::scheduler::program(AgentProvider::Codex) {
            cmd.creation_flags(0x08000000)
                .args(["app-server", "daemon", "stop"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            if let Ok(mut child) = cmd.spawn() {
                for _ in 0..30 {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let names = process_names(agent);
    if let Ok(mut cmd) = system("WindowsPowerShell/v1.0/powershell.exe") {
        let _ = cmd
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "Stop-Process -Name {names} -Force -ErrorAction SilentlyContinue"
            ))
            .output();
    }
    std::thread::sleep(std::time::Duration::from_millis(350));
    let remaining = running_process_count(agent);
    ensure!(
        remaining == 0,
        "仍有 {} 个 {} 进程未能关闭，请在任务管理器中手动结束",
        remaining,
        agent.display_name()
    );
    Ok(before)
}
fn ps_elevated_junction(link: &Path, target: &Path) -> Result<()> {
    use base64::Engine as _;
    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path '{}' -Target '{}' | Out-Null",
        esc(link),
        esc(target)
    );
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let status = system("WindowsPowerShell/v1.0/powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "$p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoProfile','-NonInteractive','-EncodedCommand','{encoded}'); exit $p.ExitCode"
        ))
        .output()?
        .status;
    ensure!(status.success(), "管理员授权未完成或创建目录联接失败");
    Ok(())
}

fn junction(link: &Path, target: &Path) -> Result<()> {
    ps(
        link,
        target,
        "New-Item -ItemType Junction -Path $env:CS_FROM -Target $env:CS_TO | Out-Null",
    )?;
    let check = || -> std::io::Result<bool> { Ok(link.canonicalize()? == target.canonicalize()?) };
    match check() {
        Ok(true) => return Ok(()),
        Ok(false) => {
            let _ = fs::remove_dir(link);
            anyhow::bail!("链接验证失败");
        }
        Err(e) if e.raw_os_error() == Some(448) => {
            // Windows RedirectionGuard rejected the non-elevated mount point; recreate elevated.
            let _ = fs::remove_dir(link);
            ps_elevated_junction(link, target).with_context(|| {
                "系统安全策略拦截了普通权限目录联接（os error 448），请允许管理员授权或右键「以管理员身份运行」CodeShift 后重试"
            })?;
            match check() {
                Ok(true) => return Ok(()),
                Ok(false) => {
                    let _ = fs::remove_dir(link);
                    anyhow::bail!("链接验证失败");
                }
                Err(e2) => {
                    let _ = fs::remove_dir(link);
                    return Err(e2.into());
                }
            }
        }
        Err(e) => {
            let _ = fs::remove_dir(link);
            return Err(e.into());
        }
    }
}
pub fn physical(p: &Path) -> Result<String> {
    Ok(p.canonicalize()?.to_string_lossy().to_lowercase())
}
pub fn within(path: &str, parent: &str) -> bool {
    path == parent || path.starts_with(&format!("{}\\", parent.trim_end_matches('\\')))
}
pub fn sibling(path: &Path, suffix: &str) -> Result<PathBuf> {
    let mut s = path.file_name().context("不能操作磁盘根目录")?.to_owned();
    s.push(format!(
        ".codeshift-{}-{suffix}",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    ));
    Ok(path.with_file_name(s))
}
fn swap(path: &Path, stage: &Path, backup: &Path) -> Result<()> {
    fs::rename(path, backup).context("原目录被占用或无法重命名")?;
    if let Err(e) = fs::rename(stage, path) {
        fs::rename(backup, path).with_context(|| {
            format!(
                "恢复失败，请将 {} 重命名回 {}",
                backup.display(),
                path.display()
            )
        })?;
        anyhow::bail!("切换失败，原目录已恢复。{e}")
    }
    Ok(())
}
pub fn check_target(src: &Path, dest: &Path) -> Result<()> {
    ensure!(
        dest.is_absolute() && dest.file_name().is_some(),
        "请选择磁盘下的空文件夹"
    );
    let meta = dest
        .symlink_metadata()
        .context("无法访问目标文件夹，请重新选择")?;
    ensure!(
        meta.is_dir() && !reparse(&meta),
        "请选择普通文件夹，不能使用目录链接"
    );
    let target = physical(dest)?;
    let source = physical(src)?;
    ensure!(
        !within(&target, &source) && !within(&source, &target),
        "目标文件夹不能与当前目录相同或互相包含"
    );
    ensure!(
        fs::read_dir(dest)?.next().transpose()?.is_none(),
        "所选文件夹不为空，请选择空文件夹，避免覆盖已有文件"
    );
    Ok(())
}
#[cfg(test)]
pub fn migrate(
    loc: &Location,
    link: Option<&Path>,
    dest: &Path,
    check_idle: bool,
    backup: &Path,
    keep: bool,
) -> Result<String> {
    migrate_with_progress(loc, link, dest, check_idle, backup, keep, None)
}

pub fn migrate_with_progress(
    loc: &Location,
    link: Option<&Path>,
    dest: &Path,
    check_idle: bool,
    backup: &Path,
    keep: bool,
    progress: Option<&MoveProgress>,
) -> Result<String> {
    let report = |pct: u8, ceil: u8, phase: &'static str| {
        if let Some(p) = progress {
            p.set(pct, ceil, phase);
        }
    };
    report(3, 10, "正在检查进程与目标路径…");
    let src = &loc.path;
    ensure!(
        src.parent() == backup.parent() && backup != src && !backup.try_exists()?,
        "备份位置已被占用，请重新选择"
    );
    ensure!(
        src.is_absolute() && dest.is_absolute() && src.is_dir() && src.file_name().is_some(),
        "路径无效"
    );
    ensure!(
        src.symlink_metadata().map(|m| reparse(&m))? == link.is_some(),
        "目录已变化，请重新扫描"
    );
    if let Some(old) = link {
        ensure!(fs::read_link(src)? == old, "链接目标已改变")
    }
    if link.is_none() {
        check_target(src, dest)?;
    } else {
        let parent = dest.parent().context("请选择有效位置")?;
        ensure!(
            parent == src.parent().context("原位置无效")?
                && !within(&physical(parent)?, &physical(src)?),
            "迁回临时目录无效"
        );
    }
    let source = physical(src)?;
    for special in [
        dirs::home_dir(),
        dirs::data_dir(),
        dirs::data_local_dir(),
        std::env::current_exe().ok(),
        std::env::var_os("SystemRoot").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(real) = physical(&special) {
            ensure!(
                !within(&real, &source),
                "不允许迁移系统、用户根目录或应用所在目录"
            )
        }
    }
    if check_idle {
        idle(loc.agent)?
    }
    report(8, 14, "正在检查磁盘空间与权限…");
    let bytes = inspect(src, None)?.total();
    ps(src,dest,&format!(r#"
$d=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:CS_TO))
if($d.DriveType -ne 'Fixed' -or $d.DriveFormat -ne 'NTFS' -or $d.AvailableFreeSpace -lt {bytes}){{exit 1}}
"#)).context("请选择空间充足的本地 NTFS 固定磁盘")?;
    if link.is_some() {
        fs::create_dir(dest)?;
    } else {
        check_target(src, dest)?;
    }
    let run = || -> Result<String> {
        ps(src,dest,r#"
$acl=[Security.AccessControl.DirectorySecurity]::new()
$acl.SetAccessRuleProtection($true,$false)
$inherit=[Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit'
$prop=[Security.AccessControl.PropagationFlags]::None
$allow=[Security.AccessControl.AccessControlType]::Allow
$uid=[Security.Principal.WindowsIdentity]::GetCurrent().User
$sys=[Security.Principal.SecurityIdentifier]::new('S-1-5-18')
$adm=[Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
foreach($id in @($uid,$sys,$adm)){
  $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($id,'FullControl',$inherit,$prop,$allow))
}
[IO.Directory]::SetAccessControl($env:CS_TO,$acl)
"#).context("无法保护目标目录的访问权限")?;
        report(15, 70, "正在复制数据文件…");
        // /SJ must apply only to nested links, never to the source root.
        let copy_from = src.canonicalize()?;
        let mut copy = system("robocopy.exe")?;
        copy.arg(display(&copy_from)).arg(dest).args([
            "/E",
            "/COPY:DAT",
            "/DCOPY:DAT",
            "/SJ",
            "/SL",
            "/R:0",
            "/W:0",
            "/NFL",
            "/NDL",
            "/NJH",
            "/NJS",
            "/NP",
        ]);
        for name in SOCKETS {
            if runtime_socket(&copy_from, Path::new(name)) {
                copy.arg("/XF").arg(display(&copy_from.join(name)));
            }
        }
        let status = copy.output()?.status;
        ensure!(
            matches!(status.code(), Some(0 | 1)),
            "复制失败，请检查是否有文件被占用或无法复制的链接"
        );
        ensure!(
            !reparse(&dest.symlink_metadata()?) && src.canonicalize()? == copy_from,
            "复制期间目录已变化"
        );
        if check_idle {
            idle(loc.agent)?
        }
        report(74, 93, "正在校验文件一致性…");
        inspect(src, Some(dest)).context("副本校验失败")?;
        report(94, 98, "正在创建目录联接并切换…");
        let stage = if link.is_some() {
            dest.to_owned()
        } else {
            let stage = sibling(src, "link")?;
            junction(&stage, dest)?;
            stage
        };
        swap(src, &stage, backup)?;
        report(100, 100, "迁移完成");
        if let Some(old) = link {
            let _ = fs::remove_dir(backup);
            Ok(format!("已迁回。迁移盘上的副本仍保留在 {}", display(old)))
        } else if !keep {
            // Only remove the directory just renamed by swap, after rechecking
            // the live junction and comparing the original against the copy.
            let cleanup = || -> Result<()> {
                ensure!(
                    reparse(&src.symlink_metadata()?)
                        && !reparse(&backup.symlink_metadata()?)
                        && !reparse(&dest.symlink_metadata()?)
                        && src.canonicalize()? == dest.canonicalize()?,
                    "目录状态发生变化"
                );
                inspect(backup, Some(dest))?;
                fs::remove_dir_all(backup)?;
                Ok(())
            };
            match cleanup() {
                Ok(()) => Ok(format!(
                    "已迁移至 {}，原位置仅保留目录链接。",
                    display(dest)
                )),
                Err(e) => Ok(format!(
                    "已迁移，原目录未完全清理。请检查 {}（{e}）",
                    display(backup)
                )),
            }
        } else {
            Ok(format!(
                "已迁移。确认历史记录和新会话正常后，可手动删除备份 {}",
                backup.display()
            ))
        }
    };
    run().with_context(|| format!("操作未完成，请检查保留的副本 {}", dest.display()))
}
pub fn display(p: &Path) -> String {
    p.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
}
#[cfg(test)]
mod tests {
    use super::{
        AgentProvider, Location, Result, fs, inspect, junction, migrate, reparse, sibling, swap,
    };
    #[test]
    fn round_trip_with_shared_skills() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let drive = tempfile::tempdir_in(std::env::current_dir()?.join("target"))?;
        let src = tmp.path().join("测试 home");
        let dest = drive.path().join("新目录 & 数据");
        fs::create_dir(&dest)?;
        fs::create_dir_all(src.join("sessions/empty"))?;
        fs::write(src.join("sessions/history.jsonl"), b"test")?;
        fs::write(src.join("state.db"), b"db")?;
        fs::create_dir(tmp.path().join("shared"))?;
        fs::write(tmp.path().join("shared/a"), "skill")?;
        junction(&src.join("skills"), &tmp.path().join("shared"))?;
        let loc = Location {
            agent: AgentProvider::Codex,
            name: "test".into(),
            path: src.clone(),
        };
        assert_eq!(inspect(&src, None)?.sizes, [4, 2, 0, 0]);
        fs::create_dir(src.join("app-server-control"))?;
        let regular = "app-server-control/app-server-control.sock";
        fs::write(src.join(regular), "ordinary")?;
        let backup = sibling(&src, "backup")?;
        migrate(&loc, None, &dest, false, &backup, true)?;
        assert!(backup.is_dir());
        assert_eq!(fs::read(dest.join(regular))?, b"ordinary");
        assert_eq!(src.canonicalize()?, dest.canonicalize()?);
        fs::write(src.join("sessions/new"), "new")?;
        assert_eq!(fs::read(dest.join("sessions/new"))?, b"new");
        assert_eq!(fs::read(src.join("skills/a"))?, b"skill");
        let target = fs::read_link(&src)?;
        migrate(
            &loc,
            Some(&target),
            &sibling(&src, "restore")?,
            false,
            &sibling(&src, "old-link")?,
            true,
        )?;
        assert!(!reparse(&src.symlink_metadata()?));
        assert_eq!(fs::read(src.join("sessions/new"))?, b"new");
        assert_eq!(fs::read(src.join("sessions/history.jsonl"))?, b"test");
        assert_eq!(fs::read(src.join("skills/a"))?, b"skill");
        assert!(src.join("sessions/empty").is_dir());
        let next = drive.path().join("no-backup");
        fs::create_dir(&next)?;
        let temp = sibling(&src, "backup")?;
        migrate(&loc, None, &next, false, &temp, false)?;
        assert!(!temp.try_exists()?);
        assert!(backup.is_dir());
        assert_eq!(fs::read(src.join("sessions/new"))?, b"new");
        assert_eq!(fs::read(src.join("skills/a"))?, b"skill");
        assert_eq!(fs::read(tmp.path().join("shared/a"))?, b"skill");
        Ok(())
    }
    #[test]
    fn refuses_populated_target_without_changing_files() -> Result<()> {
        let src = tempfile::tempdir()?;
        let dest = tempfile::tempdir()?;
        super::check_target(src.path(), dest.path())?;
        fs::write(dest.path().join("history.jsonl"), "existing")?;
        let loc = Location {
            agent: AgentProvider::Codex,
            name: "test".into(),
            path: src.path().to_owned(),
        };
        assert!(
            migrate(
                &loc,
                None,
                dest.path(),
                false,
                &sibling(src.path(), "backup")?,
                true
            )
            .is_err()
        );
        assert_eq!(fs::read(dest.path().join("history.jsonl"))?, b"existing");
        Ok(())
    }
    #[test]
    fn invalid_destinations_and_rollback() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let src = tmp.path().join("home");
        fs::create_dir(&src)?;
        fs::create_dir(src.join("child"))?;
        fs::write(src.join("file"), "keep")?;
        let loc = Location {
            agent: AgentProvider::Codex,
            name: "test".into(),
            path: src.clone(),
        };
        assert!(
            migrate(
                &loc,
                None,
                &src.join("child"),
                false,
                &sibling(&src, "backup")?,
                true
            )
            .is_err()
        );
        assert!(
            migrate(
                &loc,
                None,
                tmp.path(),
                false,
                &sibling(&src, "backup")?,
                true
            )
            .is_err()
        );
        assert!(
            swap(
                &src,
                &tmp.path().join("missing"),
                &tmp.path().join("backup")
            )
            .is_err()
        );
        assert_eq!(fs::read(src.join("file"))?, b"keep");
        Ok(())
    }
    #[test]
    fn verify_detects_same_size_change() -> Result<()> {
        let a = tempfile::tempdir()?;
        let b = tempfile::tempdir()?;
        fs::write(a.path().join("file"), "abc")?;
        fs::write(b.path().join("file"), "abd")?;
        assert!(inspect(a.path(), Some(b.path())).is_err());
        Ok(())
    }

    #[test]
    fn finds_and_cleans_migrated_backups_safely() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let target = tmp.path().join("dest");
        fs::create_dir(&target)?;
        let src = tmp.path().join(".codex-2");
        fs::create_dir(&src)?;
        let bak_new = tmp.path().join(".codex-2.codeshift-20261231-140000-000-backup");
        let bak_old = tmp.path().join(".codex-2.codeswitcher-20261231-130000-000-backup");
        let unrelated = tmp.path().join(".codex.codeshift-20261231-140000-000-backup");
        fs::create_dir(&bak_new)?;
        fs::create_dir(&bak_old)?;
        fs::create_dir(&unrelated)?;
        fs::write(bak_new.join("a.bin"), b"12345")?;
        fs::write(bak_old.join("b.bin"), b"678")?;

        let (found, bytes) = super::find_backups(&src);
        assert_eq!(found.len(), 2);
        assert_eq!(bytes, 8);
        // Must refuse cleaning when src is still a regular directory (not linked).
        assert!(super::clean_backups(&src, &found).is_err());

        // Replace src with a valid junction to target, then cleanup succeeds.
        fs::remove_dir(&src)?;
        junction(&src, &target)?;
        assert_eq!(super::clean_backups(&src, &found)?, 2);
        assert!(!bak_new.exists());
        assert!(!bak_old.exists());
        assert!(unrelated.exists());
        Ok(())
    }
}
