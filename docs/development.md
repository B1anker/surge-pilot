# 开发：后台截图与自动化测试

## 避免直接用 `screencapture`

开启 Stage Manager 时，非前台应用的窗口会以缩略图形式存在。此时 `screencapture -l <窗口ID>` 只能拿到约 250px 宽的模糊图；要拿到清晰图只能短暂激活窗口，会切换用户前台。

## 推荐：GPUI Kit driver 离屏渲染

项目依赖的 `gpui-kit` 自带 driver：debug 构建启用 `driver` feature 后，设置 `GPUI_KIT_DRIVER=stdin`，应用会在后台启动窗口（macOS 上设为 `NSApplicationActivationPolicyProhibited`），由应用自身的离屏 Metal 渲染器输出截图，全程不激活窗口、不移动系统指针、不受 Stage Manager 影响。

最简单的方式是使用脚本：

```bash
scripts/screenshot.sh target/board/surge-pilot.png
```

脚本会：

- 使用独立的 `CARGO_TARGET_DIR=target/driver` 构建，避免和并发运行的 `cargo run` 覆盖 `target/debug` 产物；
- 以 `GPUI_KIT_DRIVER=stdin` 启动应用；
- 等待后执行 `screenshot`，然后退出。

也可以直接运行：

```bash
CARGO_TARGET_DIR=target/driver cargo build --locked --features gpui-kit/driver

printf 'windows\nwait 500\nscreenshot target/board/shot.png\nquit\n' \
  | GPUI_KIT_DRIVER=stdin target/driver/debug/surge-pilot
```

输出为 Retina 2x 分辨率（例如 1140×761 窗口得到 2280×1522 PNG）。

## Driver 协议与交互自动化

每行一条命令，成功返回一行 JSON，失败返回 `{"ok":false,"error":...}`。常用命令：

- `windows`：列出窗口与尺寸
- `find <selector>`：查找元素，如 `label:保存`、`role:button`、`id:xxx`
- `click` / `drag` / `scroll` / `key` / `type` / `wait`
- `screenshot <path.png>`：保存完整分辨率 PNG
- `record start/stop`：录屏（需要环境中的 ffmpeg）
- `quit`：退出

脚本文件可作为第二个参数传给 `scripts/screenshot.sh`，在截图前执行点击、输入等步骤。

### 手写控件的限制

GPUI 的测试观察默认只记录自带测试支持的组件（例如 `gpui-kit`/`gpui-base` 的组件），手写的 `div().id("nav-...")` 默认无法被 driver 的 `find` 定位。需要交互自动化时，引入 `use gpui_kit::TestSupportExt;` 并给目标元素加上 `.test_support()`（在 `.id(...)` 之后、`.track_focus(...)` 之前），之后才能用 `click id:...` 或 `find id:...` 操作。`.test_support()` 在未启用 `test-support` 的普通构建里是空操作，不影响发布版本。

也可以使用 `#[gpui_kit::test]` 在 `cargo test` 中运行 headless UI 测试。

## 注意

- Driver 只在 **debug 构建** 且启用 `gpui-kit/driver` feature 时生效；Release 构建会忽略请求。
- 不要在未启用 driver 的二进制上使用 `GPUI_KIT_DRIVER`。
- 截图仅用于开发调试，不要提交包含私有配置或路径的截图。
