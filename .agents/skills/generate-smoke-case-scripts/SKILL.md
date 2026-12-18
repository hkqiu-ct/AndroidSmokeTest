---
name: generate-smoke-case-scripts
description: 根据用户的中文描述或修改后的用例表，为 AndroidSmokeTest 生成、更新、分类管理冒烟 YAML 用例脚本，并执行 probe/run 验证、同步用例列表。Use when the user asks 根据用户描述生成用例脚本、新增用例、补充用例、更新用例脚本、维护用例列表、分类管理脚本、probe/run 验证，或修改用例表后要求同步脚本。
---

# 根据用户描述生成用例脚本

## 适用场景

- 用户用自然语言描述一条测试链路（进入页面、点击控件、期望结果），要求新增用例脚本。
- 用户修改了包目录下的用例列表（Markdown 表格），要求按表格新增或更新脚本。
- 用户要求补充、整理、分类管理 `scripts/` 下的 YAML 脚本。
- 用户要求对已有脚本执行 `probe` 或 `run` 并核对结果。

## 关键路径（以 AndroidSmokeTest 仓库为例）

- 仓库根目录：`D:/AndroidSmokeTest`（不同机器按实际路径调整，从 `AGENTS.md` 与 `README.md` 确认）。
- 被测包目录：`<包名>/`，例如 `com.chiteng.ctlabel/`。
- 脚本目录：`<包名>/scripts/`，**扁平存放**，桌面端 `list_scripts` 只扫描该目录下一层的 `.yaml`，不支持子目录分类。
- 用例列表：`<包名>/用例列表.md`，与 `scripts/` 同级；每个包名尽量只保留一个列表文件，允许按模块拆成多个表格。
- 报告目录：`<包名>/reports/`（`probe_*.md`、`run_*.md`、失败截图）。
- 执行器：`astest/target/release/astest.exe`，不存在时在仓库根执行 `cargo build --release --manifest-path astest/Cargo.toml`。
- 被测应用源码（用于查 resource-id 与文案）：例如 `D:/clabel/app/src/main/`，只查 `java/`、`res/layout/`、`res/values-zh/strings.xml`，**不要 grep `build/` 目录**（输出巨大且卡死）。
- 设备工具：`ADB_PATH` 默认 `C:/Users/Administrator/AppData/Local/Android/Sdk/platform-tools/adb.exe`，`ANDROID_CLI` 默认 `C:/Program Files/Google.AndroidCLI_Microsoft.Winget.Source_8wekyb3d8bbwe/android.exe`。

## 必须先读

1. 全局 `C:/Users/Administrator/.agents/AGENTS.md`。
2. 仓库根目录 `AGENTS.md`、`README.md`。
3. 已有脚本 2-3 个，保持注释、字段、缩进风格一致。
4. `<包名>/用例列表.md`（如存在）。

## 用例列表格式

表头固定为：

```markdown
| 模块 | 前置条件 | 操作步骤 | 期望结果 | 对应脚本（超链接） |
|---|---|---|---|---|
```

- 列表不记录运行结果；运行结果由 `reports/` 下的 `probe_*.md`、`run_*.md` 与失败截图承载。
- 一个包名一个列表文件，按模块分成多个表格（每个表格重复表头）。
- 对应脚本列使用相对链接，例如 `[06_home_more.yaml](scripts/06_home_more.yaml)`；脚本尚未创建时留空或写 `待生成`。
- 用户可能直接在表格里改“操作步骤/期望结果”来驱动脚本更新。处理前先对比脚本当前内容与表格描述，判断是新增还是更新。

## 分类与命名约定

脚本平铺在 `scripts/`，用两位编号区间分类，文件名 `<编号>_<英文短名>.yaml`，文件头注释写“分类：xx-xx 模块名”：

| 编号区间 | 模块 |
|---|---|
| 01-09 | 启动与引导 |
| 10-19 | 首页与模板中心 |
| 20-29 | 标签编辑 |
| 30-39 | 应用页 |
| 40-49 | 我的与设置 |
| 50-59 | 设备与打印机 |
| 60-69 | 企业/团队 |
| 70-79 | AI 助手 |
| 80-89 | 账号与安全 |
| 90-99 | 消息与 WebView |

`meta.name` 全局唯一，使用英文下划线短名；`meta.description` 用一句中文写清链路目标。

## 脚本规范

- `meta` 必填 `name`、`description`、`package`、`device`；`device` 抄当前脚本里的 `serial`、`model`、`android_version`（run 前校验）。
- 支持的 action：`launch`、`tap`、`input`、`swipe`、`back`、`home`、`wait`、`assert_package`。不支持的字段会被静默忽略，不要发明新字段。
- `wait` 步骤默认等待 300ms：统一写 `milliseconds: 300`（或省略该字段让引擎取默认值 300ms）。除连接打印机、等待蓝牙搜索、固件升级等确实需要长等待的链路外，不要写更长的等待时间；确需延长时在 `desc` 中说明原因。
- 控件优先写 `id`（resource-id 精确匹配），再写 `content`（text / content-desc 兜底）。注意匹配规则是“id 精确优先，命中第一个即返回”，同一 id 出现在多行时不要写 id，改用唯一文本的 `content` 定位行。
- run 执行时按当前页面实时匹配控件（id > content，设备无关），有 id 的控件换设备无需重新 probe；只有既无 id 又无文本的控件（Compose 图标按钮等）匹配不到时才降级用坐标。
- 每个步骤写 `desc` 说明意图；中文注释，术语保留英文。
- 坐标只由 `astest probe` 生成到同名 `.yaml.probe.yaml` sidecar，作为无 id 控件的降级兜底，**不要手填 `coords`，不要手改 sidecar**。
- 脚本开头统一 `launch` + 点击 `bar_item_home`（`launch` 只恢复上次停留页面，不保证在首页）。
- 脚本结尾统一 `assert_package`；`assert_package` 只校验包名，若期望“返回首页”，需再点一个首页控件（如 `bar_item_home`）验证页面确实回到首页。
- 涉及云空间/云模板/我的模板/反馈/设置等需登录态的脚本，在注释与用例表“前置条件”中注明“已登录”。
- 红线：**不执行任何实际打印动作**。允许进入打印相关页面、查看设置与列表，但不要点击会真正下发打印任务的按钮（如编辑页 `editing_dashboard_print`、价签打印 `tv_price_print`、快速打印列表的打印按钮等）。
- 测试数据：涉及新建文件夹/模板的链路使用带 `smoke` 前缀的测试名，并在同链路内删除；不要修改或删除用户已有模板、订单、账号资料，不要退出登录，不要清空应用数据。

