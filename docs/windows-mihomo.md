# Windows 与 mihomo（FlClash）使用指南

Surge Pilot 在 Windows（及 Linux）下默认启用 **mihomo 后端**，通过标准 **mihomo External Controller HTTP API** + 本地 **YAML 配置文件目录** 工作，兼容 **FlClash**、**Clash Verge Rev** 以及独立运行的 **mihomo** 内核。

macOS 上默认继续使用本机 `surge-cli`；如需在 macOS 上测试或切换 mihomo 后端，可设置环境变量 `SURGE_PILOT_BACKEND=mihomo`。

---

## 0. 下载、解压、运行与自动更新（Windows）

从 GitHub Releases 下载 `Surge-Pilot-<版本>-windows-x86_64.zip` 后解压，压缩包内包含：

| 文件 | 作用 |
| --- | --- |
| `surge-pilot.exe` | 主程序（已内嵌图标）。**直接双击即可运行**，无需安装，**不会弹出黑色命令行窗口**，也不需要先打开 PowerShell / CMD |
| `Install.cmd`（可选） | 双击即可一键安装到 `%LOCALAPPDATA%\Programs\Surge Pilot`，创建「桌面」和「开始菜单」快捷方式（无需管理员权限），装完自动启动 |
| `README-Windows.md` | 本文档 |
| `AppIcon.ico` | 备用图标文件（exe 内已内嵌，快捷方式直接使用 exe 内图标） |

### 运行方式三选一
1. **绿色直接运行**：把解压后的文件夹放在任意位置，双击 `surge-pilot.exe`。`AppIcon.ico` 与 `Install.cmd` 不删也不影响运行。
2. **双击 `Install.cmd` 安装**：适合解压出来想一劳永逸的用户。脚本把 exe 复制到 `%LOCALAPPDATA%\Programs\Surge Pilot`、生成桌面和开始菜单快捷方式并启动安装版。
3. **应用内安装（可自选盘符/目录）**：打开 Surge Pilot → 点击**左上角 `Surge Pilot` 旁边的版本号**（如 `v0.3.4`），或菜单「检查更新与安装…」→ 在「安装位置」卡片里：
   - 默认路径为 `%LOCALAPPDATA%\Programs\Surge Pilot`（C 盘当前用户目录，**免管理员权限**）。可直接改输入框，或点 **「浏览」** 选其他目录（如 `D:\surge-pilot`、`D:\Apps\Surge Pilot`），点「默认」恢复默认路径；
   - 点 **「安装到此目录」**：复制程序到所选目录、桌面和开始菜单快捷方式改指向新位置，并自动从新目录启动、关闭旧窗口（旧目录里多余的旧 exe 可自行删除）。若当前已在该目录运行，按钮变为 **「创建快捷方式」**，只刷新快捷方式。

> 首次运行未签名的 exe 若出现 Windows SmartScreen 提示，点「更多信息」→「仍要运行」即可。应用只依赖系统自带 DLL（无需安装 VC++ 运行库或 WebView2）。

### 自动更新
- 应用启动时会在后台自动检查 GitHub Releases（每 12 小时最多一次），发现新版本时左下角版本号会变成蓝色 `vX.Y.Z 可更新` 并带圆点提示。
- 点击左上角版本号，或顶部应用菜单的「检查更新与安装…」，在「版本更新」卡片里点「检查更新」→「下载更新」→「重启更新到 vX.Y.Z」。
- 下载使用 HTTPS，并校验文件大小与 GitHub 返回的 **SHA-256 摘要**，校验不一致会直接丢弃，不会替换程序。
- 重启更新只替换 Surge Pilot 界面程序，**不会停止正在运行的独立 mihomo 内核，也不会中断代理或 TUN 网络**。
- macOS 版本继续使用 Homebrew 更新，不受此功能影响。

### 可选的命令行参数（普通使用完全不需要终端）
- `--convert-surge <surge.conf 或 export.zip> [output.yaml]`：转换 Surge 配置为 mihomo YAML
- `--check-live`：只读检查 mihomo API 与配置状态
- `--self-update-check` / `--self-update-stage <dir>`：检查更新 / 仅下载并校验暂存更新包（不替换程序）

