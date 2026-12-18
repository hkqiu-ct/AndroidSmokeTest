//! YAML 操作脚本数据模型。
//!
//! 一条完整链路 = 一个 .yaml 脚本文件；步骤按执行顺序排列。
//! 控件匹配优先级：id（resource-id 精确）> content（text / content-desc）。
//! 坐标由 `probe` 子命令探测后写入同名 `.probe.yaml`，本脚本文件保持只读、注释不丢失。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// 脚本整体结构（对应脚本文件根节点）
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Script {
    /// 脚本元信息（链路名 / 包名 / 设备信息）
    pub meta: Meta,
    /// 操作步骤，按执行顺序排列
    pub steps: Vec<Step>,
}

/// 脚本头元信息
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Meta {
    /// 链路名（用于报告命名）
    pub name: String,
    /// 链路说明（做什么、预期是什么）
    pub description: String,
    /// 被测应用包名
    pub package: String,
    /// 当前使用设备信息（执行前校验；model/version 可由 probe 补充到 sidecar）
    pub device: DeviceInfo,
}

/// 设备信息（脚本头标注）
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DeviceInfo {
    /// 设备序列号（adb devices）
    #[serde(default)]
    pub serial: String,
    /// 设备型号（如 SM-S921U）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Android 系统版本（如 14）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
}

/// 单个操作步骤
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Step {
    /// 操作类型：
    /// launch         启动被测应用并等待稳定
    /// tap            点击 control 指定的控件
    /// input          先点 control 获得焦点，再输入 text
    /// back           系统返回键
    /// home           回系统桌面
    /// wait           固定等待 milliseconds 毫秒
    /// swipe           从 control 控件中心拖动到 to 指定终点（用于元素拖动）
    /// assert_package 断言前台包名 == meta.package
    pub action: String,
    /// 目标控件（tap / input 必填）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
    /// input 操作要输入的文本（仅 ASCII）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// wait 操作的毫秒数
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milliseconds: Option<u64>,
    /// 兼容旧脚本以秒为单位的等待
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
    /// 步骤备注（写清这一步在链路里的意图）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    /// 手工坐标（一般不填，留给 probe 探测；探测结果在 sidecar 中优先）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<Vec<i32>>,
    /// swipe 终点坐标 [x, y]（绝对坐标）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Vec<i32>>,
}

impl Step {
    pub fn wait_duration(&self) -> Duration {
        self.milliseconds
            .map(Duration::from_millis)
            .or_else(|| self.seconds.map(Duration::from_secs))
            .unwrap_or(Duration::from_millis(300))
    }
}

/// 目标控件定义：id 与 content 至少写一个
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Control {
    /// resource-id，如 com.chiteng.ctlabel:id/bar_item_mine（最可靠，优先匹配）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// 文本或 content-desc（兜底匹配，先精确后包含）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// probe 生成的 sidecar 文件（<脚本名>.probe.yaml，自动生成勿手改）
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProbeFile {
    /// 探测时的设备信息（run 时校验设备是否一致）
    pub device: DeviceInfo,
    /// 步骤下标（0 起）→ 探测到的控件中心坐标
    pub coords: BTreeMap<usize, (i32, i32)>,
}

#[cfg(test)]
mod tests {
    use super::Step;

    #[test]
    fn yaml_preserves_millisecond_wait() {
        let step: Step = serde_yaml::from_str("action: wait\nmilliseconds: 125").unwrap();
        assert_eq!(step.wait_duration().as_millis(), 125);

        let serialized = serde_yaml::to_value(step).unwrap();
        assert_eq!(serialized["milliseconds"].as_u64(), Some(125));
    }

    #[test]
    fn wait_duration_supports_legacy_and_default_values() {
        for (yaml, expected) in [
            ("action: wait", 300),
            ("action: wait\nseconds: 2", 2000),
            ("action: wait\nseconds: 2\nmilliseconds: 0", 0),
        ] {
            let step: Step = serde_yaml::from_str(yaml).unwrap();
            assert_eq!(step.wait_duration().as_millis(), expected);
        }
    }
}
