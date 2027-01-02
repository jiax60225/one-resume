use crate::model::{Project, Session};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::{SystemInformation::GetLocalTime, Time::SystemTimeToFileTime},
    UI::Shell::ShellExecuteW,
};

fn directory() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(base).join("OneResume/logs"))
}

pub fn open_dir() -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    let dir = directory()?;
    fs::create_dir_all(&dir)?;
    let wide: Vec<_> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            null(),
            null(),
            1,
        )
    };
    if result as isize <= 32 {
        return Err(io::ErrorKind::Other.into());
    }
    Ok(())
}

fn local_time() -> SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

// Count local calendar days, independent of daylight-saving transitions.
fn day(t: &SYSTEMTIME) -> Option<u64> {
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    if unsafe { SystemTimeToFileTime(t, &mut ft) } == 0 {
        return None;
    }
    Some(((u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)) / 864_000_000_000)
}

fn log_day(name: &str) -> Option<u64> {
    let date = name.strip_prefix("resume-")?.strip_suffix(".log")?;
    if date.len() != 10 || !date.is_ascii() || &date[4..5] != "-" || &date[7..8] != "-" {
        return None;
    }
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    t.wYear = date[..4].parse().ok()?;
    t.wMonth = date[5..7].parse().ok()?;
    t.wDay = date[8..].parse().ok()?;
    if filename(&t) != name {
        return None;
    }
    day(&t)
}

fn filename(t: &SYSTEMTIME) -> String {
    format!("resume-{:04}-{:02}-{:02}.log", t.wYear, t.wMonth, t.wDay)
}

fn prune(dir: &Path, today: u64) {
    if !dir
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.is_symlink())
    {
        return;
    }
    let Ok(files) = fs::read_dir(dir) else { return };
    for file in files.flatten() {
        if file.file_type().is_ok_and(|kind| kind.is_file())
            && log_day(&file.file_name().to_string_lossy())
                .is_some_and(|d| today.saturating_sub(d) >= 7)
        {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_calendar_retention_and_private_fields() {
        let root = PathBuf::from(".tmp").join(format!(
            "resume-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let project = Project {
            path: r"D:\private\Atlas".into(),
            ..Default::default()
        };
        let session = Session {
            task_project_id: "tp-9".into(),
            native: "sid".into(),
            title: "private title".into(),
            log: "secret".into(),
            ..Default::default()
        };
        let mut t = local_time();
        t.wYear = 2027;
        t.wMonth = 1;
        t.wDay = 2;
        let path = root.join(filename(&t));
        for manual in [true, false] {
            let call = Call::new(&root, &project, &session, "turn\nid", manual);
            call.append(&root, &t, "已调用，待确认").unwrap();
            assert!(call.append(&path, &t, "未确认").is_err());
        }
        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written.lines().count(), 2);
        for text in ["手动", "自动", "Atlas", "tp-9", "sid", "turn\\nid"] {
            assert!(written.contains(text));
        }
        assert!(!written.contains("private") && !written.contains("secret"));
        let keep = [
            "resume-2026-12-27.log",
            "resume-2027-02-30.log",
            "other.log",
            "resume-2027-01-03.log",
        ];
        let expired = "resume-2026-12-26.log";
        for file in keep.into_iter().chain([expired]) {
            fs::write(root.join(file), "").unwrap();
        }
        prune(&root, day(&t).unwrap());
        assert!(!root.join(expired).exists());
        for file in keep {
            fs::remove_file(root.join(file)).unwrap();
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

pub fn maintain(last: &mut Option<u64>) {
    if let Some(today) = day(&local_time()) {
        if *last != Some(today) {
            *last = Some(today);
            if let Ok(dir) = directory() {
                prune(&dir, today);
            }
        }
    }
}

pub struct Call {
    pub turn: String,
    fields: String,
    dir: PathBuf,
}

impl Call {
    pub fn new(local: &Path, p: &Project, s: &Session, turn: &str, manual: bool) -> Self {
        let mode = if manual { "手动" } else { "自动" };
        let fields = format!(
            "[{mode}] 项目名称={:?} 任务项目ID={:?} 会话ID={:?} 轮次ID={turn:?}",
            p.name(),
            s.task_project_id,
            s.native
        );
        Self {
            turn: turn.into(),
            fields,
            dir: local.join("OneResume/logs"),
        }
    }

    pub fn record(&self, status: &'static str) {
        // Logging is best effort and must never affect delivery or deduplication.
        let _ = self.append(&self.dir, &local_time(), status);
    }

    fn append(&self, dir: &Path, t: &SYSTEMTIME, status: &str) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(filename(t)))?;
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {} [{}]\n",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, self.fields, status
        );
        file.write_all(line.as_bytes())
    }
}
