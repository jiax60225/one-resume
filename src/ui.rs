use crate::{model::*, one};
use std::cell::RefCell;
use std::{collections::HashSet, time::Instant};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
pub(super) const W: i32 = 408;
pub(super) const HEADER: i32 = 88;
pub(super) const PROJECT: i32 = 64;
const PIN_X: i32 = 296;
const PIN_W: i32 = 30;
pub(super) fn pin_hit(x: i32, y: i32) -> bool {
    (PIN_X..PIN_X + PIN_W).contains(&x) && (14..42).contains(&y)
}
pub(super) const PATH_ROW: i32 = 28;
pub(super) const SESSION_ROW: i32 = 34;
pub(super) const FOOTER: i32 = 46;
pub(super) const NAV: i32 = 38;
pub(super) const RESUME_X: i32 = 302;
pub(super) const RESUME_W: i32 = 76;
pub(super) fn resume_index(open: bool, x: i32, rel: i32) -> Option<usize> {
    let y = rel - if open { PATH_ROW } else { 0 };
    let rows = if open { 2 } else { 1 };
    ((RESUME_X..RESUME_X + RESUME_W).contains(&x)
        && (0..rows * SESSION_ROW).contains(&y)
        && (4..30).contains(&(y % SESSION_ROW)))
    .then_some((y / SESSION_ROW) as usize)
}

