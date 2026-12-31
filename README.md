<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/icons/app-logo.png" />
  <img src="assets/icons/app-logo.png" width="76" height="76" alt="CodeShift Logo" />
</picture>

# CodeShift

**Windows 轻量级 AI Coding Agent 桌面工作台**

多账号一键切换 · 实时额度看板 · 本地用量统计 · 独立 CLI 并发 · 定时任务与智能补触发 · 离线 2FA · 跨盘数据迁移 · 应用内自动更新

<p>
  <img src="https://img.shields.io/badge/Rust-2024-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/UI-GPUI%20%2B%20Apple%20HIG-0071EC?style=flat-square" alt="GPUI" />
  <img src="https://img.shields.io/badge/Platform-Windows-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows" />
  <img src="https://img.shields.io/badge/Storage-SQLite%20%2B%20DPAPI-10A37F?style=flat-square" alt="SQLite DPAPI" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-6E6E76?style=flat-square" alt="MIT License" /></a>
</p>

<p>
  <a href="#核心能力">核心能力</a> ·
  <a href="#界面预览">界面预览</a> ·
  <a href="#功能详解">功能详解</a> ·
  <a href="#数据安全与加密">安全说明</a> ·
  <a href="#快捷键">快捷键</a> ·
  <a href="#本地构建">本地构建</a>
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/codex-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/codex-light.png" />
  <img src="docs/screenshots/codex-light.png" width="920" alt="CodeShift 主界面" />
</picture>

</div>

---

## 核心能力

基于 **Rust + GPUI (`gpui-kit`) + 内置 SQLite** 原生构建，无 Electron / WebView 内存负担，遵循 **Apple HIG** 浅色与深色双主题规范；侧边栏支持**长按组内拖动排序**（严格隔离「账号管理」与「工具」分组，自动持久化保存）。

### 支持的 Coding Agents

| Agent | 凭证管理与切换 | 额度监控 | 特色能力 |
| :--- | :--- | :--- | :--- |
| **Codex** | `~/.codex/auth.json` 原子替换 + 第三方中转 `config.toml` 同步 | 5H / 周剩余额度与重置倒计时 | OAuth / 第三方 API Key 快捷填写与拉取模型、后台身份核对、Plus 5H 自动续窗 |
| **Claude Code** | `settings.json` 智能合并 + `.credentials.json` OAuth | 5H / 周剩余额度（OAuth 订阅） | 支持中转站 API Key / Base URL / 拉取模型列表，切换时保留主题与偏好设置 |
| **Antigravity (`agy`)** | 本机默认登录 + 独立隔离环境 | 每分钟 `agy usage --json` 刷新 + 手动刷新 | 未登录一键「去登录」授权、行内直启终端、`本机 / 独立` 分段筛选 |
| **OpenCode** | `~/.local/share/opencode/auth.json` 多 Provider 管理 | — | OAuth / API Key 表单快捷创建、多供应商混合配置自动识别与过滤 |

### 内置开发者工具

| 模块 | 说明 |
| :--- | :--- |
| **2FA 验证** | 纯本地离线 RFC 6238 TOTP，支持 Base32 / `otpauth://`，默认脱敏、一键展开与复制 |
| **定时任务** | 支持「先选项目、再选会话」双栏检索各 Agent 本地历史，按周日历自动调度 Prompt 任务并记录日志 |
| **每日触发 & 智能补触发** | 为 Codex Plus 账号配置每日首次触发时间，5H 窗口重置后自动续窗，异常漂移二次复核补发 |
| **CLI 命令** | 自定义任意合法终端命令名（不强制前缀，实时合法性校验），绑定独立原生启动器并加入用户 PATH，多账号并发互不干扰 |
| **数据迁移** | 扫描各 Agent 与隔离环境磁盘占用，确认页内实时展示迁移进度条；若进程占用支持一键「全部关闭」，校验后通过 NTFS 目录联接安全迁移并可一键迁回 |
| **用量统计** | 纯本地离线高速扫描 Codex / Claude Code / Antigravity / OpenCode 日志，展示总 Token、等效 API 费用、缓存命中率、每日趋势与模型/项目分布 |
| **设置与自动更新** | 浅色/深色外观、开机自启、最小化到系统托盘、锁屏防休眠，以及 GitHub Release 静默检测与 SHA-256 校验一键应用内升级 |

---

