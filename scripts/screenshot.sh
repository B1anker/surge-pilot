#!/usr/bin/env bash
set -euo pipefail

# 在后台用 GPUI Kit driver 离屏截图，不激活应用、不移动指针。
#
# 用法：
#   scripts/screenshot.sh [输出路径] [driver 命令文件]
#
# 示例：
#   scripts/screenshot.sh target/board/surge-pilot.png
#   scripts/screenshot.sh target/board/final-config.png commands.txt
#
# 第二个参数是可选文件，每行一条 driver 命令（如 click id:...），会在截图前执行。
# 使用独立的 CARGO_TARGET_DIR，避免与同时进行的 cargo run 互相覆盖产物。

cd "$(dirname "$0")/.."

out="${1:-target/board/surge-pilot.png}"
extra="${2:-}"
target_dir="${GPUI_DRIVER_TARGET_DIR:-target/driver}"
bin="${GPUI_DRIVER_BIN:-}"

if [[ -z "$bin" ]]; then
  bin="$target_dir/debug/surge-pilot"
  CARGO_TARGET_DIR="$target_dir" cargo build --locked --features gpui-kit/driver >/dev/null
fi
mkdir -p "$(dirname "$out")"

{
  echo "windows"
  echo "wait 500"
  if [[ -n "$extra" ]]; then
    cat "$extra"
    echo
  fi
  echo "screenshot $out"
  echo "quit"
} | GPUI_KIT_DRIVER=stdin "$bin"