#[test]
fn resume_only_inside_visible_button() {
    assert_eq!(resume_index(false, 302, 4), Some(0));
    assert_eq!(resume_index(false, 378, 4), None);
    assert_eq!(resume_index(false, 320, 30), None);
    assert_eq!(resume_index(true, 320, 24), None);
    assert_eq!(resume_index(true, 320, 32), Some(0));
    assert_eq!(resume_index(true, 320, 62), None);
    assert_eq!(resume_index(true, 320, 66), Some(1));
    assert_eq!(resume_index(true, 320, 100), None);
}
pub(super) const BLUE: u32 = 0xd86719;
pub(super) const INK: u32 = 0x39281b;
pub(super) const MUTED: u32 = 0x806d5b;
pub(super) const TRAY: u32 = WM_APP + 1;
pub(super) const WHITE: u32 = 0xffffff;
pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[derive(Default)]
pub(super) struct App {
    pub(super) list: Vec<Project>,
    pub(super) prefs: Settings,
    pub(super) all: bool,
    pub(super) page: usize,
    pub(super) open: String,
    pub(super) offset: usize,
    pub(super) online: bool,
    pub(super) settings_error: bool,
    save_error: Option<&'static str>,
    pub(super) scale: i32,
    pub(super) hover: Option<(i32, bool)>,
    attention: HashSet<String>,
    feedback: Option<(Instant, bool)>,
}
thread_local! {static APP:RefCell<App>=RefCell::new(App::default());}
pub(super) fn app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|v| f(&mut v.borrow_mut()))
}
impl App {
    // Card top and whether the pointer is directly over its pin.
    pub(super) fn hover_at(&self, x: i32, y: i32) -> Option<(i32, bool)> {
        if !(12..396).contains(&x) {
            return None;
        }
        let mut top = HEADER;
        for p in self.rows() {
            let height = PROJECT + self.detail_height(p);
            if (top..top + height - 8).contains(&y) {
                return Some((top, pin_hit(x, y - top)));
            }
            top += height;
        }
        None
    }
    pub(super) fn refresh(&mut self) {
        match one::read() {
            Ok(list) => {
                self.list = list;
                self.order();
                self.online = true
            }
            Err(_) => {
                self.online = false;
                self.list.clear()
            }
        }
        self.page = self.page.min(self.list.len().saturating_sub(1) / 5);
        if !self
            .list
            .iter()
            .any(|p| p.path == self.open && self.sessions(p).count() > self.offset)
        {
            self.offset = 0;
        }
    }
    pub(super) fn manual_refresh(&mut self) {
        self.refresh();
        self.feedback = Some((Instant::now(), self.online));
    }
    fn refresh_label(&self) -> &'static str {
        match self.feedback {
            Some((t, ok)) if t.elapsed().as_secs() < 3 => {
                if ok {
                    "已刷新"
                } else {
                    "刷新失败"
                }
            }
            _ => "刷新",
        }
    }
    fn order(&mut self) {
        use crate::engine::Notice;
        self.attention = crate::engine::notes()
            .into_iter()
            .filter_map(|(id, n)| match n {
                Notice::Wait(..)
                | Notice::Manual(_)
                | Notice::Text(
                    "已投递，待确认"
                    | "请手动确认额度"
                    | "未确认，请检查"
                    | "额度待核对"
                    | "已达续跑上限",
                ) => Some(id),
                _ => None,
            })
            .collect();
        let rank = |s: &Session| {
            if s.running() {
                0
            } else if self.attention.contains(&s.id) {
                1
            } else if s.idle() {
                3
            } else {
                2
            }
        };
        for p in &mut self.list {
            p.sessions.sort_by(|a, b| {
                b.activity
                    .cmp(&a.activity)
                    .then_with(|| rank(a).cmp(&rank(b)))
            });
        }
        self.list.sort_by_key(|p| {
            let priority = p.sessions.iter().map(rank).min().unwrap_or(3);
            let selected = self.prefs.enabled.contains(&p.path);
            (
                self.prefs.pinned.as_ref() != Some(&p.path),
                priority == 3,
                !selected,
                priority,
                p.name().to_lowercase(),
            )
        });
    }
    pub(super) fn sessions<'a>(&'a self, p: &'a Project) -> impl Iterator<Item = &'a Session> {
        p.sessions
            .iter()
            .filter(|s| self.all || self.attention.contains(&s.id) || !s.idle())
    }
    pub(super) fn can_expand(&self) -> bool {
        if self.list.is_empty() {
            return false;
        }
        self.all
            || self.list.len() > self.prefs.count
            || self
                .list
                .iter()
                .any(|p| p.sessions.is_empty() || self.sessions(p).count() < p.sessions.len())
    }
    pub(super) fn rows(&self) -> impl Iterator<Item = &Project> {
        self.list
            .iter()
            .filter(|p| {
                self.all
                    || self.prefs.pinned.as_ref() == Some(&p.path)
                    || self.sessions(p).next().is_some()
            })
            .skip(if self.all { self.page * 5 } else { 0 })
            .take(if self.all { 5 } else { self.prefs.count })
    }
    pub(super) fn detail_height(&self, p: &Project) -> i32 {
        if p.path == self.open {
            PATH_ROW + SESSION_ROW * self.sessions(p).count().clamp(1, 2) as i32 + 16
        } else if self.sessions(p).next().is_some() {
            SESSION_ROW + 16
        } else {
            0
        }
    }
    pub(super) fn height(&self) -> i32 {
        HEADER
            + FOOTER
            + if self.can_expand() { NAV } else { 0 }
            + self
                .rows()
                .map(|p| PROJECT + self.detail_height(p))
                .sum::<i32>()
                .max(64)
    }
    pub(super) fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        self.change_with(f, Settings::save)
    }
    fn change_with(
        &mut self,
        f: impl FnOnce(&mut Settings),
        save: impl FnOnce(&Settings) -> std::io::Result<()>,
    ) {
        if self.settings_error {
            return;
        }
        let mut s = self.prefs.clone();
        f(&mut s);
        // Only reductions in authorization may take effect before a successful save.
        let stopping = (s.paused || !self.prefs.paused)
            && s.enabled.is_subset(&self.prefs.enabled)
            && s.automatic.is_subset(&self.prefs.automatic)
            && (s.paused != self.prefs.paused
                || s.enabled != self.prefs.enabled
                || s.automatic != self.prefs.automatic);
        if stopping {
            self.apply_settings(s.clone());
        }
        if save(&s).is_err() {
            if stopping {
                self.save_error = Some("本次已停用，重启后可能恢复");
            } else if self.save_error.is_none() {
                self.save_error = Some("保存失败，设置未更改");
            }
            return;
        }
        self.save_error = None;
        if !stopping {
            self.apply_settings(s);
        }
    }
    fn apply_settings(&mut self, s: Settings) {
        if self.prefs.pinned != s.pinned {
            self.page = 0;
        }
        self.prefs = s;
        crate::engine::update(&self.prefs);
        self.order()
    }
}
#[test]
fn failed_save_only_allows_stopping() {
    let mut a = App::default();
    let fail = |_: &Settings| Err(std::io::ErrorKind::PermissionDenied.into());
    a.prefs.enabled.insert("a".into());
    a.prefs.automatic.insert("a".into());
    a.change_with(|s| s.dark = true, fail);
    assert!(!a.prefs.dark);
    a.change_with(
        |s| s.paused = true,
        |s| {
            assert!(s.paused);
            fail(s)
        },
    );
    assert!(a.prefs.paused);
    a.change_with(|s| s.paused = false, fail);
    assert!(a.prefs.paused);
    a.change_with(
        |s| {
            s.enabled.clear();
            s.automatic.clear();
        },
        fail,
    );
    assert!(a.prefs.enabled.is_empty() && a.prefs.automatic.is_empty());
    a.change_with(
        |s| {
            s.enabled.insert("b".into());
            s.automatic.insert("b".into());
        },
        fail,
    );
    assert!(a.prefs.enabled.is_empty() && a.prefs.automatic.is_empty());
    assert!(a.save_error.is_some());
    a.change_with(|s| s.paused = false, |_| Ok(()));
    assert!(!a.prefs.paused && a.save_error.is_none());
}
#[test]
fn newest_visible_session_is_previewed() {
    let mut a = App::default();
    let make = |id: &str, activity: &str, status: &str| Session {
        id: id.into(),
        activity: activity.into(),
        title: "版本发布".into(),
        status: status.into(),
        ..Default::default()
    };
    a.list.push(Project {
        path: "demo".into(),
        sessions: vec![
            make("z", "2027-01-01T12:01:00Z", "thinking"),
            make("a", "2027-01-01T12:02:00Z", "waiting_approval"),
            make("b", "2027-01-01T12:03:00Z", "idle"),
        ],
    });
    a.order();
    let p = &a.list[0];
    assert_eq!(a.detail_height(p), 50);
    assert_eq!(a.sessions(p).next().unwrap().id, "a");
    assert_eq!(p.caption(a.sessions(p).next().unwrap()), "1 · 版本发布");
    a.all = true;
    assert_eq!(a.sessions(p).next().unwrap().id, "b");
    a.open = p.path.clone();
    assert_eq!(a.detail_height(p), 112);
}
#[test]
fn active_first_and_idle_hidden() {
    let mut a = App::default();
    let project = |name: &str, states: &[&str]| Project {
        path: name.into(),
        sessions: states
            .iter()
            .map(|s| Session {
                status: s.to_string(),
                id: s.to_string(),
                ..Default::default()
            })
            .collect(),
    };
    a.list = vec![
        project("a/foo", &["waiting_input"]),
        project("b/foo", &["idle", "tool_running", "waiting_approval"]),
        project("empty", &[]),
        project("quiet", &["idle"]),
        project("other", &["thinking"]),
    ];
    a.prefs
        .enabled
        .extend(["a/foo", "b/foo", "quiet"].map(String::from));
    a.order();
    assert_eq!(
        a.rows().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        ["b/foo", "a/foo"]
    );
    assert_eq!(
        a.sessions(&a.list[0])
            .map(|s| s.label())
            .collect::<Vec<_>>(),
        ["工具执行中", "等待审批"]
    );
    assert_eq!(a.list[1].sessions[0].label(), "等待输入");
    a.prefs.count = 5;
    assert_eq!(a.rows().count(), 3);
    assert!(a.can_expand());
    a.all = true;
    assert_eq!(a.rows().count(), 5);
    assert_eq!(a.sessions(&a.list[0]).count(), 3);
    a.all = false;
    a.list = vec![project("quiet", &["idle"])];
    assert_eq!(a.rows().count(), 0);
    assert!(a.can_expand());
    a.attention.insert("idle".into());
    assert_eq!(a.rows().count(), 1);
    a.list.clear();
    a.all = true;
    assert!(!a.can_expand());
}
#[test]
fn refresh_result_expires() {
    let mut a = App::default();
    assert_eq!(a.refresh_label(), "刷新");
    a.feedback = Some((Instant::now(), true));
    assert_eq!(a.refresh_label(), "已刷新");
    a.feedback = Some((Instant::now(), false));
    assert_eq!(a.refresh_label(), "刷新失败");
    a.feedback = Some((Instant::now() - std::time::Duration::from_secs(4), true));
    assert_eq!(a.refresh_label(), "刷新");
}
#[test]
fn pinned_project_precedes_active_projects_without_changing_monitoring() {
    let mut a = App::default();
    let running = r"D:\work\demo";
    let quiet = r"D:\other\demo";
    a.list = vec![
        Project {
            path: running.into(),
            sessions: vec![Session {
                status: "running".into(),
                ..Default::default()
            }],
        },
        Project {
            path: quiet.into(),
            sessions: vec![Session {
                status: "idle".into(),
                ..Default::default()
            }],
        },
        Project {
            path: "empty".into(),
            ..Default::default()
        },
    ];
    a.prefs.count = 1;
    a.prefs.enabled.insert(running.into());
    a.prefs.automatic.insert(running.into());
    a.page = 1;
    a.change_with(|s| s.pinned = Some(quiet.into()), |_| Ok(()));
    assert_eq!(a.page, 0);
    a.order();
    assert_eq!(
        a.rows().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        [quiet]
    );
    assert_eq!(a.prefs.enabled, [running.to_owned()].into());
    assert_eq!(a.prefs.automatic, a.prefs.enabled);
    a.change_with(
        |s| s.pinned = Some("empty".into()),
        |_| Err(std::io::ErrorKind::PermissionDenied.into()),
    );
    assert_eq!(a.rows().next().unwrap().path, quiet);
    a.change_with(|s| s.pinned = Some("empty".into()), |_| Ok(()));
    assert_eq!(a.rows().next().unwrap().path, "empty");
    a.change_with(|s| s.pinned = None, |_| Ok(()));
    assert_eq!(a.rows().next().unwrap().path, running);
    assert!(pin_hit(PIN_X, 14));
    assert!(!pin_hit(340, 28));
    assert!(!pin_hit(PIN_X, 42));
}
#[test]
fn hover_covers_only_the_card_and_its_pin() {
    let mut a = App::default();
    a.all = true;
    a.list = vec![
        Project {
            path: "a".into(),
            sessions: vec![Session::default()],
        },
        Project {
            path: "b".into(),
            ..Default::default()
        },
    ];
    let next = HEADER + PROJECT + a.detail_height(&a.list[0]);
    assert_eq!(a.hover_at(50, HEADER - 1), None);
    assert_eq!(a.hover_at(50, HEADER + 20), Some((HEADER, false)));
    assert_eq!(
        a.hover_at(PIN_X, HEADER + PROJECT + 20),
        Some((HEADER, false))
    );
    assert_eq!(a.hover_at(50, next - 1), None);
    assert_eq!(a.hover_at(PIN_X, next + 14), Some((next, true)));
    assert_eq!(a.hover_at(PIN_X + PIN_W, next + 14), Some((next, false)));
    assert_eq!(a.hover_at(345, next + 20), Some((next, false)));
    assert_eq!(a.hover_at(397, next + 20), None);
    assert_eq!(a.hover_at(50, next + PROJECT), None);
}
#[test]
fn list_limit_and_pagination() {
    let mut a = App::default();
    a.list = (0..12)
        .map(|i| Project {
            path: i.to_string(),
            sessions: vec![Session {
                status: "running".into(),
                ..Default::default()
            }],
        })
        .collect();
    assert_eq!(a.rows().count(), 2);
    a.prefs.count = 3;
    assert_eq!(a.rows().count(), 3);
    a.all = true;
    assert_eq!(a.rows().count(), 5);
    a.page = 2;
    assert_eq!(a.rows().next().unwrap().path, "10");
    assert_eq!(a.rows().count(), 2);
}
pub(super) struct Canvas(pub(super) HDC, pub(super) i32, pub(super) bool);
impl Canvas {
    fn color(&self, c: u32) -> u32 {
        if !self.2 {
            return c;
        }
        match c {
            INK => 0xfbf5ef,
            MUTED => 0xcabcae,
            BLUE => 0xffb878,
            0xf4ede7 => 0x493b32,
            0xfff7ef => 0x473526,
            0xfcf9f6 => 0x30251e,
            0x0052a0 => 0x77c8ff,
            0x567b08 | 0x619813 => 0xb0db61,
            0xc6bbb2 => 0x756355,
            0x356cca => 0x668bff,
            _ => c,
        }
    }
    fn px(&self, x: i32) -> i32 {
        x * self.1 / 96
    }
    unsafe fn rect(&self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        let b = CreateSolidBrush(if color == BLUE {
            BLUE
        } else {
            self.color(color)
        });
        if r == 0 {
            let bounds = RECT {
                left: self.px(x),
                top: self.px(y),
                right: self.px(x + w),
                bottom: self.px(y + h),
            };
            FillRect(self.0, &bounds, b);
            DeleteObject(b);
            return;
        }
        let old = SelectObject(self.0, b);
        let pen = SelectObject(self.0, GetStockObject(NULL_PEN));
        RoundRect(
            self.0,
            self.px(x),
            self.px(y),
            self.px(x + w),
            self.px(y + h),
            self.px(2 * r).max(1),
            self.px(2 * r).max(1),
        );
        SelectObject(self.0, pen);
        SelectObject(self.0, old);
        DeleteObject(b);
    }
    unsafe fn text(&self, x: i32, y: i32, w: i32, s: &str, size: i32, color: u32, bold: bool) {
        let face = if s.starts_with('\u{e000}') {
            windows_sys::w!("Segoe MDL2 Assets")
        } else {
            windows_sys::w!("Microsoft YaHei UI")
        };
        let s = s.trim_start_matches('\u{e000}');
        let font = CreateFontW(
            -self.px(size),
            0,
            0,
            0,
            if bold { 650 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            face,
        );
        let old = SelectObject(self.0, font);
        SetTextColor(self.0, self.color(color));
        SetBkMode(self.0, TRANSPARENT as _);
        let mut rc = RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + w),
            bottom: self.px(y + 26),
        };
        DrawTextW(
            self.0,
            wide(s).as_ptr(),
            -1,
            &mut rc,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(self.0, old);
        DeleteObject(font);
    }
    pub(super) unsafe fn draw(&self, a: &App) {
        let h = a.height();
        let card = if self.2 { 0x36291f } else { WHITE };
        self.rect(0, 0, W, h, 0, if self.2 { 0x241a13 } else { 0xfbf8f6 });
        let size = self.px(28);
        let icon = crate::app_icon(size);
        if !icon.is_null() {
            DrawIconEx(
                self.0,
                self.px(18),
                self.px(13),
                icon,
                size,
                size,
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            );
            DestroyIcon(icon);
        }
        self.text(55, 13, 220, "One Resume", 18, INK, true);
        self.text(326, 14, 26, "\u{e000}\u{e713}", 16, MUTED, false);
        self.text(369, 14, 24, "\u{e000}\u{e8bb}", 14, MUTED, false);
        let dot = if a.settings_error || a.save_error.is_some() || !a.online {
            0x356cca
        } else if a.prefs.paused {
            0xc6bbb2
        } else {
            0x619813
        };
        self.rect(20, 60, 8, 8, 4, dot);
        self.text(
            36,
            51,
            258,
            if a.settings_error {
                "设置读写失败，请检查配置"
            } else if let Some(reason) = a.save_error {
                reason
            } else if !a.online {
                "One 数据库不可用"
            } else if a.prefs.paused {
                "监控已暂停"
            } else {
                "One 已连接  ·  Codex CLI"
            },
            14,
            MUTED,
            false,
        );
        self.text(
            332,
            51,
            70,
            if a.prefs.paused {
                "恢复监控"
            } else {
                "全部暂停"
            },
            14,
            BLUE,
            false,
        );
        let notes = crate::engine::notes();
        let mut y = HEADER;
        if a.rows().next().is_none() {
            self.text(
                22,
                HEADER + 18,
                356,
                if a.online && !a.list.is_empty() {
                    "暂无活动任务，空闲项目已隐藏"
                } else if a.online {
                    "暂无 Codex 项目"
                } else {
                    "请先打开 One，稍后点击刷新"
                },
                15,
                MUTED,
                false,
            );
        }
        for p in a.rows() {
            let on = a.prefs.automatic.contains(&p.path);
            let monitored = a.prefs.enabled.contains(&p.path);
            let open = p.path == a.open;
            let detail = a.detail_height(p);
            self.rect(12, y, 384, PROJECT + detail - 8, 12, card);
            self.text(
                24,
                y + 15,
                18,
                if open {
                    "\u{e000}\u{e70d}"
                } else {
                    "\u{e000}\u{e76c}"
                },
                11,
                MUTED,
                false,
            );
            let pinned = a.prefs.pinned.as_ref() == Some(&p.path);
            let on_pin = a.hover == Some((y, true));
            let hint = if pinned { "取消置顶" } else { "置顶" };
            let hint_width = match (on_pin, pinned) {
                (true, true) => 58,
                (true, false) => 32,
                _ => 0,
            };
            let text_width = PIN_X - 52 - hint_width;
            self.text(44, y + 5, text_width, p.name(), 16, INK, true);
            if pinned || on_pin {
                self.rect(
                    PIN_X - hint_width,
                    y + 14,
                    PIN_W + hint_width,
                    28,
                    7,
                    0xfff7ef,
                );
            }
            if on_pin {
                self.text(
                    PIN_X - hint_width + 8,
                    y + 15,
                    hint_width,
                    hint,
                    12,
                    BLUE,
                    false,
                );
            }
            if pinned || a.hover.is_some_and(|(top, _)| top == y) {
                self.text(
                    PIN_X + 7,
                    y + 15,
                    22,
                    "\u{e000}\u{e718}",
                    16,
                    if pinned || on_pin { BLUE } else { MUTED },
                    false,
                );
            }
            let active = monitored && !a.prefs.paused;
            let notice = a
                .sessions(p)
                .filter_map(|s| notes.get(&s.id))
                .min_by_key(|n| match n {
                    crate::engine::Notice::Wait(t, _) => *t,
                    crate::engine::Notice::Manual(_) => 0,
                    _ => u64::MAX,
                });
            let count = a.sessions(p).count();
            let running = a.sessions(p).filter(|s| s.running()).count();
            let status = if count == 0 {
                "暂无活动终端".into()
            } else if running > 0 {
                format!("{running} 个运行中")
            } else {
                format!("{count} 个会话")
            };
            let summary = if !monitored {
                "未开启".into()
            } else if !active {
                "已暂停".into()
            } else if let Some(n) = notice.filter(|_| count > 1) {
                n.label()
            } else if on {
                "自动续跑已开启".into()
            } else {
                "仅监控".into()
            };
            self.text(
                44,
                y + 27,
                text_width,
                &format!("{status}  ·  {summary}"),
                13,
                if active && count > 1 && notice.is_some() {
                    0x0052a0
                } else {
                    MUTED
                },
                false,
            );
            self.rect(
                340,
                y + 18,
                38,
                21,
                11,
                if on && active { BLUE } else { 0xc6bbb2 },
            );
            self.rect(if on { 360 } else { 343 }, y + 21, 15, 15, 8, WHITE);
            y += PROJECT;
            if detail > 0 {
                self.rect(26, y - 5, 352, 1, 0, 0xf4ede7);
                if open {
                    let multiple = a.sessions(p).count() > 2;
                    self.text(
                        30,
                        y + 2,
                        if multiple { 248 } else { 325 },
                        &p.path,
                        12,
                        MUTED,
                        false,
                    );
                    if multiple {
                        self.text(320, y + 2, 66, "下一组", 13, BLUE, false);
                    }
                    if a.sessions(p).next().is_none() {
                        self.text(30, y + 33, 300, "暂无活动会话", 14, MUTED, false);
                    }
                }
                for (i, session) in a
                    .sessions(p)
                    .skip(if open { a.offset } else { 0 })
                    .take(if open { 2 } else { 1 })
                    .enumerate()
                {
                    let row = y + if open {
                        PATH_ROW + i as i32 * SESSION_ROW
                    } else {
                        0
                    };
                    let notice = notes.get(&session.id);
                    let manual = matches!(notice, Some(crate::engine::Notice::Manual(_)));
                    let status = if manual {
                        "额度中断".into()
                    } else {
                        notice
                            .map(|n| n.label())
                            .unwrap_or_else(|| session.label().to_owned())
                    };
                    let end = if manual { 290 } else { 378 };
                    let status_width = status
                        .chars()
                        .map(|ch| if ch.is_ascii() { 9 } else { 14 })
                        .sum::<i32>()
                        .clamp(58, 172);
                    self.text(
                        30,
                        row + 4,
                        end - status_width - 44,
                        &format!("会话  {}", p.caption(session)),
                        13,
                        INK,
                        false,
                    );
                    self.text(
                        end - status_width,
                        row + 4,
                        status_width,
                        &status,
                        13,
                        if notice.is_some() { 0x0052a0 } else { MUTED },
                        false,
                    );
                    if manual {
                        self.rect(RESUME_X, row + 4, RESUME_W, 26, 7, BLUE);
                        self.text(RESUME_X + 12, row + 4, 62, "立即续跑", 13, WHITE, false);
                    }
                }
                y += detail;
            }
        }

        let more = a.can_expand();
        if more {
            self.text(
                20,
                h - FOOTER - 34,
                233,
                &if a.all && a.list.len() <= 5 {
                    "收起".to_owned()
                } else if a.all {
                    format!(
                        "收起  ·  第 {} / {} 页",
                        a.page + 1,
                        a.list.len().div_ceil(5)
                    )
                } else {
                    format!("全部项目（{}）", a.list.len())
                },
                14,
                BLUE,
                false,
            );
        }
        if a.all && a.list.len() > 5 {
            self.text(265, h - FOOTER - 34, 65, "上一页", 13, BLUE, false);
            self.text(341, h - FOOTER - 34, 65, "下一页", 13, BLUE, false);
        }
        self.rect(0, h - FOOTER, W, 1, 0, 0xf4ede7);
        let enabled = a.prefs.automatic.len();
        self.text(
            20,
            h - 36,
            310,
            &format!(
                "自动续跑 {} 个项目  ·  {}",
                enabled,
                if a.prefs.paused {
                    "已暂停".to_owned()
                } else if enabled > 0 {
                    format!("每会话上限 {} 次", a.prefs.limit)
                } else {
                    "点击开关启用".to_owned()
                }
            ),
            13,
            MUTED,
            false,
        );
        let label = a.refresh_label();
        let color = match label {
            "已刷新" => 0x567b08,
            "刷新失败" => 0x356cca,
            _ => BLUE,
        };
        self.rect(307, h - 37, 83, 28, 7, card);
        self.text(
            349 - 7 * label.chars().count() as i32,
            h - 36,
            72,
            label,
            14,
            color,
            true,
        );
    }
}
