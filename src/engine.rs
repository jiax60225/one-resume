use crate::{
    model::*,
    one,
    resume_log::{self, Call},
    transcript::{Trace, MESSAGE},
};
use std::{
    collections::HashMap,
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type Reason = &'static str;
type Notes = HashMap<String, Notice>;
#[derive(Clone, PartialEq, Debug)]
pub struct Target {
    pub path: String,
    pub id: String,
    pub native: String,
    log: String,
    pub(super) turn: String,
    due: u64,
}
impl Target {
    fn new(s: &Session, path: &str, turn: &str, due: u64) -> Self {
        Self {
            path: path.into(),
            id: s.id.clone(),
            native: s.native.clone(),
            log: s.log.clone(),
            turn: turn.into(),
            due,
        }
    }
}
#[derive(Clone)]
pub enum Notice {
    Text(Reason),
    Wait(u64, bool),
    Manual(Target),
}
impl Notice {
    pub fn label(&self) -> String {
        match self {
            Self::Text(t) => t.to_string(),
            Self::Manual(_) => "可手动续跑".to_owned(),
            Self::Wait(t, auto) => {
                let d = t.saturating_sub(now());
                format!(
                    "{:02}:{:02}:{:02} {}",
                    d / 3600,
                    d / 60 % 60,
                    d % 60,
                    if *auto { "后续跑" } else { "后恢复" }
                )
            }
        }
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Default)]
struct Shared {
    epoch: u64,
    settings: Settings,
    notes: Notes,
    request: Option<(Target, Instant)>,
    failed_session: Option<String>,
}
const CHECK_FAILED: &str = "核对失败，未发送";
impl Shared {
    fn publish(&mut self, mut output: Notes, checked: Option<&Target>) {
        if let Some(target) = checked {
            if matches!(output.get(&target.id), Some(Notice::Text(CHECK_FAILED))) {
                // Keep the failure until the panel is visible, even after a successful scan.
                self.failed_session = Some(target.native.clone());
            }
        }
        if let Some((target, _)) = &self.request {
            output.insert(target.id.clone(), Notice::Text("正在核对"));
        }
        self.notes = output;
    }
}
pub fn take_failure() -> Option<String> {
    SHARED.lock().unwrap().failed_session.take()
}
static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(Default::default);
pub fn update(s: &Settings) {
    let mut v = SHARED.lock().unwrap();
    if v.settings.automatic != s.automatic
        || v.settings.paused != s.paused
        || v.settings.enabled != s.enabled
    {
        v.epoch += 1;
        v.request = None;
        v.notes.clear();
        v.settings = s.clone();
    }
}
pub fn notes() -> Notes {
    SHARED.lock().unwrap().notes.clone()
}
pub fn request(target: Target) -> bool {
    let mut v = SHARED.lock().unwrap();
    if v.request.is_some()
        || v.settings.paused
        || !v.settings.enabled.contains(&target.path)
        || !matches!(v.notes.get(&target.id),Some(Notice::Manual(t)) if t==&target)
    {
        return false;
    }
    v.notes.insert(target.id.clone(), Notice::Text("正在核对"));
    v.request = Some((target, Instant::now()));
    true
}
pub fn start(s: &Settings) {
    update(s);
    thread::spawn(|| {
        let mut entries = HashMap::<_, Entry>::new();
        let mut last_cleanup = None;
        let mut previous = Settings::default();
        loop {
            resume_log::maintain(&mut last_cleanup);
            for entry in entries.values_mut() {
                entry.check_timeout();
            }
            let (epoch, prefs, request) = {
                let mut v = SHARED.lock().unwrap();
                (v.epoch, v.settings.clone(), v.request.take())
            };
            if previous.paused != prefs.paused {
                entries.clear()
            }
            let mut output = Notes::new();
            if !prefs.paused && !prefs.enabled.is_empty() {
                if let Ok(list) = one::read() {
                    let mut next = HashMap::new();
                    for p in list.iter().filter(|p| prefs.enabled.contains(&p.path)) {
                        for s in &p.sessions {
                            let key = (
                                p.path.clone(),
                                s.id.clone(),
                                s.native.clone(),
                                s.log.clone(),
                            );
                            let mut entry: Entry = entries.remove(&key).unwrap_or_default();
                            if prefs.automatic.contains(&p.path)
                                != previous.automatic.contains(&p.path)
                                && entry.pending.is_none()
                            {
                                entry.trace = None;
                            }
                            let note = step(&mut entry, s, p, &prefs, epoch, request.as_ref())
                                .unwrap_or_else(Notice::Text);
                            next.insert(key, entry);
                            if !matches!(note, Notice::Text("")) {
                                output.insert(s.id.clone(), note);
                            }
                        }
                    }
                    entries = next;
                } else {
                    output = notes();
                    if let Some((target, _)) = &request {
                        output.insert(target.id.clone(), Notice::Text(CHECK_FAILED));
                    }
                }
            }
            previous = prefs;
            {
                let mut v = SHARED.lock().unwrap();
                if epoch == v.epoch {
                    v.publish(output, request.as_ref().map(|(target, _)| target));
                }
            }
            thread::sleep(Duration::from_secs(2));
        }
    });
}
#[derive(Default)]
struct Entry {
    trace: Option<Trace>,
    pending: Option<Pending>,
    missing_cli: Option<String>,
    result: Option<Reason>,
}
struct Pending {
    call: Call,
    start: Instant,
    _lock: File,
    failure: std::sync::mpsc::Receiver<Reason>,
}
impl Entry {
    fn finish(&mut self, status: Reason) {
        if let Some(pending) = self.pending.take() {
            pending.call.record(status);
            self.result = Some(status);
        }
    }
    fn check_timeout(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.start.elapsed() >= Duration::from_secs(120))
        {
            self.finish("未确认，请检查");
        }
    }
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.finish("未确认，监控中断");
    }
}
fn root() -> Result<PathBuf, Reason> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
        .ok_or("无 Codex 目录")?;
    home.join("sessions")
        .canonicalize()
        .map_err(|_| "无会话目录")
}
fn can_resume(s: &Session) -> bool {
    matches!(s.status.as_str(), "idle" | "error")
}
fn ready(list: &[Project], s: &Session, path: &str) -> bool {
    let mut matches = list
        .iter()
        .flat_map(|p| p.sessions.iter().map(move |x| (&p.path, x)))
        .filter(|(_, x)| x.native == s.native);
    matches
        .next()
        .is_some_and(|(dir, x)| dir == path && x.id == s.id && x.log == s.log && can_resume(x))
        && matches.next().is_none()
}
fn manual_needed(automatic: bool, live: bool, time: u64, due: u64) -> bool {
    !automatic || !live || time.saturating_sub(due) > 300
}
fn approved(target: &Target, request: Option<&(Target, Instant)>) -> bool {
    request.is_some_and(|(r, when)| r == target && when.elapsed() < Duration::from_secs(15))
}
fn step(
    e: &mut Entry,
    s: &Session,
    project: &Project,
    prefs: &Settings,
    epoch: u64,
    request: Option<&(Target, Instant)>,
) -> Result<Notice, Reason> {
    let path = project.path.as_str();
    if e.trace.is_none() {
        e.trace = Some(Trace::open(s, path, &root()?)?)
    }
    let trace = e.trace.as_mut().unwrap();
    match trace.read(s) {
        Ok(true) => (),
        Ok(false) => return Err("等待日志"),
        Err("日志已变更") => {
            // Rebuild from a new baseline. Historical turns must stay disarmed.
            e.trace = None;
            return Err("日志已变更，重新核对");
        }
        Err(reason) => return Err(reason),
    }
    if let Some(pending) = &e.pending {
        if trace.turn != pending.call.turn && trace.receipt {
            e.finish("已确认续跑");
            return Err("已确认续跑");
        } else if let Ok(reason) = pending.failure.try_recv() {
            e.finish(reason);
            return Err(reason);
        } else {
            return Err("已投递，待确认");
        }
    }
    if let Some(r) = e.result.filter(|_| !trace.quota) {
        return Err(r);
    }
    if !trace.quota && trace.due.is_none() {
        return Err("");
    }
    let due = trace.due.ok_or("请手动确认额度")?;
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("无配置目录")?);
    let dir = local.join("OneResume/attempts");
    let slot = attempt_key(&dir, &s.native, &trace.turn)?;
    let auto = prefs.automatic.contains(path) && trace.quota;
    let t = now();
    if t < due {
        return Ok(Notice::Wait(due, auto));
    }
    let manual = manual_needed(prefs.automatic.contains(path), trace.quota, t, due);
    if !can_resume(s) {
        return Err("请核对会话状态");
    }
    if manual {
        let target = Target::new(s, path, &trace.turn, due);
        if !approved(&target, request) {
            return Ok(Notice::Manual(target));
        }
    }
    let legacy = local.join("codex-auto-resume");
    let lock_dir = legacy.join("locks");
    fs::create_dir_all(&lock_dir).map_err(|_| "锁目录不可用")?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_dir.join(format!("{}.lock", s.native)))
        .map_err(|_| "锁不可用")?;
    lock.try_lock().map_err(|_| "其他守护占用")?;
    let prior = legacy.join("watch/jobs").join(format!("{}.json", s.native));
    match fs::read(prior) {
        Ok(data) => {
            let v: serde_json::Value = serde_json::from_slice(&data).map_err(|_| "旧记录异常")?;
            if v["sent"] == trace.turn {
                return Err("已有投递记录");
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
        _ => return Err("旧记录不可读"),
    }
    let current = one::read().map_err(|_| {
        if manual {
            CHECK_FAILED
        } else {
            "One 不可用"
        }
    })?;
    if !ready(&current, s, path) {
        return Err("绑定待核对");
    }
    let turn = trace.turn.clone();
    if !trace.matches_workspace(path, s)
        || !trace.read(s)?
        || trace.turn != turn
        || trace.due != Some(due)
    {
        return Err("任务已变更");
    }
    let exe = executable();
    let shared = SHARED.lock().unwrap();
    if shared.epoch != epoch {
        return Err("设置已变更");
    }
    let call = Call::new(&local, project, s, &turn, manual);
    let Some(exe) = exe else {
        drop(shared);
        if manual || e.missing_cli.as_ref() != Some(&turn) {
            call.record("失败，未找到 Codex");
            e.missing_cli = Some(turn);
        }
        return Err("未找到 Codex");
    };
    e.missing_cli = None;
    let child = once(&dir, &slot, &turn, || {
        Command::new(exe)
            .current_dir(path)
            .args([
                "queue",
                "--thread",
                &s.native,
                "--message",
                MESSAGE,
                "--resume",
            ])
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    });
    drop(shared);
    let mut child = match child {
        Ok(child) => child,
        Err(reason) => {
            if reason == "投递失败，请检查" {
                call.record("失败，无法启动 Codex");
            }
            return Err(reason);
        }
    };
    let start = Instant::now();
    call.record("已调用，待确认");
    let (tx, failure) = std::sync::mpsc::channel();
    thread::spawn(move || loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let _ = tx.send("投递失败，Codex 异常退出");
                }
                break;
            }
            Ok(None) if start.elapsed() < Duration::from_secs(45) => {
                thread::sleep(Duration::from_millis(250))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    });
    e.pending = Some(Pending {
        call,
        start,
        _lock: lock,
        failure,
    });
    Err("已投递，待确认")
}
fn attempt_key(dir: &Path, sid: &str, turn: &str) -> Result<String, Reason> {
    if !crate::transcript::uuid(turn) {
        return Err("轮次 ID 异常");
    }
    let key = format!("{sid}.{turn}");
    if dir.join(&key).try_exists().map_err(|_| "记录不可读")? {
        return Err("本轮已尝试");
    }
    // Older versions stored the turn in sid, sid.2 through sid.5.
    for index in 1..=5 {
        let name = if index == 1 {
            sid.to_owned()
        } else {
            format!("{sid}.{index}")
        };
        match fs::read_to_string(dir.join(name)) {
            Ok(existing) if existing.is_empty() => return Err("记录异常，请检查"),
            Ok(existing) if existing.eq_ignore_ascii_case(turn) => return Err("本轮已尝试"),
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("记录不可读"),
        }
    }
    Ok(key)
}
// Reserve before sending, even if delivery fails or the process exits.
fn once<T>(
    dir: &Path,
    key: &str,
    turn: &str,
    send: impl FnOnce() -> std::io::Result<T>,
) -> Result<T, Reason> {
    fs::create_dir_all(dir).map_err(|_| "记录不可写")?;
    let mut f = File::create_new(dir.join(key)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "本轮已尝试"
        } else {
            "记录不可写"
        }
    })?;
    f.write_all(turn.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| "记录不可写")?;
    send().map_err(|_| "投递失败，请检查")
}
fn executable() -> Option<PathBuf> {
    for dir in env::split_paths(&env::var_os("PATH")?) {
        if !dir.is_absolute() {
            continue;
        }
        for name in ["codex.exe","node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe"]{
 let p=dir.join(name);if p.is_file(){return Some(p)}
 }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_timeout_logs_once_and_never_claims_success() {
        let d = PathBuf::from(".tmp").join(format!("pending-{}-{}", std::process::id(), now()));
        fs::create_dir_all(&d).unwrap();
        let call = Call::new(&d, &Project::default(), &Session::default(), "turn", true);
        let mut entry = Entry::default();
        entry.pending = Some(Pending {
            call,
            start: Instant::now(),
            _lock: File::create_new(d.join("test.lock")).unwrap(),
            failure: std::sync::mpsc::channel().1,
        });
        entry.check_timeout();
        assert!(!d.join("OneResume").exists());
        entry.pending.as_mut().unwrap().start -= Duration::from_secs(120);
        entry.check_timeout();
        entry.check_timeout();
        assert_eq!(entry.result, Some("未确认，请检查"));
        drop(entry);
        let logs = d.join("OneResume/logs");
        let file = fs::read_dir(&logs).unwrap().next().unwrap().unwrap().path();
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("[手动]") && text.contains("未确认"));
        fs::remove_file(file).unwrap();
        fs::remove_file(d.join("test.lock")).unwrap();
        fs::remove_dir(logs).unwrap();
        fs::remove_dir(d.join("OneResume")).unwrap();
        fs::remove_dir(d).unwrap();
    }
    #[test]
    fn manual_only_for_missed_or_unarmed_turns() {
        assert!(!manual_needed(true, true, 1300, 1000));
        assert!(manual_needed(true, true, 1301, 1000));
        assert!(manual_needed(true, false, 1000, 1000));
        assert!(manual_needed(false, true, 1000, 1000));
    }
    #[test]
    fn manual_consent_is_bound_to_exact_turn() {
        let session = Session {
            id: "one".into(),
            native: "codex".into(),
            log: "file".into(),
            status: "error".into(),
            ..Default::default()
        };
        let target = Target::new(&session, "path", "a", 1000);
        let confirmation = (target.clone(), Instant::now());
        assert!(approved(&target, Some(&confirmation)));
        assert!(!approved(&target, None));
        for other in [
            Target::new(&session, "path", "b", 1000),
            Target::new(&session, "other", "a", 1000),
            Target::new(&session, "path", "a", 1001),
        ] {
            assert!(!approved(&other, Some(&confirmation)));
        }
        assert!(!approved(
            &target,
            Some(&(target.clone(), Instant::now() - Duration::from_secs(20)))
        ));
    }
    #[test]
    fn read_only_history_check() {
        if std::env::var_os("ONE_RESUME_CHECK").is_none() {
            return;
        }
        let settings = Settings::load().unwrap();
        let mut available = 0;
        let mut selected = 0;
        for p in one::read().unwrap() {
            for s in &p.sessions {
                if s.status != "error" && s.status != "idle" {
                    continue;
                }
                let Ok(mut trace) = Trace::open(s, &p.path, &root().unwrap()) else {
                    continue;
                };
                if trace.read(s) == Ok(true) && trace.due.is_some_and(|due| due <= now()) {
                    assert!(!trace.quota);
                    available += 1;
                    selected += usize::from(settings.enabled.contains(&p.path));
                }
            }
        }
        println!("historical due: {available}, monitored: {selected}");
    }
    #[test]
    fn final_status_blocks_busy_session_even_with_stale_log() {
        let s = Session {
            status: "idle".into(),
            ..Default::default()
        };
        let mut list = [Project {
            path: "a".into(),
            sessions: vec![s.clone()],
        }];
        for status in [
            "idle",
            "error",
            "starting",
            "thinking",
            "tool_running",
            "waiting_approval",
            "waiting_input",
            "closed",
            "unknown",
            "running",
            "",
        ] {
            list[0].sessions[0].status = status.into();
            assert_eq!(
                ready(&list, &s, "a"),
                matches!(status, "idle" | "error"),
                "{status}"
            );
        }
    }
    #[test]
    fn read_failure_survives_refresh_without_retry() {
        let mut v = Shared::default();
        let s = Session {
            id: "s".into(),
            native: "n".into(),
            ..Default::default()
        };
        let target = Target::new(&s, "a", "turn", 123);
        v.request = Some((target.clone(), Instant::now()));
        let (request, _) = v.request.take().unwrap();
        v.publish(
            Notes::from([(s.id.clone(), Notice::Text(CHECK_FAILED))]),
            Some(&request),
        );
        assert!(matches!(v.notes.get("s"), Some(Notice::Text(CHECK_FAILED))));
        v.publish(Notes::from([(s.id, Notice::Manual(target.clone()))]), None);
        assert!(!approved(&target, v.request.as_ref()));
        assert_eq!(v.failed_session.take().as_deref(), Some("n"));
        assert!(v.failed_session.is_none());
    }
    #[test]
    fn exact_binding() {
        let s = Session {
            id: "m".into(),
            native: "n".into(),
            log: "file".into(),
            status: "idle".into(),
            ..Default::default()
        };
        let mut list = [Project {
            path: "a".into(),
            sessions: vec![s.clone()],
        }];
        assert!(ready(&list, &s, "a"));
        assert!(!ready(&list, &s, "b"));
        list[0].sessions[0].status = "waiting_approval".into();
        assert!(!ready(&list, &s, "a"));
        list[0].sessions = vec![s.clone(), s.clone()];
        assert!(!ready(&list, &s, "a"))
    }
    #[test]
    fn attempts_are_per_turn_and_survive_failures() {
        let d = PathBuf::from(".tmp").join(format!(
            "reserve-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        let turn = |n| format!("00000000-0000-0000-0000-{n:012}");
        assert_eq!(attempt_key(&d, "sid", "../bad"), Err("轮次 ID 异常"));
        for (name, n) in [("sid", 1), ("sid.5", 5)] {
            fs::write(d.join(name), turn(n)).unwrap();
            assert_eq!(attempt_key(&d, "sid", &turn(n)), Err("本轮已尝试"));
        }
        let failed = attempt_key(&d, "sid", &turn(6)).unwrap();
        assert!(once::<()>(&d, &failed, &turn(6), || Err(
            std::io::ErrorKind::TimedOut.into()
        ))
        .is_err());
        assert_eq!(attempt_key(&d, "sid", &turn(6)), Err("本轮已尝试"));
        for n in 7..=14 {
            let key = attempt_key(&d, "sid", &turn(n)).unwrap();
            once(&d, &key, &turn(n), || Ok(())).unwrap();
            assert_eq!(
                once::<()>(&d, &key, &turn(n), || panic!("replayed")),
                Err("本轮已尝试")
            );
        }
        assert_eq!(attempt_key(&d, "sid", &turn(7)), Err("本轮已尝试"));
        assert!(attempt_key(&d, "other", &turn(7)).is_ok());
        for file in fs::read_dir(&d).unwrap() {
            fs::remove_file(file.unwrap().path()).unwrap();
        }
        fs::remove_dir(d).unwrap();
    }
}
