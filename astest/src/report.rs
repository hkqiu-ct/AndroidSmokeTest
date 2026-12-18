//! Markdown 报告生成。

use crate::engine::{Status, StepResult};
use crate::model::Script;
use std::collections::BTreeMap;

/// 渲染报告（probe / run 共用）
pub fn render(
    script: &Script,
    mode: &str,
    device_line: &str,
    results: &[StepResult],
    fatal: Option<&str>,
    probe_coords: Option<&BTreeMap<usize, (i32, i32)>>,
) -> String {
    let total = results.len();
    let fails = results.iter().filter(|r| matches!(r.status, Status::Fail)).count();
    let pass = total - fails;
    let verdict = if fails == 0 { "✅ 通过" } else { "❌ 失败" };

    let mut md = String::new();
    md.push_str(&format!("# 冒烟报告：{}（{mode}）\n\n", script.meta.name));
    md.push_str(&format!("- 链路说明：{}\n", script.meta.description));
    md.push_str(&format!("- 包名：`{}`\n", script.meta.package));
    md.push_str(&format!("- 设备：{device_line}\n"));
    md.push_str(&format!("- 步骤：{total}（通过 {pass} / 失败 {fails}）\n"));
    md.push_str(&format!("- 结论：{verdict}\n\n"));

    md.push_str("## 步骤明细\n\n");
    md.push_str("| # | 操作 | 目标控件 | 坐标 | 结果 | 备注 |\n");
    md.push_str("|---|------|----------|------|------|------|\n");
    for r in results {
        let coords = r
            .coords
            .map(|(x, y)| format!("({x},{y})"))
            .unwrap_or_else(|| "-".into());
        let desc = if r.desc.is_empty() { String::new() } else { format!("（{}）", r.desc) };
        let note = if r.note.is_empty() { "-".into() } else { r.note.clone() };
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} | {}{} |\n",
            r.index, r.action, r.control, coords, r.status.as_str(), note, desc
        ));
    }

    if let Some(pc) = probe_coords {
        md.push_str("\n## 探测坐标（写入 sidecar）\n\n");
        md.push_str("| 步骤# | 坐标 |\n|---|---|\n");
        for (i, (x, y)) in pc {
            md.push_str(&format!("| {i} | ({x},{y}) |\n"));
        }
    }

    if let Some(f) = fatal {
        md.push_str("\n## 崩溃栈（FATAL）\n\n```text\n");
        md.push_str(f);
        md.push_str("\n```\n");
    }

    let shots: Vec<&StepResult> = results.iter().filter(|r| r.screenshot.is_some()).collect();
    if !shots.is_empty() {
        md.push_str("\n## 失败截图\n\n");
        for r in shots {
            if let Some(p) = &r.screenshot {
                md.push_str(&format!("- 步骤 #{} `{}`：{}\n", r.index, r.action, p.display()));
            }
        }
    }
    md
}