## 1. 一键把现有 Surge 配置转换为 Windows mihomo 配置

如果你已有 macOS 的 `surge.conf`（例如从 Surge Pilot 的「最终配置」导出），可直接转换：

```powershell
surge-pilot.exe --convert-surge surge.conf "$env:APPDATA\Surge Pilot\mihomo\config.yaml"
```

转换器会自动处理：
- `[General]`：端口、LAN 访问、TUN 排除网段（`tun-excluded-routes` → `tun.route-exclude-address`）、Tailscale `always-real-ip` → `dns.fake-ip-filter`、`sniffer`（替代 `extended-matching`）
- `[Proxy]` 与 `[Proxy Group]`：手动节点、`#!include` 订阅链接（`target=surge` 自动改写为 `target=clash`）、`policy-path` 独立隔离为单独的 `proxy-provider`、DoH 规则绑定到 `dns.nameserver` 的 `#DNS Relay`
- `[Rule]`：`RULE-SET,LAN,DIRECT` → `GEOSITE/GEOIP,private`、`DEST-PORT` → `DST-PORT`、`FINAL` → `MATCH`，并将常见 macOS App 规则自动映射为 Windows `.exe` 进程规则
- `[Host]`：`server:<IP>` 全部无损转为 `dns.nameserver-policy`（保留中文分组注释），固定 IP 转为 `hosts:`

---

## 2. 配置文件与 External Controller 对接

### 默认配置路径
应用按以下顺序自动寻找 `config.yaml`（或 `config.yml`）：
1. 环境变量 `MIHOMO_CONFIG_DIR` / `MIHOMO_CONFIG_FILE`
2. `%APPDATA%\Surge Pilot\mihomo-settings.json` 中指定的 `config_dir` / `config_file`
3. 自动扫描 `%APPDATA%\Surge Pilot\mihomo`、`%APPDATA%\com.follow.clash`、`%APPDATA%\FlClash`、`%APPDATA%\io.github.clash-verge-rev.clash-verge-rev`、`%APPDATA%\mihomo`

### 配合 FlClash / mihomo 开启 External Controller
确保你的 `config.yaml` 中包含（或在 FlClash 中开启外部控制）：

```yaml
external-controller: 127.0.0.1:9090
secret: ''
```

Surge Pilot 会自动从 `config.yaml` 读取 `external-controller` 与 `secret`。如需自定义，可在 `%APPDATA%\Surge Pilot\mihomo-settings.json` 中配置：

```json
{
  "api_url": "http://127.0.0.1:9090",
  "secret": "",
  "config_dir": "C:\\Users\\<你的用户名>\\AppData\\Roaming\\Surge Pilot\\mihomo",
  "config_file": "config.yaml"
}
```

也支持通过环境变量临时覆盖：`MIHOMO_API_URL`、`MIHOMO_SECRET`、`MIHOMO_CONFIG_DIR`、`MIHOMO_CONFIG_FILE`。

### 只读检查模式
```powershell
surge-pilot.exe --check-live
```
当 `config.yaml` 存在且 External Controller 可连通时进入正式模式（改动立即备份并经 `PUT /configs?force=true` 热重载，失败自动回滚）；若仅存在本地 YAML 而 API 未启动，则自动进入草稿模式，仍可浏览与编辑规则。

---

## 3. 8 个视图在 Windows + mihomo 下的能力映射

