# Surge Pilot

macOS（本机 Surge CLI）与 Windows（mihomo / FlClash External Controller API + 本地 YAML）双后端可视化分流管理器，基于 Rust 2024 与 GPUI Kit。运行 `cargo run --locked`，只读检查 `cargo run --locked -- --check-live`，把现有 Surge 配置一键转为 Windows mihomo 配置 `cargo run --locked -- --convert-surge surge.conf config.yaml`，运行回归测试 `cargo test --locked`。

## 安装

- **macOS (Apple Silicon + Surge)**：`brew install --cask b1anker/tap/surge-pilot`（首次安装时 Homebrew 会询问是否信任该 cask，回答 y），或从 [Releases](https://github.com/B1anker/surge-pilot/releases) 下载 DMG。应用未签名，首次打开被 Gatekeeper 拦截时，先尝试打开一次，再到「系统设置 → 隐私与安全性」点「仍要打开」。
- **Windows (x64 + FlClash / mihomo)**：从 GitHub Actions 的 `Windows Build & Test` 工作流或 Releases 下载 `Surge-Pilot-windows-x86_64.zip`，或本机执行 `cargo build --locked --release`。详细配置、FlClash 对接与 Surge 配置转换见 [docs/windows-mihomo.md](docs/windows-mihomo.md)。

## 正式模式

仅对当前的 AI - DNS Proxy 启用。启动时确认可编辑版本、模块状态、主配置校验以及有序规则的无损读回。检查失败进入只读模式，其他配置或已有独立 JSON 草稿保留草稿模式。启动不会发布任何改动。以侧栏状态为准。

输入域名或 HTTP(S) 网址，回车解析线上策略。选组、移动、服务包、停用和删除都会立即应用。精确域名只影响该主机，域名后缀覆盖子域名。每条规则行可直接切换 `extended-matching`（域名按 SNI/Host 兜底）或 `include-children`（App 同时匹配子进程），也可点「编辑」修改规则类型、匹配值、策略组、参数和备注；保存后走同一套备份、校验与撤销流程。

切换到「App 进程」类型会扫描 `/Applications`、`/System/Applications` 和 `~/Applications` 下的 App，同时展示显示名、真实可执行进程名和 Bundle 路径；可一键填入 App 路径（`/Applications/Foo.app/`，推荐，覆盖 App 内 Helper）或仅填进程名。工具栏可撤销本次会话的操作，撤销同样写回 Surge。应用期间等待状态栏给出结果再继续操作或退出。

主配置的规则只通过 surge-cli profile section set 修改 Rule 段，携带版本号。本地 SurgePilot.sgmodule 保持独立，更新后重载。停用的规则保存在原处的专用注释中。新增规则默认置于端口保护后，更具体的例外放在匹配的父规则之前。合并预览不用于安装，复制完整规则会包含私有链接。

每次提交前将主配置、独立规则文件与本地模块备份至 ~/Library/Application Support/Surge Pilot/backups/Rules_*。写入后读回、校验，核对启用或修改的具体域名策略。规则解析不测试网站连通性。进程、关键词、删除与停用依靠配置读回验证。发现错误时尝试恢复；并发改动或回滚无法确认时不要继续编辑，核对备份及 Surge 后重开。两个文件不具备系统级跨文件原子性，异常退出时需检查最近备份。

其他配置的草稿保存在 ~/Library/Application Support/Surge Pilot/ 下分配置 JSON。staging 为历史快照，不参与发布。不要分享配置、节点或备份。

## 独立规则文件

AI - DNS Proxy.conf 的 [Rule] 段只保留 `#!include SurgePilot.dconf`。独立文件存放完整有序规则段，包括只读的局域网、端口、外部规则集和兜底行。GitHub 等原有高优先级覆写仍由 SurgePilot.sgmodule 独立管理。两者均存放在 Surge 的 Profiles 目录，应用退出后继续生效。

启动和提交时核对主配置、引用文件、模块和 Surge 返回的实际编辑目标。正式模式通过 section set 更新独立文件，校验时检查完整主配置。备份含主配置、独立文件和模块。恢复迁移前快照时恢复原主配置及模块，再重载 Surge 并重启 Pilot。不要把合并预览覆盖到任意单个文件。

## DNS 与 Host

左侧进入「DNS 与 Host」，或用 `cargo run --locked -- --hosts` 启动。搜索域名或地址，输入具体主机名后回车调用 Surge DNS 查询。添加时在搜索框输入完整域名或 *.example.com，选择指定 DNS 或固定 IP 并填写地址。编辑按钮载入当前值，＋ 多选可批量修改、停用、启用和删除。此页的撤销只影响 Host。

本地记录存放于 Surge Profiles/SurgePilot-Host.dconf。主配置依次引用本地文件和原远程 URL，保持解析顺序。MagicDNS 受保护，远程条目只读。「重新读取」从当前 Surge 获取映射，远程同步仍由 Surge 执行。每次提交在应用支持目录的 backups/Host_* 内备份本地文件，验证主配置并重载，比较生效记录，失败时尝试恢复。检测到外部修改时先重新读取。不要将包含私人 URL 的主配置发给他人。

## 最终配置

侧栏「最终配置」以只读方式展示展开本地引用后的完整配置。`[Rule]` 中本地模块 SurgePilot.sgmodule 的规则在前，随后是独立规则文件 SurgePilot.dconf（或主配置内联规则）；`[Host]` 的 `#!include SurgePilot-Host.dconf` 展开为本地 Host 文件；停用规则以注释保留。远程订阅与远程 Host 的 `#!include` 不联网抓取，保持原样。

默认对链接的路径/参数与节点凭据打码，可用「显示私有链接与凭据」切换为原文，切换后页内会有提示。「复制完整配置」始终复制未打码全文，请勿分享。草稿模式下内容来自当前草稿，尚未写入 Surge。

## 开发

后台截图与自动化测试见 [docs/development.md](docs/development.md)，可用 `scripts/screenshot.sh` 离屏截图。
