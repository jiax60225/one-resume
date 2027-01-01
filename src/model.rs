use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::PathBuf};
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub title: String,
    pub activity: String,
    pub id: String,
    pub status: String,
    pub native: String,
    pub log: String,
}
impl Session {
    pub fn running(&self) -> bool {
        matches!(
            self.status.as_str(),
            "thinking" | "tool_running" | "running"
        )
    }
    pub fn idle(&self) -> bool {
        matches!(self.status.as_str(), "idle" | "completed" | "closed")
    }
    pub fn label(&self) -> &str {
        match self.status.as_str() {
            "starting" => "启动中",
            "thinking" | "running" => "运行中",
            "tool_running" => "工具执行中",
            "waiting_approval" => "等待审批",
            "waiting_input" | "waiting_for_user" => "等待输入",
            "idle" => "空闲",
            "closed" => "已关闭",
            "completed" => "已完成",
            "error" => "异常",
            _ => "状态未知",
        }
    }
}
#[derive(Default, Debug)]
pub struct Project {
    pub path: String,
    pub sessions: Vec<Session>,
}
impl Project {
    pub fn caption(&self, s: &Session) -> String {
        let key = |v: &Session| v.title.chars().take(9).collect::<String>();
        let prefix = key(s);
        let mut matches = self
            .sessions
            .iter()
            .filter(|x| key(x) == prefix)
            .map(|x| x.id.as_str())
            .collect::<Vec<_>>();
        if matches.len() > 1 {
            matches.sort_unstable();
            if let Ok(i) = matches.binary_search(&s.id.as_str()) {
                return format!("{} · {}", i + 1, s.title);
            }
        }
        s.title.clone()
    }
    pub fn name(&self) -> &str {
        self.path
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.path)
    }
}
#[derive(Clone)]
pub struct Settings {
    pub count: usize,
    pub pinned: Option<String>,
    pub enabled: BTreeSet<String>,
    pub paused: bool,
    pub automatic: BTreeSet<String>,
    pub limit: usize,
    pub dark: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            count: 2,
            pinned: None,
            enabled: BTreeSet::new(),
            paused: false,
            automatic: BTreeSet::new(),
            limit: 1,
            dark: false,
        }
    }
}
impl Settings {
    pub fn parse(raw: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(raw).ok()?;
        let count = v["count"].as_u64()?;
        if !(1..=5).contains(&count) {
            return None;
        }
        let limit = v.get("limit").map_or(Some(1), |n| n.as_u64())?;
        if !(1..=5).contains(&limit) {
            return None;
        }
        let enabled: BTreeSet<String> = serde_json::from_value(v["enabled"].clone()).ok()?;
        let automatic = match v.get("automatic") {
            Some(paths) => serde_json::from_value::<BTreeSet<String>>(paths.clone()).ok()?,
            None if v["auto"] == true => enabled.clone(),
            None => BTreeSet::new(),
        };
        if !automatic.is_subset(&enabled) {
            return None;
        }
        Some(Self {
            limit: limit as usize,
            dark: v["dark"].as_bool().unwrap_or(false),
            count: count as usize,
            pinned: v["pinned"]
                .as_str()
                .filter(|path| !path.trim().is_empty())
                .map(str::to_owned),
            paused: v["paused"].as_bool()?,
            automatic,
            enabled,
        })
    }
    fn path() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("OneResume/settings.json"))
    }
    pub fn load() -> Result<Self, ()> {
        match fs::read_to_string(Self::path().ok_or(())?) {
            Ok(s) => Self::parse(&s).ok_or(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            _ => Err(()),
        }
    }
    pub fn save(&self) -> std::io::Result<()> {
        let p = Self::path().ok_or(std::io::ErrorKind::NotFound)?;
        fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension("new");
        fs::write(
            &tmp,
            json!({"count":self.count,"pinned":self.pinned,"enabled":self.enabled,"paused":self.paused,"automatic":self.automatic,"limit":self.limit,"dark":self.dark}).to_string(),
        )?;
        fs::rename(tmp, p)
    }
}
#[test]
fn preference_migration() {
    let mut v = json!({"count":2,"enabled":[],"paused":false});
    let old = Settings::parse(&v.to_string()).unwrap();
    assert!(old.pinned.is_none());
    for invalid in [json!(null), json!(" "), json!(123)] {
        v["pinned"] = invalid;
        assert!(Settings::parse(&v.to_string()).unwrap().pinned.is_none());
    }
    v["pinned"] = json!(r"D:\work\demo");
    assert_eq!(
        Settings::parse(&v.to_string()).unwrap().pinned.as_deref(),
        Some(r"D:\work\demo")
    );
    assert_eq!(old.limit, 1);
    assert!(!old.dark && old.automatic.is_empty());
    v["enabled"] = json!(["a", "b"]);
    assert!(Settings::parse(&v.to_string())
        .unwrap()
        .automatic
        .is_empty());
    v["auto"] = json!(true);
    assert_eq!(Settings::parse(&v.to_string()).unwrap().automatic.len(), 2);
    v["automatic"] = json!(["a"]);
    assert!(!Settings::parse(&v.to_string())
        .unwrap()
        .automatic
        .contains("b"));
    v["dark"] = json!(true);
    for n in [1, 3, 5] {
        v["limit"] = json!(n);
        let s = Settings::parse(&v.to_string()).unwrap();
        assert_eq!(s.limit, n);
        assert!(s.dark);
    }
    for bad in [json!(0), json!(6), json!("2")] {
        v["limit"] = bad;
        assert!(Settings::parse(&v.to_string()).is_none());
    }
}
#[test]
fn defaults() {
    assert_eq!(Settings::default().count, 2);
    assert!(Settings::parse("{}").is_none());
    assert!(Settings::parse(r#"{"count":0,"enabled":[],"paused":false}"#).is_none());
}
