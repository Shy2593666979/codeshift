use super::*;
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone)]
struct Location {
    agent: AgentProvider,
    name: String,
    path: PathBuf,
}
#[derive(Clone, Default)]
struct Stats {
    sizes: [u64; 4],
    files: u64,
    links: u64,
}
impl Stats {
    fn total(&self) -> u64 {
        self.sizes.iter().sum()
    }
}
#[derive(Clone)]
struct Row {
    loc: Location,
    stats: Stats,
    link: Option<PathBuf>,
    error: String,
}
struct Review {
    row: Row,
    dest: Option<PathBuf>,
    backup: PathBuf,
    keep: bool,
    expanded: bool,
    error: String,
}
#[derive(Default)]
pub(super) struct Page {
    review: Option<Review>,
    rows: Vec<Row>,
    busy: bool,
    pub(super) moving: bool,
    message: String,
    failed: bool,
}

fn locations(db: &Database) -> Vec<Location> {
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
                            && !name.contains(".codeswitcher-")
                            && (path.join("sessions").is_dir() || path.join("auth.json").is_file())
                            && Some(&path) != crate::codex::codex_dir().ok().as_ref()
                        {
                            add(a, format!("Codex · {name}"), path);
                        }
                    }
                }
            }
            for (name, id) in crate::cli::list(&root).unwrap_or_default() {
                if name.starts_with("codex-") {
                    add(a, name, root.join("profiles").join(id.to_string()))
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
fn size(bytes: u64) -> String {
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
fn category(path: &Path) -> usize {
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
fn inspect(root: &Path, compare: Option<&Path>) -> Result<Stats> {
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
fn scan(loc: Location) -> Row {
    let mut row = Row {
        loc,
        stats: Stats::default(),
        link: None,
        error: String::new(),
    };
    let path = &row.loc.path;
    if !path.is_dir() {
        row.error = "目录不存在或不可访问".into();
        return row;
    }
    if path.symlink_metadata().is_ok_and(|m| reparse(&m)) {
        match fs::read_link(path) {
            Ok(target) => row.link = Some(target),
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
fn idle(agent: AgentProvider) -> Result<()> {
    let names = match agent {
        AgentProvider::Codex => "codex,codex-desktop",
        AgentProvider::ClaudeCode => "claude,claude-code",
        AgentProvider::OpenCode => "opencode,opencode-desktop",
        AgentProvider::Agy => "agy,antigravity",
    };
    ps(
        Path::new(""),
        Path::new(""),
        &format!("if(Get-Process -Name {names} -ErrorAction SilentlyContinue){{exit 1}};exit 0"),
    )
    .with_context(|| {
        format!(
            "请退出 {} 客户端、终端进程及相关扩展后重试",
            agent.display_name()
        )
    })
}
fn junction(link: &Path, target: &Path) -> Result<()> {
    ps(
        link,
        target,
        "New-Item -ItemType Junction -Path $env:CS_FROM -Target $env:CS_TO | Out-Null",
    )?;
    ensure!(
        link.canonicalize()? == target.canonicalize()?,
        "链接验证失败"
    );
    Ok(())
}
fn physical(p: &Path) -> Result<String> {
    Ok(p.canonicalize()?.to_string_lossy().to_lowercase())
}
fn within(path: &str, parent: &str) -> bool {
    path == parent || path.starts_with(&format!("{}\\", parent.trim_end_matches('\\')))
}
fn sibling(path: &Path, suffix: &str) -> Result<PathBuf> {
    let mut s = path.file_name().context("不能操作磁盘根目录")?.to_owned();
    s.push(format!(
        ".codeswitcher-{}-{suffix}",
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
fn check_target(src: &Path, dest: &Path) -> Result<()> {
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
fn migrate(
    loc: &Location,
    link: Option<&Path>,
    dest: &Path,
    check_idle: bool,
    backup: &Path,
    keep: bool,
) -> Result<String> {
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
$acl=Get-Acl -LiteralPath $env:CS_TO
$acl.SetAccessRuleProtection($true,$false)
$uid=[Security.Principal.WindowsIdentity]::GetCurrent().User
$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($uid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
Set-Acl -LiteralPath $env:CS_TO -AclObject $acl
"#).context("无法保护目标目录的访问权限")?;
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
        inspect(src, Some(dest)).context("副本校验失败")?;
        let stage = if link.is_some() {
            dest.to_owned()
        } else {
            let stage = sibling(src, "link")?;
            junction(&stage, dest)?;
            stage
        };
        swap(src, &stage, backup)?;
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
fn display(p: &Path) -> String {
    p.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
}
impl CodeSwitcherApp {
    pub(super) fn migration_nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        h_flex()
            .id("migration-nav")
            .h(px(40.))
            .flex_shrink_0()
            .px_2p5()
            .gap_2p5()
            .items_center()
            .rounded(px(9.))
            .cursor_pointer()
            .text_size(px(type_scale::NAV))
            .text_color(p.label_primary)
            .when(self.page == NavPage::Migration, |e| {
                e.bg(p.system_blue_soft_bg)
                    .text_color(p.system_blue_soft_text)
                    .font_semibold()
            })
            .when(self.page != NavPage::Migration, |e| {
                e.hover(move |s| s.bg(p.nav_hover_bg))
            })
            .child(
                Icon::new(LucideIcon::HardDrive)
                    .size(px(type_scale::NAV_ICON))
                    .text_color(p.system_blue_soft_text),
            )
            .ui_text("数据迁移")
            .on_click(cx.listener(|this, _, _, cx| this.set_page(NavPage::Migration, cx)))
    }
    pub(super) fn scan_storage(&mut self, cx: &mut Context<Self>) {
        if self.migration.busy {
            return;
        }
        self.migration.review = None;
        self.migration.busy = true;
        let sources = locations(&self.db);
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { sources.into_iter().map(scan).collect() })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.migration.rows = rows;
                this.migration.busy = false;
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn review_open(&self) -> bool {
        self.migration.review.is_some()
    }
    fn render_review(&self, review: &Review, compact: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let row = &review.row;
        let restore = row.link.is_some();
        let busy = self.migration.busy;
        let blocked = self.cli.busy || self.codex_busy.is_some();
        let ready = review.dest.is_some() && !busy && !blocked && review.error.is_empty();
        let from = display(row.link.as_deref().unwrap_or(&row.loc.path));
        let to = if restore {
            display(&row.loc.path)
        } else {
            review
                .dest
                .as_deref()
                .map(display)
                .unwrap_or_else(|| "请选择目标文件夹".into())
        };
        let card = || {
            v_flex()
                .rounded(px(16.))
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .shadow(p.group_shadow())
        };
        let heading = h_flex()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .id("review-back")
                    .size(px(32.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.group_border)
                    .bg(p.group_bg)
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.secondary_fill_hover))
                    .child(Icon::new(LucideIcon::ChevronLeft).size(px(18.)))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_review(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::PAGE_TITLE))
                    .font_semibold()
                    .ui_text(format!(
                        "{} {}",
                        if restore { "迁回" } else { "迁移" },
                        row.loc.name
                    )),
            )
            .child(
                div()
                    .text_size(px(type_scale::BODY))
                    .text_color(p.label_secondary)
                    .ui_text(format!("{} 个文件", row.stats.files)),
            )
            .child(div().size(px(3.)).rounded_full().bg(p.label_tertiary))
            .child(
                div()
                    .font_semibold()
                    .text_size(px(16.))
                    .child(size(row.stats.total())),
            );
        let location = |target: bool, label: &'static str, value: String| {
            v_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap_2()
                .child(
                    img(if target {
                        "icons/storage-folder.svg"
                    } else {
                        "icons/storage-drive.svg"
                    })
                    .w(px(if compact { 58. } else { 82. }))
                    .h(px(if compact { 48. } else { 68. })),
                )
                .child(div().font_semibold().text_size(px(15.)).ui_text(label))
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(type_scale::BODY))
                        .text_color(if target && !restore && review.dest.is_none() {
                            p.label_tertiary
                        } else {
                            p.label_secondary
                        })
                        .child(value.replace('\\', "\\\u{200b}")),
                )
        };
        let arrow = h_flex()
            .gap_2()
            .items_center()
            .mt(px(if compact { 9. } else { 20. }))
            .child(div().h(px(1.)).w(px(18.)).bg(p.group_border))
            .child(
                h_flex()
                    .size(px(32.))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .bg(p.system_blue_soft_bg)
                    .child(
                        Icon::new(LucideIcon::ArrowRight)
                            .size(px(17.))
                            .text_color(p.system_blue_soft_text),
                    ),
            )
            .child(div().h(px(1.)).w(px(18.)).bg(p.group_border));
        let route = card()
            .px_5()
            .py(px(if compact { 10. } else { 16. }))
            .gap(px(if compact { 10. } else { 16. }))
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(location(false, "当前位置", from))
                    .child(arrow)
                    .child(location(true, "迁移到", to)),
            )
            .when(!review.error.is_empty(), |e| {
                e.child(
                    div()
                        .text_center()
                        .text_color(p.system_red)
                        .ui_text(review.error.clone()),
                )
            })
            .child(div().h(px(1.)).bg(p.hairline))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .ui_text(if restore {
                                "原位置将恢复为普通文件夹，迁移盘上的副本会保留。"
                            } else {
                                "数据直接存入所选空文件夹，原路径继续可用。"
                            }),
                    )
                    .when(!restore, |e| {
                        e.child(
                            h_flex()
                                .id("pick-target")
                                .items_center()
                                .gap_2()
                                .px_4()
                                .h(px(34.))
                                .rounded(px(9.))
                                .bg(if review.dest.is_some() {
                                    p.system_blue_soft_bg
                                } else {
                                    p.accent_fill
                                })
                                .text_color(if review.dest.is_some() {
                                    p.system_blue_soft_text
                                } else {
                                    rgb(0xffffff).into()
                                })
                                .font_semibold()
                                .child(Icon::new(LucideIcon::Folder).size(px(15.)))
                                .ui_text(if busy {
                                    "选择中…"
                                } else if review.dest.is_some() {
                                    "更改位置"
                                } else {
                                    "选择文件夹"
                                })
                                .when(!busy, |e| {
                                    e.cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.accent_fill_hover).text_color(rgb(0xffffff))
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.pick_target(cx)),
                                        )
                                }),
                        )
                    }),
            );
        let icon = |name: LucideIcon, color: Hsla, bg: Hsla| {
            h_flex()
                .size(px(34.))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .bg(bg)
                .child(Icon::new(name).size(px(18.)).text_color(color))
        };
        let scope = h_flex()
            .id("move-scope")
            .gap_3()
            .items_center()
            .cursor_pointer()
            .py(px(if compact { 11. } else { 16. }))
            .px_5()
            .hover(move |s| s.bg(p.row_hover_bg))
            .child(icon(
                LucideIcon::Files,
                p.system_blue_soft_text,
                p.system_blue_soft_bg,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(div().text_size(px(type_scale::BODY)).font_semibold().ui_text("迁移内容"))
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .ui_text("包含会话、数据库、配置和登录凭证，不含目录外的文件。"),
                    ),
            )
            .child(
                div()
                    .text_color(p.label_secondary)
                    .text_size(px(type_scale::CAPTION))
                    .ui_text(if review.expanded {
                        "收起"
                    } else {
                        "查看明细"
                    }),
            )
            .child(
                Icon::new(if review.expanded {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                })
                .size(px(15.))
                .text_color(p.label_tertiary),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = &mut this.migration.review {
                    r.expanded = !r.expanded;
                    cx.notify()
                }
            }));
        let mut settings = card().overflow_hidden().child(scope);
        if review.expanded {
            let mut details = v_flex()
                .mx_5()
                .mb_4()
                .p_4()
                .gap_2()
                .rounded(px(10.))
                .bg(p.canvas_bg)
                .text_size(px(type_scale::CAPTION));
            let mut parts = h_flex().gap_2();
            for (i, label) in ["会话记录", "数据库", "缓存", "其他文件"]
                .iter()
                .enumerate()
            {
                parts = parts.child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(div().text_color(p.label_secondary).child(*label))
                        .child(
                            div()
                                .font_semibold()
                                .text_size(px(15.))
                                .child(size(row.stats.sizes[i])),
                        ),
                );
            }
            details = details
                .child(parts)
                .child(div().h(px(1.)).my_1().bg(p.hairline))
                .ui_text("会迁移　目录内的文件和共享链接。数据库也可能包含会话。")
                .child(
                    div()
                        .text_color(p.label_secondary)
                        .ui_text("不迁移　目录外的项目、应用程序和共享链接指向的外部文件。"),
                );
            if row.loc.agent == AgentProvider::Codex {
                details = details.child(
                    div()
                        .text_color(p.label_secondary)
                        .ui_text("　　　　跳过 Codex 后台服务的临时通信文件。"),
                )
            }
            settings = settings.child(details);
        }
        if !restore {
            let keep = review.keep;
            let toggle = h_flex()
                .id("keep-original")
                .cursor_pointer()
                .w(px(42.))
                .h(px(24.))
                .p(px(3.))
                .rounded_full()
                .items_center()
                .bg(if keep {
                    p.accent_fill
                } else if p.is_dark {
                    rgb(0x515867).into()
                } else {
                    rgb(0xCBD3DF).into()
                })
                .when(keep, |e| e.justify_end())
                .child(div().rounded_full().size(px(18.)).bg(rgb(0xffffff)))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(r) = &mut this.migration.review {
                        r.keep = !r.keep;
                        cx.notify()
                    }
                }));
            settings = settings.child(div().h(px(1.)).mx_5().bg(p.hairline)).child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .px_5()
                    .py(px(if compact { 11. } else { 16. }))
                    .child(icon(
                        LucideIcon::ShieldCheck,
                        if keep {
                            p.system_green_soft_text
                        } else {
                            p.system_orange_text
                        },
                        if keep {
                            p.system_green_soft_bg
                        } else {
                            p.system_orange_soft_bg
                        },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_semibold()
                                    .text_size(px(type_scale::BODY))
                                    .ui_text("在原盘保留备份"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(if keep {
                                        p.label_secondary
                                    } else {
                                        p.system_orange_text
                                    })
                                    .ui_text(if keep {
                                        format!(
                                            "备份与原目录同级，约占 {}，确认迁移成功后可手动删除。",
                                            size(row.stats.total())
                                        )
                                    } else {
                                        "校验成功后永久删除原副本，不经过回收站。".into()
                                    }),
                            )
                            .when(keep && review.expanded, |e| {
                                e.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_tertiary)
                                        .child(display(&review.backup)),
                                )
                            }),
                    )
                    .child(toggle),
            );
        }
        let footer = h_flex()
            .gap_3()
            .items_center()
            .w_full()
            .max_w(px(920.))
            .child(
                Icon::new(IconName::Info)
                    .size(px(15.))
                    .text_color(p.label_tertiary),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_secondary)
                    .ui_text(if blocked {
                        "请等待账号操作完成"
                    } else {
                        "请先退出相关客户端和扩展"
                    }),
            )
            .child(
                div()
                    .id("review-cancel")
                    .px_4()
                    .py_2()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.secondary_fill))
                    .ui_text("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_review(cx))),
            )
            .child(
                h_flex()
                    .id("review-start")
                    .gap_2()
                    .items_center()
                    .px_5()
                    .h(px(38.))
                    .rounded(px(9.))
                    .font_semibold()
                    .bg(if !ready {
                        p.segmented_trough
                    } else if !review.keep {
                        p.red_fill
                    } else {
                        p.accent_fill
                    })
                    .text_color(if ready {
                        rgb(0xffffff).into()
                    } else {
                        p.label_tertiary
                    })
                    .ui_text(if restore {
                        "开始迁回"
                    } else if review.keep {
                        "开始迁移"
                    } else {
                        "迁移并删除原副本"
                    })
                    .child(Icon::new(LucideIcon::ArrowRight).size(px(15.)))
                    .when(ready, |e| {
                        e.cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.start_move(cx)))
                    }),
            );
        let body = v_flex()
            .w_full()
            .items_center()
            .px_7()
            .py(px(if compact { 10. } else { 16. }))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(920.))
                    .gap(px(if compact { 12. } else { 16. }))
                    .child(heading)
                    .child(route)
                    .child(settings),
            );
        v_flex()
            .size_full()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .bg(p.group_bg)
                    .border_t_1()
                    .border_color(p.group_border)
                    .px_7()
                    .py_3()
                    .child(footer),
            )
    }
    fn choose_move(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.migration.busy || quota::is_demo_mode() {
            return;
        }
        let Some(row) = self.migration.rows.get(index).cloned() else {
            return;
        };
        let restore = row.link.is_some();
        let Ok(backup) = sibling(&row.loc.path, if restore { "old-link" } else { "backup" }) else {
            return;
        };
        let dest = if restore {
            sibling(&row.loc.path, "restore").ok()
        } else {
            None
        };
        self.migration.review = Some(Review {
            row,
            dest,
            backup,
            keep: true,
            expanded: false,
            error: String::new(),
        });
        self.migration.message.clear();
        cx.notify();
    }
    pub(super) fn cancel_review(&mut self, cx: &mut Context<Self>) {
        if !self.migration.moving {
            self.migration.review = None;
            cx.notify()
        }
    }
    fn pick_target(&mut self, cx: &mut Context<Self>) {
        if self.migration.busy {
            return;
        }
        let Some(review) = &self.migration.review else {
            return;
        };
        if review.row.link.is_some() {
            return;
        }
        let loc = review.row.loc.clone();
        let key = review.backup.clone();
        self.migration.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    let dest = rfd::FileDialog::new()
                        .set_title("选择用于存放数据的空文件夹")
                        .pick_folder()?;
                    let error = check_target(&loc.path, &dest)
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_default();
                    Some((dest, error))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.migration.busy = false;
                if let Some(review) = &mut this.migration.review
                    && review.backup == key
                    && let Some((dest, error)) = picked
                {
                    review.dest = Some(dest);
                    review.error = error;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn start_move(&mut self, cx: &mut Context<Self>) {
        if self.migration.busy || quota::is_demo_mode() || self.page != NavPage::Migration {
            return;
        }
        let Some(review) = self.migration.review.as_ref() else {
            return;
        };
        if !review.error.is_empty() || self.cli.busy || self.codex_busy.is_some() {
            return;
        }
        let Some(dest) = review.dest.clone() else {
            return;
        };
        let loc = review.row.loc.clone();
        let link = review.row.link.clone();
        let keep = review.keep;
        let backup = review.backup.clone();
        let verb = if link.is_some() { "迁回" } else { "迁移" };
        self.migration.review = None;
        self.migration.busy = true;
        self.migration.moving = true;
        self.migration.failed = false;
        self.migration.message =
            format!("正在{verb} {}，复制并校验文件中，请勿关闭应用…", loc.name);
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { migrate(&loc, link.as_deref(), &dest, true, &backup, keep) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.migration.moving = false;
                this.migration.busy = false;
                this.migration.failed = result.is_err();
                this.migration.message = result.unwrap_or_else(|e| format!("{e:#}"));
                this.scan_storage(cx);
            });
        })
        .detach();
    }
    pub(super) fn render_storage(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let page = &self.migration;
        if let Some(r) = &page.review {
            return self.render_review(r, compact, cx);
        }
        let colors = [
            p.accent_fill,
            p.system_green,
            p.system_orange,
            p.label_tertiary,
        ];
        let mut content = v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_3()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(type_scale::PAGE_TITLE)).font_semibold().ui_text("数据迁移"))
                    .child(
                        div()
                            .id("scan-storage")
                            .rounded(px(8.))
                            .bg(p.system_blue_soft_bg)
                            .text_color(p.system_blue_soft_text)
                            .px_3()
                            .py_2()
                            .ui_text(if page.busy {
                                "处理中…"
                            } else {
                                "重新扫描"
                            })
                            .when(!page.busy, |e| {
                                e.cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| this.scan_storage(cx)))
                            }),
                    ),
            )
            .child(
                div()
                    .text_color(p.label_secondary)
                    .ui_text("迁移整个数据目录。原路径继续可用，新会话自动写入新位置。"),
            );
        if !page.message.is_empty() {
            content = content.child(
                div()
                    .rounded(px(9.))
                    .p_3()
                    .bg(if page.failed {
                        p.system_red_soft_bg
                    } else {
                        p.system_blue_soft_bg
                    })
                    .ui_text(page.message.clone()),
            )
        }
        if quota::is_demo_mode() {
            content = content.ui_text("演示模式下不访问真实数据目录。")
        }
        for (i, row) in page.rows.iter().enumerate() {
            let total = row.stats.total();
            let linked = row.link.is_some();
            let mut card = v_flex()
                .gap_3()
                .rounded(px(13.))
                .p_4()
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(render_agent_soft_badge(row.loc.agent, 37., 19., &p))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .font_semibold()
                                                .text_size(px(15.))
                                                .truncate()
                                                .ui_text(row.loc.name.clone()),
                                        )
                                        .when(linked, |e| {
                                            e.child(
                                                div()
                                                    .text_size(px(type_scale::CAPTION))
                                                    .text_color(p.system_green_soft_text)
                                                    .ui_text("已链接"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .truncate()
                                        .child(display(&row.loc.path)),
                                )
                                .when_some(row.link.as_ref(), |e, t| {
                                    e.child(
                                        div()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(p.system_blue_soft_text)
                                            .truncate()
                                            .child(format!("→ {}", display(t))),
                                    )
                                }),
                        )
                        .when(row.error.is_empty(), |e| {
                            e.child(div().font_semibold().text_size(px(16.)).child(size(total)))
                                .child(
                                    div()
                                        .id(("move-data", i))
                                        .px_3()
                                        .py_2()
                                        .rounded(px(8.))
                                        .bg(p.system_blue_soft_bg)
                                        .text_color(p.system_blue_soft_text)
                                        .ui_text(if linked {
                                            "迁回原位"
                                        } else {
                                            "迁移设置"
                                        })
                                        .when(!page.busy, |e| {
                                            e.cursor_pointer()
                                                .hover(move |s| {
                                                    s.bg(p.accent_fill).text_color(rgb(0xffffff))
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.choose_move(i, cx)
                                                }))
                                        }),
                                )
                        })
                        .when(!row.error.is_empty(), |e| {
                            e.child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(p.label_secondary)
                                    .ui_text(row.error.clone()),
                            )
                        }),
                );
            if total > 0 {
                let mut bar = h_flex().w_full().h(px(6.)).rounded_full().overflow_hidden();
                let mut legend = h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_4()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_secondary);
                for (k, label) in ["会话", "数据库", "缓存", "其他"].iter().enumerate() {
                    let bytes = row.stats.sizes[k];
                    if bytes > 0 {
                        bar = bar.child(
                            div()
                                .h_full()
                                .w(relative(bytes as f32 / total as f32))
                                .bg(colors[k]),
                        );
                        legend = legend.child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().size(px(7.)).rounded_full().bg(colors[k]))
                                .child(format!("{label} {}", size(bytes))),
                        )
                    }
                }
                card = card.child(bar).child(
                    legend
                        .child(div().flex_1())
                        .ui_text(format!("{} 个文件", row.stats.files)),
                );
            }
            content = content.child(card);
        }
        content = content.child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_secondary).ui_text(
            "仅统计目录内的文件，跳过共享链接。数据库可能包含会话。请选择可信的本地 NTFS 磁盘。",
        ));
        content
    }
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
}
