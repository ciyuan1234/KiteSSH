<p align="center">
  <img src="docs/app-icon.png" width="96" alt="KiteSSH 应用图标" />
</p>

<h1 align="center">KiteSSH</h1>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>

<p align="center">
  <a href="https://github.com/ciyuan1234/KiteSSH/actions/workflows/ci.yml"><img src="https://github.com/ciyuan1234/KiteSSH/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/ciyuan1234/KiteSSH/releases/latest"><img src="https://img.shields.io/github/v/release/ciyuan1234/KiteSSH" alt="Release" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue" alt="License" /></a>
</p>

> 一款**本地优先、安全透明**的跨平台 SSH 与远程运维工作台。底层由与界面完全解耦的纯 Rust 核心引擎驱动（`russh`、`russh-sftp`、`Argon2id`、`AES-256-GCM`、`SQLite WAL`），上层采用 **Tauri v2 + React 19 + Radix UI** 构建自适应浅/深色毛玻璃界面。

---

## 核心特性

### 多协议连接支持
- **SSH**：基于纯 Rust 异步 `russh`，支持多级 `ProxyJump` 跳板链（带 DAG 环检测与逆序断开）、密码与私钥认证、保存前连通性延迟探测。
- **SFTP**：独立标签页或终端底部抽屉，支持目录跳转、在线查看与编辑远程文本配置（`⌘S` 直接写回，自动拦截二进制及 >2 MiB 文件）、重命名、原生文件选择器上传与可配置分块（64/128/256 KiB）断点续传下载。
- **VNC 远程桌面**：内置 Rust 本地 `WebSocket ↔ RFB` 桥接与 `noVNC` 画布，支持经由 SSH 跳板机隧道访问内网 VNC，支持缩放适配、只读模式与 `Ctrl+Alt+Del`。
- **RDP 远程桌面**：支持端口连通性检测、SSH 跳板自动隧道转发、自定义分辨率/剪贴板/音频并生成 `.rdp` 配置调用系统原生客户端（macOS Windows App / Windows `mstsc` / Linux `xfreerdp`）。
- **Telnet & 本地终端**：纯 Rust RFC 854 Telnet 客户端；桌面端支持 `portable-pty` 原生本地交互 Shell（`zsh` / `bash` / `PowerShell`）。

### 日常运维工作台
- **GPU 加速终端**：`@xterm/xterm` WebGL 渲染，支持终端内搜索（`⌘F`）、持久化常用命令片段库（`⌘J`）、4 套终端配色、字号/行高/回滚行数实时调节，以及移动端/窄屏自动显示的触屏辅助键盘（`Ctrl` 粘滞键、方向键、`Esc`/`Tab` 等）。
- **无 Agent 实时主机监控**：复用已有 SSH 通道采集 `/proc`、磁盘、网卡速率与 Top 进程（兼容 Debian/Ubuntu 与 Alpine/BusyBox），切后台自动暂停轮询省电。
- **端口转发（`-L`）、批量并发执行与会话回放**：
  - 本地端口转发（`-L`）实时显示活跃连接与上下行流量；
  - 基于 `tokio::sync::Semaphore` 的多主机并发执行与单机超时隔离，内置后端强制校验的 `CommandGuard`（标准 / 严格两档，拦截 `rm -rf /`、`mkfs`、`dd of=/dev/`、服务重启等高危命令）；
  - 兼容标准 `asciinema v2`（`.cast`）格式录制与 0.5x–4x 变速回放。

### 透明的安全与隐私默认策略
- **会话录制默认关闭**：新安装与新建连接默认不开启录制（`default_record_audit = false`）。开启前明确披露：仅记录终端原始输出（可能包含命令回显的密码/Token），以未加密纯文本存放于本机应用目录 `recordings/*.cast`（Unix 权限 `0600`），永久保留直至在「录像」逐条删除或在「设置 → 存储」一键清空。
- **诚实的保险箱保护模型**：支持免密快捷启动（Unix `0600` 文件权限 + 完整性校验，界面明确提示其边界），并可在「设置 → 安全」随时 O(1) 升级为 **Argon2id（64 MiB）+ AES-256-GCM + 行级 AAD** 主密码静态加密；支持空闲自动锁屏与桌面系统钥匙串解锁。
- **严格主机身份校验（TOFU + MITM 防护）**：首次连接强制核对 SHA-256 指纹并钉扎到本地 `known_hosts`；指纹变更时拦截告警，并要求显式勾选人工核实确认框后才允许替换。
- **安全的 `~/.ssh/config` 导入**：仅读取配置块中显式声明的 `IdentityFile` 与 `ProxyJump`，绝不静默采集其他私钥或填充假密码。

### 本地优先离线协同与签名自动更新
- **零云端跨设备协同**：在「设置 → 跨设备协同与平台」按需勾选同步范围（主机元数据 / 命令片段 / 端口转发 / 偏好 / 指纹）导出为本地 `.json` 同步包（可通过 AirDrop、Syncthing 或局域网传输）。**默认不含任何凭据**；若显式勾选凭据，强制设置 ≥12 位独立传输口令并以 Argon2id + AES-256-GCM 加密。导入前必须先执行只读差异预览并选择冲突策略（保留本机 / 覆盖冲突 / 两者保留），且绝不覆盖已有不匹配的 `known_hosts` 指纹。
- **Ed25519 签名验证自动更新**：内置 `tauri-plugin-updater`，启动时静默检测（可在「设置 → 存储」关闭）并支持手动检查更新；更新包在安装前均通过内嵌 Ed25519 公钥完成签名校验，支持进度展示、一键安装重启与「跳过此版本」。

