# AndroidSmokeTest

PC 端 Android 应用 UI 冒烟测试工作台。桌面端运行于 PC，通过 YAML 定义链路并控制 Android 测试设备；不提供 Android 客户端。

## 项目结构

```text
AndroidSmokeTest/
├── astest/                         # 独立 YAML 冒烟执行器
│   └── src/
│       ├── main.rs                 # CLI 入口：devices/probe/run
│       ├── model.rs                # Script、Step、Control、ProbeFile
│       ├── device.rs               # adb/android CLI 唯一设备操作出口
│       ├── layout.rs               # 页面布局采集与控件匹配
│       ├── engine.rs               # probe/run 执行引擎
│       └── report.rs               # Markdown 报告渲染
├── desktop/
│   ├── dioxus-ui/                  # Dioxus Web/WASM 前端
│   │   ├── src/main.rs
│   │   ├── public/styles.css
│   │   └── target/                 # 构建产物
│   └── src-tauri/                  # Tauri 2 后端与桌面壳
│       ├── src/lib.rs              # 脚本、报告、进程与事件命令
│       ├── src/main.rs             # 桌面入口
│       ├── tauri.conf.json         # 构建钩子、窗口和前端产物
│       └── capabilities/           # Tauri 权限
└── com.chiteng.ctlabel/
    ├── scripts/                    # 冒烟 YAML 链路
    ├── reports/                    # run/probe 报告与截图
    └── output/                     # 历史汇总输出
```

仓库没有根 Cargo manifest。三个 Cargo 工程相互独立，不要直接在仓库根目录运行未指定 manifest 的 cargo build/check/test。

## 工作原理

```text
编写 scripts/*.yaml
        │
        ▼
astest probe
  - 启动或执行链路
  - 用 Android CLI 获取控件布局
  - 保存控件中心坐标到 .probe.yaml
        │
        ▼
astest run
  - 校验设备和前台包名
  - 执行 tap/input/swipe/back/home/wait
  - 检查 FATAL logcat
  - 保存 Markdown 报告和失败截图
        │
        ▼
SmokeDesk
  - 扫描脚本与报告
  - 启动/取消 astest
  - 实时显示 run-event
  - 支持脚本编辑与新建
```

设备控制边界固定为：

```text
Dioxus UI -> Tauri command -> astest -> adb/android CLI -> Android 设备
```

桌面前端和后端不直接发送 adb 命令。

## 冒烟脚本

脚本位于 `<包名>/scripts/`，例如：

```text
com.chiteng.ctlabel/scripts/01_home_tabs.yaml
com.chiteng.ctlabel/scripts/02_home_entries.yaml
com.chiteng.ctlabel/scripts/03_cloud_template_open.yaml
com.chiteng.ctlabel/scripts/04_template_edit.yaml
```

脚本结构：

- `meta.name`：链路名，用于报告文件名。
- `meta.description`：链路目标。
- `meta.package`：被测应用包名。
- `meta.device`：序列号、型号和 Android 版本。
- `steps`：按顺序执行的动作和控件。
- `desc`：每一步的测试意图。

常用 action：

| Action | 用途 |
|---|---|
| `launch` | 启动应用并等待页面稳定 |
| `tap` | 点击指定控件 |
| `input` | 点击输入框并输入文本 |
| `swipe` | 从控件中心滑动到绝对终点 |
| `back` | 按系统返回键 |
| `home` | 回到桌面 |
| `wait` | 固定等待 `milliseconds` 毫秒，默认 300 毫秒 |
| `assert_package` | 校验被测应用仍在前台 |

旧脚本的 `seconds` 字段仍按秒读取。如果同时填写两个字段，以 `milliseconds` 为准。

控件定位优先级（执行时按当前页面实时匹配，设备无关）：

```text
resource-id 精确匹配
→ text/content-desc 精确匹配
→ text/content-desc 包含匹配
→ 脚本手填坐标（仅当上面都匹配不到）
→ probe sidecar 坐标（仅当上面都匹配不到）
```

有 id 的控件每次执行都按当前页面实时取坐标，换设备无需重新 probe。只有既无 id 又无文本的控件（如 Compose 图标按钮）匹配不到时，才降级用坐标。`--resolve` 可强制只用实时匹配，匹配失败直接判失败、不走坐标兜底。

`*.yaml.probe.yaml` 是 probe 自动生成的坐标 sidecar，作为无 id 控件的降级兜底，不要手改主脚本坐标。

**脚本红线**：不得执行快速打印、扫描打印、远程打印或编辑页打印动作。

## astest 命令

环境要求：

- Windows
- Rust 工具链
- adb
- Android CLI

默认 adb 路径可通过 `ADB_PATH` 覆盖；Android CLI 路径可通过 `ANDROID_CLI` 覆盖。

在仓库根目录执行：

```powershell
# 构建执行器
cargo build --release --manifest-path astest/Cargo.toml

# 列出设备
cargo run --release --manifest-path astest/Cargo.toml -- devices

# 探测控件并生成 sidecar
cargo run --release --manifest-path astest/Cargo.toml -- probe com.chiteng.ctlabel/scripts/01_home_tabs.yaml

# 运行（控件默认实时匹配，跨设备通用）
cargo run --release --manifest-path astest/Cargo.toml -- run com.chiteng.ctlabel/scripts/01_home_tabs.yaml

# 强制只用实时匹配，匹配失败即判失败、不降级坐标
cargo run --release --manifest-path astest/Cargo.toml -- run com.chiteng.ctlabel/scripts/01_home_tabs.yaml --resolve
```

也可以运行 `astest/target/release/astest.exe`。

新增或修改链路时应使用：**写 YAML -> probe -> 修正控件 -> run -> 查看报告**。

## SmokeDesk 桌面端

SmokeDesk 由 Dioxus 前端和 Tauri 后端组成：

- 脚本多选、全选、清空和 probe/run 模式切换
- 已选脚本的步骤摘要
- 在线设备和运行状态
- 实时 astest 日志与取消运行
- Markdown 报告列表和应用内查看
- YAML 文本编辑、Ctrl+S 保存、新建脚本
- 深色/浅色主题

首次准备：

```powershell
cargo install dioxus-cli --version 0.7.10 --locked
rustup target add wasm32-unknown-unknown
```

在 `desktop\src-tauri` 目录开发或构建桌面端：

```powershell
cargo tauri dev
cargo tauri build --no-bundle
```

Tauri 配置中的 dev/build hook 会自动构建 Dioxus 前端。

桌面端查找 astest 可执行文件的顺序：

1. `ASTEST_EXE`
2. `$HOME\.astest\astest.exe`
3. `astest/target/release/astest.exe`

## 构建产物

| 产物 | 路径 |
|---|---|
| astest CLI | `astest/target/release/astest.exe` |
| Dioxus 前端 | `desktop/dioxus-ui/target/dx/smoke-desk-ui/release/web/public/` |
| SmokeDesk exe | `desktop/src-tauri/target/release/smoke-desk.exe` |
| 安装包 | `desktop/src-tauri/target/release/bundle/` |

## 验证命令

astest 没有单独自定义测试 target；修改后至少运行对应 Cargo 工程的检查：

```powershell
cargo check --manifest-path astest/Cargo.toml
cargo check --manifest-path desktop/dioxus-ui/Cargo.toml --target wasm32-unknown-unknown
cargo check --manifest-path desktop/src-tauri/Cargo.toml
```

YAML 修改后必须通过 probe/run 验证，并检查 `<包名>/reports/` 中的报告结论。

不要手动维护 `target/` 或 Tauri 自动生成的 `gen/schemas/`。