## 界面预览

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/usage-light.png" alt="多端本地用量统计浅色" />
      <p align="center"><sub>用量统计 · 多 Agent Token / 费用与模型分布</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/usage-dark.png" alt="多端本地用量统计深色" />
      <p align="center"><sub>用量统计 · 深色模式与每日堆叠趋势</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/codex-dark.png" alt="深色模式与实时额度" />
      <p align="center"><sub>深色模式 · 实时 5H / 周额度看板</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/agy-light.png" alt="Antigravity 多账号与额度" />
      <p align="center"><sub>Antigravity · 本机与独立环境额度管理</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/totp-light.png" alt="离线 2FA 验证" />
      <p align="center"><sub>2FA 验证 · 离线 6 位动态码与倒计时</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/trigger-light.png" alt="Codex Plus 每日触发" />
      <p align="center"><sub>每日触发 · Codex Plus 5H 窗口自动续窗</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/schedule-light.png" alt="定时任务周日历视图" />
      <p align="center"><sub>定时任务 · 周日历与跨 Agent 会话调度</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/schedule-picker-light.png" alt="双栏项目会话选择器" />
      <p align="center"><sub>新建任务 · 先选项目再选会话双栏选择器</sub></p>
    </td>
  </tr>
</table>

---

## 功能详解

<details>
<summary><b>Codex 切换与身份核对机制</b></summary>

<br />

- 默认使用启动时继承的 `CODEX_HOME`（默认 `%USERPROFILE%\.codex`），仅支持文件凭证；检测到 `keyring`、`auto`、`ephemeral` 或配置解析失败时会停止写入。
- 点击「切换」后先加密备份旧凭证（保留最近 20 份）再原子替换 `auth.json`，随后核对 Codex 共享后台或独立 CLI 返回的邮箱。
- 仅在用户主动切换、后台邮箱不一致且所有已载入会话均报告空闲时，才尝试重启后台并重新核对；会话忙碌时保持「待生效」，待空闲后再点核对。
- 同邮箱多条记录、API Key 或 CLI 无法核对时保留「待生效」。

</details>

<details>
<summary><b>Antigravity CLI（agy）多账号隔离与额度</b></summary>

<br />

- 点击「关联本机 agy」即可接入本机默认登录；需要独立账号时点击「添加账号」，保存后在账号行点击「去登录」即可打开独立终端完成 Google 授权（完成后自动刷新额度），不会影响本机默认登录。
- 页面支持搜索与「全部 / 本机 / 独立」分段筛选，账号行右侧可直接一键启动对应环境的 `agy` 终端；「切换」不影响系统裸命令 `agy`、已运行进程及已绑定命令。
- 独立环境存放在应用数据目录下的 `cli\agy`，可在「CLI 命令」中创建 `agy-1`、`agy-2` 等并发命令（首次保存后重开终端，可用 `agy-1 --continue` 恢复最近会话）。
- 独立登录与 `agy usage --json` 额度查询要求 `agy >= 1.5.22`；优先查找 `%LOCALAPPDATA%\CodeShift\runtime\agy.exe`（兼容旧版 `CodeSwitcher\runtime\agy.exe`），否则从 `PATH` 或官方目录查找。

</details>

<details>
<summary><b>独立 CLI 命令（自定义命令名并发运行）</b></summary>

<br />

- 打开「工具 → CLI 命令」（`Ctrl+7`），新建任意合法命令名（支持字母、数字、`-`、`_`，不强制 `codex-` / `agy-` 前缀，输入时实时校验保留字与重名冲突）并绑定目标账号；保存后重开终端即可并发运行（如 `work`、`work resume`），关闭 CodeShift 后命令仍独立可用。
- 首次保存自动将专用 `bin` 目录追加至用户 `PATH`，不改写终端 Profile 或原始命令，并自动检测 `PATH` 及 PowerShell 配置中的同名冲突。
- 每个账号在数据目录 `cli\profiles` 下拥有独立会话、历史与原生 `auth.json`；启动时自动同步主 `CODEX_HOME\config.toml`（含 MCP 配置），并通过 Windows 目录联接共享主 `skills` 目录。
- Codex 并发命令需要本机安装支持 `--no-daemon` 的 Codex CLI；更新凭证或删除账号前请先解除对应命令绑定。

</details>

<details>
<summary><b>定时任务、每日触发与智能补触发</b></summary>

<br />

- **定时任务**（`Ctrl+5`）：支持 Codex / Claude Code / Antigravity / OpenCode，采用「先选项目、再选对应会话」双栏选择器（支持按项目名或会话标题搜索），按原工作目录与会话 ID 定时执行（`agy` 任务通过 `--print` 传参，请勿填写密钥等敏感内容）。
- **每日触发**（`Ctrl+6`）：为 Codex Plus 账号分别开启，每日首次时间默认本地 `07:00`（按 15 分钟步进）。当天提前使用过的账号自动跳过首次时间，后续每次在服务端 5H 窗口重置后 `+1 分钟` 先核对额度再按需触发。
- **智能补触发**：约每分钟核对已开启账号额度；若已确认的当日窗口提前消失、或用量为零且重置时间随查询向后漂移，间隔 12 秒二次复核均符合条件才通过独立 HTTPS 通道补发（不读用户配置、不复制刷新令牌、不切换当前账号）。
- 上述调度均在本地运行，需保持应用处于开启状态。