## 工作流

1. **拆解需求**：把用户描述拆成“前置条件 + 操作步骤 + 期望结果”，映射到模块区间与文件名。需要新增目录项时先确认 `scripts/` 现有编号，避免重名。
2. **查控件**：在应用源码里按文案或功能类名查 id：
   - `grep -rn "文案" app/src/main/res/values-zh/strings.xml` 找 string key；
   - `grep -rn "key" app/src/main/res/layout app/src/main/java` 找布局 id 与点击逻辑；
   - 只查 `src/main`，不查 `build/`。
3. **写 YAML**：按规范写脚本；大链路拆成多个中小脚本（每步失败 probe 会中断，脚本越大越难排错）。
4. **probe**：
   ```bash
   timeout 240 ./astest/target/release/astest.exe probe <包名>/scripts/<脚本>.yaml > out/<脚本>.log 2>&1
   ```
   - 退出码 0 且输出“失败 0 步”才算通过；sidecar 自动生成。
   - 失败时看日志里的“未找到控件 ... 当前页面候选（前 25 个）”，据此修正 `id/content`，或改用文本匹配、调整等待时间。
   - 候选列表只打印前 25 个；若全是 `com.samsung.android.honeyboard` 键盘节点，先按 `back` 收起键盘再操作底部控件。
5. **run**：
   ```bash
   timeout 240 ./astest/target/release/astest.exe run <包名>/scripts/<脚本>.yaml > out/<脚本>.log 2>&1
   ```
   - run 默认按当前页面实时匹配控件，跨设备通用；只有无 id 无文本的控件才依赖 sidecar 坐标，这类控件改动后需重新 probe。
   - 查看 `<包名>/reports/run_*.md` 结论与失败截图，确认“失败 0 步”。
6. **同步用例列表**：补齐/更新“对应脚本（超链接）”；如操作步骤、期望结果有变化则同步修改表格。运行结果不写入表格，保留在 `reports/` 的 probe/run 报告中。
7. **清理**：删除临时探测脚本、临时日志（`out/` 已被 gitignore）与临时诊断报告；保留正式 `probe_*`/`run_*` 报告。

## 常见坑与处理

- **设备被占用/页面乱跳**：探测前用只读命令确认前台页面 `adb -s <serial> shell dumpsys activity activities | grep topResumedActivity`；若应用不在前台或被切到其它应用/系统弹窗，先用 `launch` 回到应用。脚本统一以 `launch` + `bar_item_home` 开头以容忍上次停留页面。
- **android-cli 偶发卡死**：命令统一加 `timeout`；超时后检查并结束残留 `android-cli.exe`（`tasklist | grep android-cli`，再 `taskkill //PID <pid> //F`），然后重试。
- **模板中心返回**：`LabelsActivity` 的系统返回键偶尔被拦截，退出模板中心优先点 `id: com.chiteng.ctlabel:id/back`。
- **入口页返回**：打印/场景类入口页（PDF打印、照片打印、价签打印、快速打印、扫描打印、远程打印、双色打印等）进入后按默认 300ms 等待再点页面自己的 `iv_back`；系统返回键在页面加载期间可能被吞掉，优先使用页面返回按钮。若确认因加载慢导致返回失效，再单独延长该处等待并在 `desc` 说明。
- **首次进入指引弹窗**：如扫描打印首次进入有“使用指引”弹窗（`tv_know`/`tv_no_prompt_again`），先关闭弹窗再操作；若只出现一次，可在设备上点“不再提示”后脚本不再包含该步骤，或把处理写进脚本并注明首次前置。
- **输入类弹窗**：CircleDialog 类弹窗输入框为 `android:id/input`，确定按钮为 `android:id/button3`，取消为 `android:id/button1`；`input` 后会弹出输入法，点击底部按钮前可能需要 `back` 收起键盘，但 `back` 也可能关闭整个输入组，需按日志候选确认。
- **编辑页保存**：点 `editing_dashboard_save` 先弹出“标签名称”输入弹窗（`android:id/input` + `android:id/button3`），确认后才进入保存路径页（`tv_create_fold`、`tv_confirm`）。
- **编辑页属性面板**：添加元素后组件面板被属性面板替换，需再点 `editing_component` 才能继续添加；文本对齐控件在“对齐/间距”子标签 `editing_dashboard_style_tab_space` 下；数据源标签为 `editing_dashboard_data_tab_fixed/_serial/_date/_excel`。
- **返回验证**：`assert_package` 只校验前台包名，不能证明回到首页；需要校验页面时在末尾点击首页控件（如 `bar_item_home`）或页面特征控件。
- **登录态与数据重置**：若设备上应用被重装或退出登录，依赖登录态的脚本会失败；先确认登录状态与我的模板数据，再探测。不要自行退出登录或清空应用数据。

## 参考文件

- `references/script_template.yaml`：脚本模板。
- `references/case_list_template.md`：用例列表模板。
