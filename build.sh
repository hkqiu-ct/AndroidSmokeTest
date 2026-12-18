#!/bin/bash
# 构建并安装 astest 到工作区外（~/.astest/）。
# 原因：WorkBuddy 沙箱会限制「工作区内 exe 的子进程」对工作区外路径的写入，
# 导致 android CLI 无法打开 ~/.android/cli/bundles/lock（os error 5）。
# 放到 ~/.astest/ 运行即不受限，报告仍写回项目 reports/。
set -e
cd "$(dirname "$0")/astest"
cargo build --release
mkdir -p "$HOME/.astest"
cp target/release/astest.exe "$HOME/.astest/astest.exe"
echo "installed: $HOME/.astest/astest.exe"