</details>

<details>
<summary><b>跨盘数据迁移（NTFS 校验、实时进度与一键结束占用进程）</b></summary>

<br />

1. 打开「工具 → 数据迁移」（`Ctrl+8`），扫描 Codex、Claude Code、Antigravity、OpenCode 及各独立 CLI 环境的磁盘占用。
2. 点击「开始迁移」后在确认页选择目标 NTFS 空目录（如 `D:\codex`，数据直接写入该目录）；若后台仍有对应 Agent 客户端或守护进程占用文件，页面会直接提示并支持一键「全部关闭」后立即重试。
3. 迁移过程中在确认页实时显示阶段进度条与百分比：自动复制文件（跳过 Codex 临时套接字）、逐文件校验内容与内部链接，再将原目录重命名并在原位创建 Windows 目录联接；默认保留原盘同级备份，确认历史无误后手动删除释放空间。
4. 随时可点击「迁回原位」将最新数据复制校验并恢复为普通目录。

</details>

<details>
<summary><b>系统托盘、防休眠与应用内自动更新</b></summary>

<br />

- **系统托盘与常驻后台**：支持「关闭窗口时最小化到托盘」（`Esc` 键无弹窗时亦可快速收纳到托盘）及「开机自动启动」，右键托盘菜单采用无抢焦设计，完美兼容 Windows 11 溢出托盘面板。
- **锁屏防休眠**：可在「设置」中开启「锁屏后阻止系统自动休眠」（`SetThreadExecutionState`），锁屏与熄屏后仍能保持定时任务与每日触发按时执行。
- **应用内自动更新**：启动后静默检测 GitHub Releases 最新版本；无更新时侧边栏右下角显示在线绿点，发现新版本后切换为绿色 `↑` 图标；点击进入设置页点「立即更新」，应用内实时流式下载 `CodeShift-Setup.exe`、对照 `SHA256SUMS.txt` 逐字节校验完整性并自动拉起安装程序完成覆盖升级。

</details>

---

## 数据安全与加密

- **Windows DPAPI 加密**：首次启动时在单个事务中自动使用当前 Windows 用户的 DPAPI 加密所有账号凭证与 2FA 密钥，并开启 SQLite `secure_delete`。
- **加密备份**：新生成的凭证备份均以 `.json.dpapi` 保存，可在原 Windows 用户下直接通过文件选择器导入。
- **数据目录与向下兼容**：
  - 全新安装默认存储于 `%APPDATA%\CodeShift\codeshift.db`。
  - 若本机已存在旧版 `%APPDATA%\CodeSwitcher\codeswitcher.db`，将自动平滑沿用，不影响原有 DPAPI 密钥、已绑定的 CLI 命令与目录联接。
- **分发提示**：切勿将个人 `%APPDATA%\CodeShift` / `CodeSwitcher` 目录随程序一起打包分发。

---

## 快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Ctrl + 1` ~ `Ctrl + 3` | 切换 Codex / Claude Code / OpenCode |
| `Ctrl + 4` ~ `Ctrl + 9` | 切换 2FA 验证 / 定时任务 / 每日触发 / CLI 命令 / 数据迁移 / 用量统计 |
| `Ctrl + ,` | 打开设置 |
| `Ctrl + N` | 当前页面新建账号 / 密钥 / 任务 / CLI 命令 |
| `Ctrl + F` | 聚焦当前页面搜索框 |
| `Ctrl + B` | 展开 / 收起左侧边栏 |
| `Esc` | 关闭当前弹窗或取消迁移预览；无弹窗时最小化到系统托盘（或退出） |

---

## 本地构建

环境要求：**Windows 10/11 (x64)**、**Rust 工具链**（由 [rust-toolchain.toml](rust-toolchain.toml) 自动锁定）、**Windows SDK**（含 `fxc.exe` 与 `rc.exe`）。

```powershell
# 1. 如 Windows SDK 不在默认注册表路径，先指定 fxc.exe：
$env:GPUI_FXC_PATH = (Get-Command fxc.exe).Source

# 2. 运行全部单元测试（TOTP / DPAPI / 额度解析 / CLI 生命周期 / 迁移校验 / 调度）
cargo test

# 3. 启动开发版
cargo run

# 4. 构建单文件精简 Release（无控制台黑窗，已开启 LTO 与 strip）
cargo build --release
```

---

## License

[MIT](LICENSE) © 2026 CodeShift contributors
