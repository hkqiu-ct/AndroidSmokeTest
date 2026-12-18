# AGENTS.md

## 项目定位

PC 端 Android 应用 UI 冒烟测试工作台，不提供 Android 客户端；仓库由以下主线组成：

- `astest/`：独立 Rust CLI/YAML 链路执行器，负责所有 adb 和 Android CLI 设备操作。
- `desktop/dioxus-ui/`：Dioxus 0.7.10 Web/WASM 前端，展示脚本、日志、报告和编辑器。
- `desktop/src-tauri/`：Tauri 2 桌面后端，扫描脚本和报告、启动/取消 astest、保存脚本，并通过 `run-event` 推送状态。
- `com.chiteng.ctlabel/`：被测应用的 YAML 链路、probe 结果、报告和历史输出。

仓库没有根 Cargo manifest；`astest/`、`desktop/dioxus-ui/` 和 `desktop/src-tauri/` 是三个独立 Cargo 工程。不要从仓库根目录运行不带 `--manifest-path` 的 Cargo 命令。

**设备控制红线**：只有 `astest/src/device.rs` 可以发出设备控制命令。Tauri backend、Dioxus UI 和任何外部工具不得绕过 astest 直接执行 adb 控制动作。

**脚本红线**：冒烟 YAML 不得执行快速打印、扫描打印、远程打印或编辑页打印入口；编辑页不要点 `editing_dashboard_print`。

## 架构与数据流

```text
com.<app>/scripts/*.yaml
  -> astest probe -> <script>.yaml.probe.yaml
  -> astest run -> com.<app>/reports/run_*.md + 失败截图

desktop/dioxus-ui
  -> Tauri invoke / run-event
  -> desktop/src-tauri
  -> astest 可执行文件
```

- `astest/src/model.rs` 定义脚本、控件、设备和 sidecar 数据。
- `astest/src/layout.rs` 调用 Android CLI 采集视图树并按 `id -> content` 精确/包含匹配。
- `astest/src/engine.rs` 实现 probe、run、页面稳定等待、崩溃检查和报告收尾。
- `astest/src/device.rs` 是全部 adb/android CLI 调用的唯一出口。
- `desktop/src-tauri/src/lib.rs` 扫描脚本/报告、启动子进程、取消进程树和保留现有 Tauri command 契约。
- `desktop/dioxus-ui/src/main.rs` 管理前端状态、脚本编辑、报告展示、进度与运行事件。
- `desktop/src-tauri/tauri.conf.json` 是桌面配置，`desktop/src-tauri/capabilities/` 定义权限。

## 常用命令

在仓库根目录执行：

```powershell
# 构建/运行 astest
cargo build --release --manifest-path astest/Cargo.toml
cargo run --release --manifest-path astest/Cargo.toml -- devices
cargo run --release --manifest-path astest/Cargo.toml -- probe com.chiteng.ctlabel/scripts/01_home_tabs.yaml
cargo run --release --manifest-path astest/Cargo.toml -- run com.chiteng.ctlabel/scripts/01_home_tabs.yaml
cargo run --release --manifest-path astest/Cargo.toml -- run com.chiteng.ctlabel/scripts/01_home_tabs.yaml --resolve

# Rust 编译检查
cargo check --manifest-path astest/Cargo.toml
cargo check --manifest-path desktop/dioxus-ui/Cargo.toml --target wasm32-unknown-unknown
cargo check --manifest-path desktop/src-tauri/Cargo.toml

# 桌面端开发/构建（在 desktop\src-tauri 目录执行）
cargo tauri dev
cargo tauri build --no-bundle
```

首次构建 Dioxus 前端：

```powershell
cargo install dioxus-cli --version 0.7.10 --locked
rustup target add wasm32-unknown-unknown
```

Tauri dev/build 会通过 `tauri.conf.json` 中的 hook 自动调用 Dioxus。构建产物位于：

- `astest/target/release/astest.exe`
- `desktop/dioxus-ui/target/dx/smoke-desk-ui/release/web/public/`
- `desktop/src-tauri/target/release/smoke-desk.exe`

桌面端查找 astest 的顺序为 `ASTEST_EXE`、`$HOME\.astest\astest.exe`、项目内 release 可执行文件。

## 脚本与报告约定

- 一个完整链路使用一个 `<包名>/scripts/*.yaml` 文件，步骤按执行顺序排列。
- 每个步骤写 `desc`，说明该步骤的测试意图。
- `meta.package` 必须与被测应用包名一致；`meta.device` 记录目标设备并在执行前校验。
- 控件优先写稳定的 resource-id，再提供 `content` 兜底。
- 坐标由 probe 采集，不手填到主脚本；`*.yaml.probe.yaml` 是自动生成的 sidecar，不手改。
- probe 未匹配控件时读取候选控件列表并修正脚本的 `id/content`。
- run 默认按当前页面实时匹配控件（id 优先，设备无关）；匹配不到才降级用脚本手填坐标或 sidecar 坐标。`--resolve` 强制只用实时匹配，匹配失败即判失败、不降级坐标。
- 失败截图和报告写入脚本所在应用目录下的 `reports/`。
- 新建链路流程：写 YAML -> probe -> 修正控件 -> run -> 查看报告。

主脚本支持的现有 action：

`launch`、`tap`、`input`、`swipe`、`back`、`home`、`wait`、`assert_package`。

不要在脚本模型中新增或修改已公开字段而不同步更新：

- Tauri 的脚本摘要模型和 camelCase 序列化。
- Dioxus 的 `ScriptInfo`、`StepInfo` 和反序列化结构。
- probe/run 的 `serde` 模型。
- README 中的使用说明。

## 改动与验证范围

- 修改 astest Rust：运行对应 manifest 的 `cargo check`。
- 修改 Dioxus UI：运行 WASM target 的 `cargo check`，并完成 Tauri 集成构建。
- 修改 Tauri Rust：运行 `cargo check --manifest-path desktop/src-tauri/Cargo.toml` 和桌面构建。
- 修改 YAML：先 probe，再 run；至少核对报告结论和截图。
- 不要提交 `target/`、Tauri 自动生成的 `gen/schemas/` 等构建产物。
- 不要覆盖无关工作区变更，不要回滚脚本重命名、报告、sidecar 或用户修改。

## 已知环境注意事项

`ADB_PATH` 和 `ANDROID_CLI` 可覆盖设备工具路径。

Low 完整性沙箱可能导致 WebView2 或子进程的工作区外写入失败。若出现 `0x800700AA`、`os error 5` 或完整性标签问题：

- 检查 `desktop/src-tauri/target` 与 `astest/target` 的 Mandatory Label。
- 在普通权限 PowerShell 中运行。
- 必要时设置目标目录或 exe 的 Medium 完整性标签，不要误判为缺少 WebView2。
