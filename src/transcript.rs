use crate::model::Session;
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub const MESSAGE:&str="额度恢复后，请核对当前进度，仅继续原任务中尚未完成且已授权的工作。已完成、已取消或需要确认时停止，遵守原审批和项目规则。";

#[derive(Default)]
pub struct Trace {
    pub turn: String,
    pub due: Option<u64>,
    pub quota: bool,
    pub active: bool,
    pub receipt: bool,
    valid: bool,
    reset: Option<u64>,
    primary: Option<u64>,
    offset: u64,
    initialized: bool,
    cwd: PathBuf,
    path: PathBuf,
    created: Option<std::time::SystemTime>,
}
pub fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn feed(trace: &mut Trace, p: Value) {
        trace.event(&json!({"type":"event_msg","payload":p}))
    }
    fn begin(t: &mut Trace, id: &str) {
        feed(t, json!({"type":"task_started","turn_id":id}))
    }
    // Replay only sanitized rate-limit and completion fields, never invoke the worker.
    #[test]
    fn quota_replay() {
        let samples=std::env::var("ONE_RESUME_QUOTA_SAMPLES").unwrap_or_else(|_|r#"[{"limits":{"limit_id":"codex","primary":{"used_percent":100,"resets_at":2000}},"end":1000,"message":"","expected":2060},{"limits":null,"end":1000,"message":"","expected":null}]"#.into());
        let cases: Vec<Value> = serde_json::from_str(&samples).unwrap();
        assert!(!cases.is_empty());
        let mut scheduled = 0;
        for case in &cases {
            let mut t = Trace {
                initialized: true,
                ..Default::default()
            };
            begin(&mut t, "turn");
            feed(
                &mut t,
                json!({"type":"token_count","rate_limits":case["limits"]}),
            );
            feed(
                &mut t,
                json!({"type":"task_complete","completed_at":case["end"],"error":{"codex_error_info":"usage_limit_exceeded","message":case["message"]}}),
            );
            assert!(t.quota);
            assert_eq!(t.due, case["expected"].as_u64());
            scheduled += usize::from(t.due.is_some());
        }
        println!(
            "quota events={}, scheduled={}, manual={}",
            cases.len(),
            scheduled,
            cases.len() - scheduled
        );
    }
    fn limit(t: &mut Trace) {
        feed(
            t,
            json!({"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"used_percent":100,"resets_at":1100},"secondary":{"used_percent":100,"resets_at":1200}}}),
        )
    }
    fn end(t: &mut Trace) {
        feed(
            t,
            json!({"type":"task_complete","completed_at":1000,"error":{"codex_error_info":"usage_limit_exceeded"}}),
        )
    }
    #[test]
    fn windows_and_turns() {
        let mut t = Trace {
            initialized: true,
            ..Default::default()
        };
        begin(&mut t, "1");
        limit(&mut t);
        end(&mut t);
        assert_eq!(t.due, Some(1260));
        begin(&mut t, "2");
        end(&mut t);
        assert_eq!(t.due, None);
    }
    #[test]
    fn history_and_abort() {
        let mut t = Trace::default();
        begin(&mut t, "a");
        limit(&mut t);
        end(&mut t);
        assert!(!t.quota);
        assert_eq!(t.due, Some(1260));
        t.initialized = true;
        begin(&mut t, "b");
        limit(&mut t);
        feed(&mut t, json!({"type":"turn_aborted"}));
        end(&mut t);
        assert!(!t.quota);
    }
    #[test]
    fn new_message_cancels() {
        let mut t = Trace {
            initialized: true,
            ..Default::default()
        };
        begin(&mut t, "a");
        limit(&mut t);
        end(&mut t);
        feed(&mut t, json!({"type":"user_message","message":"stop"}));
        assert!(t.due.is_none());
        begin(&mut t, "b");
        feed(&mut t, json!({"type":"user_message","message":MESSAGE}));
        assert!(t.receipt)
    }
    #[test]
    fn no_generic_error_or_wrong_turn() {
        let mut t = Trace {
            initialized: true,
            ..Default::default()
        };
        begin(&mut t, "a");
        limit(&mut t);
        feed(
            &mut t,
            json!({"type":"task_complete","error":{"codex_error_info":"network_error"}}),
        );
        assert!(!t.quota);
        begin(&mut t, "b");
        feed(
            &mut t,
            json!({"type":"token_count","turn_id":"a","rate_limits":{"limit_id":"codex","primary":{"used_percent":100,"resets_at":1100}}}),
        );
        end(&mut t);
        assert!(t.due.is_none());
    }
}
// A rejection may arrive before the last 5h usage counter reaches 100%.
fn clock(seconds: u64) -> Option<String> {
    use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime};
    let ticks = seconds.checked_add(11644473600)?.checked_mul(10_000_000)?;
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = utc;
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } == 0 {
        return None;
    }
    let minutes =
        (((local.dwHighDateTime as u64) << 32) | local.dwLowDateTime as u64) / 600_000_000;
    let hour = minutes / 60 % 24;
    Some(format!(
        "{}:{:02} {}",
        (hour + 11) % 12 + 1,
        minutes % 60,
        if hour < 12 { "am" } else { "pm" }
    ))
}
fn corroborated(primary: Option<u64>, error: &Value) -> Option<u64> {
    let t = primary?;
    let text = error["message"].as_str()?.to_ascii_lowercase();
    let after = text.split_once("try again at ")?.1.trim_start_matches('0');
    let tail = after.strip_prefix(&clock(t)?)?;
    if tail.starts_with(char::is_alphanumeric) {
        return None;
    }
    Some(t)
}
fn same_dir(path: &str, dir: &Path) -> bool {
    Path::new(path).is_absolute() && Path::new(path).canonicalize().is_ok_and(|p| p == dir)
}
impl Trace {
    pub fn open(s: &Session, project: &str, base: &Path) -> Result<Self, &'static str> {
        if !uuid(&s.native) {
            return Err("缺少会话 ID");
        }
        let path = Path::new(&s.log).canonicalize().map_err(|_| "日志不可用")?;
        let name = path.file_name().and_then(|p| p.to_str()).unwrap_or("");
        if !path.starts_with(base)
            || !name.starts_with("rollout-")
            || !name.ends_with(&format!("-{}.jsonl", s.native))
        {
            return Err("日志路径不符");
        }
        let cwd = Path::new(project)
            .canonicalize()
            .map_err(|_| "项目不可用")?;
        if !cwd.is_dir() || !Path::new(project).is_absolute() {
            return Err("项目不可用");
        }
        let created = path.metadata().ok().and_then(|m| m.created().ok());
        Ok(Self {
            path,
            cwd,
            created,
            ..Default::default()
        })
    }
    pub fn matches_workspace(&self, project: &str, s: &Session) -> bool {
        same_dir(project, &self.cwd)
            && Path::new(&s.log)
                .canonicalize()
                .is_ok_and(|p| p == self.path)
    }
    pub fn read(&mut self, s: &Session) -> Result<bool, &'static str> {
        let mut f = File::open(&self.path).map_err(|_| "日志不可用")?;
        let m = f.metadata().map_err(|_| "日志不可用")?;
        if m.len() < self.offset || m.created().ok() != self.created {
            return Err("日志已变更");
        }
        f.seek(SeekFrom::Start(self.offset))
            .map_err(|_| "日志不可用")?;
        let mut reader = BufReader::new(f);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let size = reader.read_until(b'\n', &mut buf).map_err(|_| "读取失败")?;
            if size == 0 {
                self.initialized = true;
                return Ok(self.offset > 0);
            }
            if buf.last() != Some(&b'\n') {
                return Ok(false);
            }
            let row: Value = serde_json::from_slice(&buf).map_err(|_| "日志格式异常")?;
            let p = &row["payload"];
            if self.offset == 0 {
                if row["type"] != "session_meta"
                    || p["source"] != "cli"
                    || p["id"] != s.native
                    || !same_dir(p["cwd"].as_str().unwrap_or(""), &self.cwd)
                {
                    return Err("会话或目录不符");
                }
            } else {
                self.event(&row)
            }
            self.offset += size as u64;
        }
    }
    fn event(&mut self, row: &Value) {
        let p = &row["payload"];
        let id = p["turn_id"].as_str();
        if row["type"] == "turn_context"
            && id == Some(&self.turn)
            && p["cwd"].is_string()
            && !same_dir(p["cwd"].as_str().unwrap(), &self.cwd)
        {
            self.valid = false;
            self.due = None;
        }
        if row["type"] == "response_item" && p["role"] == "user" {
            if !self.active {
                self.due = None;
                self.valid = false
            }
            if p["internal_chat_message_metadata_passthrough"]["turn_id"] == self.turn
                && p["content"][0]["text"] == MESSAGE
            {
                self.receipt = true;
            }
        }
        if row["type"] != "event_msg" {
            return;
        }
        let kind = p["type"].as_str().unwrap_or("");
        if kind == "task_started" {
            self.turn = id.unwrap_or("").to_owned();
            self.active = !self.turn.is_empty();
            self.valid = self.active;
            self.due = None;
            self.reset = None;
            self.primary = None;
            self.quota = false;
            self.receipt = false;
            return;
        }
        if id.is_some_and(|i| i != self.turn) {
            return;
        }
        match kind {
            "token_count" if self.active && p["rate_limits"]["limit_id"] == "codex" => {
                let mut reset = None;
                self.primary = None;
                for name in ["primary", "secondary"] {
                    let w = &p["rate_limits"][name];
                    if w["used_percent"].as_f64().unwrap_or(0.) >= 100. {
                        let Some(t) = w["resets_at"].as_u64() else {
                            self.reset = None;
                            return;
                        };
                        reset = reset.max(Some(t));
                    }
                }
                let primary = &p["rate_limits"]["primary"];
                if reset.is_none() && primary["window_minutes"] == 300 {
                    self.primary = primary["resets_at"].as_u64();
                }
                self.reset = reset
            }
            "turn_aborted" => {
                self.active = false;
                self.due = None;
                self.valid = false;
                self.quota = false
            }
            "user_message" | "item_completed"
                if kind == "user_message" || p["item"]["type"] == "UserMessage" =>
            {
                if !self.active {
                    self.due = None;
                    self.valid = false
                }
                self.receipt =
                    p["message"] == MESSAGE || p["item"]["content"][0]["text"] == MESSAGE;
            }
            "task_complete" if self.active => {
                self.active = false;
                if self.valid
                    && p["error"]["codex_error_info"] == "usage_limit_exceeded"
                    && p["last_agent_message"].as_str().unwrap_or("").is_empty()
                {
                    // Historical interruptions may be offered for explicit recovery only.
                    self.quota = self.initialized;
                    let verified = self
                        .reset
                        .or_else(|| corroborated(self.primary, &p["error"]));
                    if let (Some(end), Some(reset)) = (p["completed_at"].as_u64(), verified) {
                        if reset >= end.saturating_sub(60) && reset <= end.saturating_add(8 * 86400)
                        {
                            self.due = reset.checked_add(60)
                        }
                    }
                }
            }
            _ => (),
        }
    }
}

#[test]
fn partial_usage_needs_matching_clock() {
    let t = 1_800_000_000;
    let msg = serde_json::json!({"message":format!("Try again at {}.",clock(t).unwrap())});
    assert_eq!(corroborated(Some(t), &msg), Some(t));
    assert_eq!(corroborated(Some(t + 60), &msg), None);
    assert_eq!(corroborated(None, &msg), None);
}
