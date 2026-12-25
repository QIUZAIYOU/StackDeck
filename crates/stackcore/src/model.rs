//! 所有跨模块的数据结构。
use serde::{Deserialize, Serialize};


/* ───────────────────────── 已安装程序 ───────────────────────── */

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Github,
    Msi,
    Store,
    Winget,
    Untraced,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Program {
    /// 稳定主键：来源 + 注册表路径或包名
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub install_location: String,
    pub uninstall_string: String,
    pub quiet_uninstall_string: String,
    pub display_icon: String,
    pub size_kb: u64,
    pub install_date: String,
    pub provenance: Option<Provenance>,
    /// 注册表项路径，用来回写和删除条目
    pub registry_key: String,
    pub is_64: bool,
    /// 注册表 SystemComponent=1：控制面板隐藏的组件条目
    #[serde(default)]
    pub system_component: bool,
    pub traced: bool,
    pub repo: Option<String>,
    pub latest_version: Option<String>,
    pub running: bool,
    pub services: Vec<String>,
}
