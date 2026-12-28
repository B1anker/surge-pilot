# Surge Pilot 开发指南（Agents）

macOS、Rust 2024、GPUI Kit 与本机 Surge CLI 的开发仓库。详细说明见 `README.md` 和 `docs/development.md`。

## 常用命令

```bash
cargo run --locked                                  # 运行应用
cargo run --locked -- --check-live                  # 只读检查线上配置
cargo run --locked -- --hosts                       # 打开 DNS 与 Host 页
cargo test --locked                                 # 临时目录 + 模拟 CLI 回归测试
scripts/screenshot.sh target/board/shot.png         # 后台离屏截图
```

## 后台截图

- 开启 Stage Manager 时，非前台窗口在 WindowServer 里只是缩略图；`screencapture -l <窗口ID>` 只能得到约 250px 宽的模糊图。不要为了清晰截图直接激活用户正在使用的窗口。
- 优先使用 `scripts/screenshot.sh [输出路径] [driver 命令文件]`：它用独立的 `target/driver` 构建目录、debug 构建和 `gpui-kit/driver` feature，通过 `GPUI_KIT_DRIVER=stdin` 让应用自身离屏渲染截图。全程不激活窗口、不移动系统指针、不受 Stage Manager 影响，输出为 Retina 2x PNG。
- 等价手动命令：

  ```bash
  CARGO_TARGET_DIR=target/driver cargo build --locked --features gpui-kit/driver
  printf 'windows\nwait 500\nscreenshot target/board/shot.png\nquit\n' \
    | GPUI_KIT_DRIVER=stdin target/driver/debug/surge-pilot
  ```

- 不要重建/覆盖 `target/debug/surge-pilot`：项目里可能同时有 `cargo run`，会覆盖启用了 driver 的产物；脚本使用 `target/driver` 隔离。也可以用 `GPUI_DRIVER_BIN=<现成driver二进制>` 跳过构建。
- Driver 只在 debug 构建且启用 `gpui-kit/driver` feature 时生效，Release 会忽略。截图不要提交包含私有配置或路径的图片。
- 截图属于 UI 改动交付的一部分：提交 PR 时按仓库规则附上前/后对比截图或视频，并通过 `gh pr create --attach` / `gh pr comment --attach` 附到 PR 本身。

## 自动化测试

- Driver 协议每行一条命令，如 `find label:保存`、`click id:xxx`、`type`、`key`、`wait`、`screenshot`、`record start/stop`、`quit`，成功返回一行 JSON，失败返回 `{"ok":false,"error":...}`。
- 手写控件默认不被测试观察机制记录：给需要 `find`/`click` 的元素加 `.test_support()`（`use gpui_kit::TestSupportExt;`，放在 `.id(...)` 之后、`.track_focus(...)` 之前）。普通构建中它是空操作，不影响 Release。
- 也可以使用 `#[gpui_kit::test]` 在 `cargo test` 中做 headless UI 测试。
- 更多限制与示例见 `docs/development.md`。

## 发布流程

发布走 GitHub Releases + Homebrew tap（`B1anker/homebrew-tap`），仅 Apple Silicon。应用显示的版本取自 `CARGO_PKG_VERSION`，`Cargo.toml` 与 `Cargo.lock` 中 `surge-pilot` 的 `version` 必须同步。

推荐在 Apple Silicon Mac 上先同步版本号并推送到 `main`，再运行一键脚本：

```bash
scripts/release.sh <version> [notes.md]
```

手动等价步骤：

1. 改版本号：在 `main` 上同步更新 `Cargo.toml` 与 `Cargo.lock`，提交并推送（如 `Bump version to v0.2.0`）。
2. 跑回归测试：`cargo test --locked`。
3. 构建 DMG：`scripts/build-dmg.sh`，产物为 `target/dmg/Surge-Pilot-<version>-macos-$(uname -m).dmg`，使用 ad-hoc 签名（`codesign --force --sign -`）。
4. 打标签并推送：`git tag v<version> && git push origin v<version>`。
5. 创建 GitHub Release，标题格式 `Surge Pilot v<version>`，附上 DMG 和英文发布说明：

   ```bash
   gh release create v<version> target/dmg/Surge-Pilot-<version>-macos-arm64.dmg \
     --title "Surge Pilot v<version>" --notes-file <notes.md>
   ```

6. 更新 tap：在 `B1anker/homebrew-tap` 的 `Casks/surge-pilot.rb` 中把 `version` 改为新版本，`sha256` 改为 `shasum -a 256` 算出的 DMG 摘要（URL 用 `v#{version}` 自动拼接，无需修改），提交并推送。
7. 本机升级并核对：`git -C "$(brew --repo b1anker/tap)" pull --ff-only && brew upgrade --cask b1anker/tap/surge-pilot`，确认 `/Applications/Surge Pilot.app/Contents/Info.plist` 的 `CFBundleShortVersionString` 与新版本一致。应用未签名，首次打开被 Gatekeeper 拦截时到「系统设置 → 隐私与安全性」点「仍要打开」。

## 避坑约定

- **提 PR 前必须先过 `cargo test --locked`**：禁止未编译/未测就提 PR 或让用户拉取验证。在远程 Linux 环境链接失败时，先安装 `libxkbcommon-dev libxkbcommon-x11-dev`。仓库 `.github/workflows/ci.yml` 会在 macOS runner 上自动校验 PR。
- **避免在持有 `.lock` 时派生子进程**：目录/文件复制优先使用纯 Rust（如 `std::fs::copy`），不要在持有文件锁时调用 `Command::new("cp")`，以免触发 macOS 并发测试 `flock` 竞态及 BSD/GNU 参数差异。
- **命令必须自包含**：给用户本机终端执行的命令避免多行 `cat <<'EOF'` heredoc 和跨行临时环境变量（如先设 `$TAP_DIR` 再引用）；优先用 `--notes "..."` 或脚本文件。
- **不要用 `brew untap` 刷新 tap**：`brew untap` 会连带卸载已安装的 `Surge Pilot.app`。刷新 tap 请用 `git -C "$(brew --repo b1anker/tap)" pull --ff-only`，未生效时改用 `brew reinstall --cask b1anker/tap/surge-pilot`。
- **Token 权限边界**：远程环境若无 `B1anker/homebrew-tap` 写权限（HTTP 403），由本机完成 tap 更新。

## 提交约定

- 保持提交干净，尽量 rebase 压缩提交。
- 提交和 PR 文案不要包含 AI 归属信息（co-author、Made-with、Generated-by、session 链接等）。
- UI 改动附上前后对比截图或视频，并附加到 PR 本身。