| 视图 | mihomo / Windows 实现 |
| :--- | :--- |
| **分流规则** | 无损编辑 `config.yaml` 的 `rules:` 段（保留所有注释、顺序和禁用规则 `# surge-pilot-disabled:`），自动识别 `Cursor.exe` 等 Windows 进程规则；保存前自动备份到 `%APPDATA%\Surge Pilot\backups\Rules_*` 并热重载 |
| **实时流量** | 轮询 `GET /connections` 实时聚合进程、域名、策略组流量与当前会话小时分布；支持点击域名或进程名一键复制（或复制图标） |
| **DNS 与 Host** | 无损编辑 `dns.nameserver-policy:`（指定 DNS）与 `hosts:`（固定 IP），保护 Tailscale `*.ts.net`；内置纯 Rust UDP DNS + DoH 探测及 `GET /dns/query` 查询 |
| **策略组** | 通过 `GET /proxies` 实时读取策略组与当前选中节点，通过 `GET /group/{name}/delay` 测速 |
| **诊断** | 结合 `GET /rules`、本地缓存 `rule-providers` 与 `/proxies` 解析链路，给出完整规则命中与落点节点 |
| **订阅与外部资源** | 读取并更新 `proxy-providers` 与 `rule-providers`（`PUT /providers/...`），支持备份后安全替换订阅 URL |
| **变更与备份** | 完整快照、文件 diff、预览、带 `PreRestore` 保护的一键还原与自动回滚 |
| **最终配置** | 展示完整 mihomo YAML，默认对 `secret`、`password`、`uuid` 及订阅链接参数打码 |

---

## 4. Windows 快捷键

- `Ctrl+K` / `Ctrl+F`：聚焦搜索
- `Ctrl+N`：新建规则 / Host
- `Ctrl+S`：应用变更
- `Ctrl+Z`：撤销
- `Ctrl+I`：展开/收起右侧检视面板
- `Ctrl+Shift+L`：切换明暗主题
- `Ctrl+1` ~ `Ctrl+8`：切换 8 个主视图
- `Ctrl+W` / `Ctrl+Q` / `Alt+F4`：关闭窗口 / 退出

---

## 5. 独立 mihomo 托管（免装 FlClash / 内核自动获取 / 开机自启）

Surge Pilot 可以在不依赖 FlClash、Clash Verge 的情况下独立托管一份 mihomo 内核（默认配置目录 `%APPDATA%\Surge Pilot\mihomo`）。打开顶栏的 **「mihomo 内核」** 面板即可看到以下能力：

1. **内核自动查找与下载**：
   - 依次查找：手动指定的 `core_path` → 配置目录下的 `core\mihomo.exe` → 本程序同目录（或 `core/`）下的 `mihomo.exe` → 系统 `PATH` / winget 安装路径。
   - 如果机器上完全没有 mihomo，点击 **「下载内核」**，或在 **「启动 / 重启独立内核」** 时检测到缺少内核，会自动从 `MetaCubeX/mihomo` GitHub 官方 Release 获取最新 Windows amd64（优先 `compatible` 通用指令集版本）压缩包并解压到 `<配置目录>\core\mihomo.exe`。发布包本身不捆绑第三方内核二进制。
2. **开机自启（含 TUN）开关**：
   - 打开面板内的 **「开机自启 mihomo（含 TUN，最高权限免 UAC）」**，程序会按本机**当前实际**的内核路径、配置目录和当前登录用户动态生成隐藏启动脚本（`run-mihomo-tun.cmd` 与 `run-mihomo-tun-hidden.vbs`），并在 Windows **任务计划程序**中注册 `SurgePilot-Mihomo-TUN` 计划任务（登录触发、最高权限运行、无运行时长上限、失败自动重试）。
   - 首次开启/关闭时会通过 PowerShell `-EncodedCommand` 请求一次管理员授权（UAC）；之后每次开机自动以管理员权限静默启动 mihomo，不再弹 UAC，也不需要先打开 Surge Pilot。
   - 开启时若配置里 `tun.enable` 为 `false`，会自动改写为 `true`（原配置备份为 `config.yaml.before-autostart.bak`）。再次点击开关即可注销该计划任务。
3. **界面与内核完全独立运行**：
   - 关闭或退出 Surge Pilot 窗口**不会**停止 mihomo，系统代理 / TUN 分流照常工作。
   - 只有主动点击 **「停止托管内核」**（或「重启」）才会结束对应内核进程；若内核以管理员权限运行（例如 TUN 模式），停止时同样会请求一次管理员提权。反之如果内核不是由 Surge Pilot 托管启动的，只有点了这些托管按钮才会影响它。
4. **界面图标与版本信息**：
   - Windows 可执行文件内嵌多尺寸 `AppIcon.ico`（ID = 1）与版本信息，任务栏、标题栏、Alt+Tab、文件资源管理器属性页均显示 Surge Pilot 图标与产品名。
