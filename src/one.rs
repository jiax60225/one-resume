use crate::model::{Project, Session};
use std::{
    env,
    ffi::{c_char, c_void, CStr, CString},
    path::{Path, PathBuf},
    ptr::*,
};
use windows_sys::Win32::System::LibraryLoader::*;
type Ptr = *mut c_void;
type Text = *const c_char;
type Callback = unsafe extern "C" fn(Ptr, i32, *mut Text, *mut Text) -> i32;

// Keep projects with closed Codex sessions, but count only open terminals.
const SQL:&str="SELECT DISTINCT p.project_path, CASE WHEN t.managed_session_id IS NOT NULL THEN s.session_id END, CASE WHEN t.managed_session_id IS NOT NULL THEN s.session_status END
,CASE WHEN t.managed_session_id IS NOT NULL THEN s.native_session_id END,
 CASE WHEN t.managed_session_id IS NOT NULL THEN s.transcript_locator END,
 CASE WHEN t.managed_session_id IS NOT NULL THEN task.title END,
 CASE WHEN t.managed_session_id IS NOT NULL THEN COALESCE(NULLIF(s.last_active_at,''),s.created_at) END,
 CASE WHEN t.managed_session_id IS NOT NULL THEN p.task_project_id END
FROM task_projects p JOIN task_sessions s ON s.task_id=p.task_id
LEFT JOIN tasks task ON task.task_id=s.task_id
LEFT JOIN terminal_bindings t ON t.task_id=s.task_id AND t.managed_session_id=s.session_id
AND t.state='running' AND t.closed_at IS NULL AND s.closed_at IS NULL AND s.session_status!='closed'
WHERE p.is_primary=1 AND p.project_path<>'' AND s.native_agent_type='codex'
ORDER BY 1 COLLATE NOCASE,2";

unsafe extern "C" fn row(data: Ptr, n: i32, values: *mut Text, _: *mut Text) -> i32 {
    if n != 8 {
        return 1;
    }
    let text = |i| {
        let p = *values.add(i);
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    let list = &mut *(data as *mut Vec<Project>);
    let path = text(0);
    if list
        .last()
        .is_none_or(|p| !p.path.eq_ignore_ascii_case(&path))
    {
        list.push(Project {
            path,
            ..Default::default()
        })
    }
    let id = text(1);
    if !id.is_empty() {
        let title = text(5).split_whitespace().collect::<Vec<_>>().join(" ");
        list.last_mut().unwrap().sessions.push(Session {
            task_project_id: text(7),
            title: if title.is_empty() {
                "未命名会话".to_owned()
            } else {
                title
            },
            activity: text(6),
            id,
            status: text(2),
            native: text(3),
            log: text(4),
        });
    }
    0
}
pub fn read() -> Result<Vec<Project>, ()> {
    let base = env::var_os("ONE_DATA_DIR")
        .filter(|x| !x.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("APPDATA").map(|p| PathBuf::from(p).join("One")))
        .ok_or(())?;
    query(&base.join("one.db"))
}
fn query(path: &Path) -> Result<Vec<Project>, ()> {
    let file = CString::new(path.to_str().ok_or(())?).map_err(|_| ())?;
    unsafe {
        let lib = LoadLibraryExW(
            windows_sys::w!("winsqlite3.dll"),
            null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if lib.is_null() {
            return Err(());
        }
        let result = (|| {
            macro_rules! api {
                ($name:literal,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(lib, concat!($name, "\0").as_ptr()).ok_or(())?,
                    )
                };
            }
            let open = api!(
                "sqlite3_open_v2",
                unsafe extern "C" fn(Text, *mut Ptr, i32, Text) -> i32
            );
            let exec = api!(
                "sqlite3_exec",
                unsafe extern "C" fn(Ptr, Text, Callback, Ptr, *mut Text) -> i32
            );
            let close = api!("sqlite3_close", unsafe extern "C" fn(Ptr) -> i32);
            let mut db = null_mut();
            let mut projects: Vec<Project> = vec![];
            let mut rc = open(file.as_ptr(), &mut db, 1, null()); // SQLITE_OPEN_READONLY
            if rc == 0 {
                rc = exec(
                    db,
                    CString::new(SQL).unwrap().as_ptr(),
                    row,
                    (&mut projects as *mut Vec<Project>).cast(),
                    null_mut(),
                );
            }
            if !db.is_null() {
                close(db);
            }
            if rc == 0 {
                Ok(projects)
            } else {
                Err(())
            }
        })();
        windows_sys::Win32::Foundation::FreeLibrary(lib);
        result
    }
}
#[test]
fn missing_db_is_not_created() {
    let p = Path::new("target/nonexistent-one-resume.db");
    assert!(query(p).is_err());
    assert!(!p.exists())
}
#[test]
fn local_read() {
    if std::env::var_os("ONE_RESUME_CHECK").is_some() {
        let p = read().unwrap();
        println!(
            "projects={} sessions={}",
            p.len(),
            p.iter().map(|x| x.sessions.len()).sum::<usize>()
        );
    }
}