---

## 下载与安装

前往 [**GitHub Releases 页面**](https://github.com/ciyuan1234/KiteSSH/releases/latest) 下载对应系统的安装包：

| 系统与架构 | 安装包文件 | 说明 |
| :--- | :--- | :--- |
| **macOS Apple Silicon (M 系列)** | `KiteSSH_*_aarch64.dmg` | 拖入 Applications 即可 |
| **macOS Intel (`x86_64`)** | `KiteSSH_*_x64.dmg` | 拖入 Applications 即可 |
| **Windows (`x64`)** | `KiteSSH_*_x64-setup.exe` 或 `.msi` | 双击运行安装向导 |
| **Linux (`x64 / amd64`)** | `KiteSSH_*_amd64.deb` 或 `.AppImage` | Debian/Ubuntu 用 `apt install ./KiteSSH_*.deb`，通用发行版可直接赋予执行权限运行 `.AppImage` |

> **macOS 首次打开提示说明**：当前开源社区版本尚未使用 Apple 付费开发者证书公证（但自动更新包已启用 Ed25519 签名防篡改）。若 macOS Gatekeeper 提示「无法验证开发者」或「已损坏」，请在终端执行：
> ```bash
> xattr -cr /Applications/KiteSSH.app
> ```
> 然后重新打开即可。

---

## 系统架构

```mermaid
flowchart TD
    UI["Tauri v2 + React 19 + Radix UI（桌面主导航 / 移动底栏 + 触屏辅助键盘）"] --> Tauri["src-tauri（桌面命令、本地 PTY、VNC WS-RFB 桥、RDP 启动器、Ed25519 自动更新）"]
    Tauri --> SSH["kitessh-ssh（russh + russh-sftp + Telnet RFC 854 + 监控 + 批量执行 + Cast v2）"]
    Tauri --> Vault["kitessh-vault（Argon2id + AES-256-GCM + SQLite WAL + known_hosts + 本地离线协同）"]
    CLI["kitessh-cli（无头冒烟与监控 CLI）"] --> SSH
    CLI --> Vault
    SSH --> Domain["kitessh-domain（纯领域实体、设置、平台能力、协同契约 · 零 I/O）"]
    Vault --> Domain
```

更多工程文档：
- [产品需求与非目标 (PRD)](docs/PRD.md)
- [系统架构与威胁模型](docs/ARCHITECTURE.md)
- [架构决策记录 (ADR-0001 ~ ADR-0005)](docs/adr/)
- [性能基准测试说明](docs/BENCHMARKS.md)

---

## 跨平台支持现状（实事求是矩阵）

| 平台 | 运行路线 | 共享 Rust 核心 | 当前构建与验证状态 |
| :--- | :--- | :--- | :--- |
| **macOS (ARM64 / Intel)** | Tauri v2 + `NSVisualEffect` 毛玻璃 | 完整支持 | **已构建并发布 Release（含 Ed25519 自动更新签名）** |
| **Windows (`x64`)** | Tauri v2 + Mica/Acrylic + `mstsc` | 完整支持 | **已通过 GitHub Actions 构建并发布签名 `.msi` / `.exe`** |
| **Linux (`x64`)** | Tauri v2 + CSS 毛玻璃降级 + `xfreerdp` | 完整支持 | **已通过 GitHub Actions 构建、CI 测试并发布签名 `.deb` / `.AppImage`** |
| **iOS** | Tauri v2 Mobile（`#[cfg_attr(mobile, ...)]`） | SSH/SFTP/Vault/Sync（无本地 PTY 与 `.rdp`） | 已完成移动端条件编译与触屏适配；**未在真机/模拟器编译验证** |
| **Android** | Tauri v2 Mobile | SSH/SFTP/Vault/Sync（无本地 PTY 与 `.rdp`） | 已完成移动端条件编译与触屏适配；**未在 Android SDK/NDK 环境验证** |
| **鸿蒙 (HarmonyOS NEXT)** | 独立 ArkUI 壳 + Rust N-API FFI（Tauri v2 不原生支持） | 纯 Rust 核心已解耦；HUKS 钥匙串适配待接入 | **仅完成核心解耦与边界定义，尚未构建验证** |

---

## 开发者本地构建与测试

### 环境要求
- Rust `1.100.1`（仓库内 `rust-toolchain.toml` 会自动指定）
- Node.js `22.18+` / `24+` 与 `pnpm`
- Linux 构建需安装：`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libdbus-1-dev libfuse2`

### 常用命令

```bash
# 安装前端依赖
pnpm install --frozen-lockfile

# 运行前端 TypeScript 单元测试与生产构建
node --test src/lib/validation.test.ts src/lib/updater.test.ts
pnpm build

# 运行 Rust 静态检查与单元测试
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib

# 本地开发模式启动桌面端
pnpm tauri dev

# 构建本机发行安装包
pnpm tauri build

# （可选）启动 4 节点本地 Docker SSH 靶机并运行多主机 E2E 集成测试
docker compose -f docker/docker-compose.test.yml up -d --build --wait
KITESSH_DOCKER_TESTS=1 cargo test -p kitessh-ssh --test docker_ssh_e2e -- --nocapture
docker compose -f docker/docker-compose.test.yml down -v
```

---

## 贡献与开源许可

欢迎通过 Issue 或 Pull Request 参与改进，提交前请先阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。

本项目采用 [**MIT**](LICENSE-MIT) 与 [**Apache-2.0**](LICENSE-APACHE) 双重开源许可，你可以按需任选其一使用。
