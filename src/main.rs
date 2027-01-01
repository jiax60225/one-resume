#![windows_subsystem = "windows"]
mod confirm;
mod engine;
mod model;
mod one;
mod startup;
mod transcript;
use model::*;
use std::{mem::zeroed, ptr::*};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};
mod ui;
use ui::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
const WM_MOUSELEAVE: u32 = 0x02A3;

unsafe fn update_hover(hwnd: HWND, point: Option<POINT>) {
    let changed = app(|a| {
        let next = point.and_then(|p| a.hover_at(p.x * 96 / a.scale, p.y * 96 / a.scale));
        let changed = a.hover != next;
        a.hover = next;
        changed
    });
    if changed {
        InvalidateRect(hwnd, null(), 0);
    }
}
unsafe fn layout(hwnd: HWND) {
    let (w, h) = app(|a| (W * a.scale / 96, a.height() * a.scale / 96));
    let mut r: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        r.right - w - 14,
        (r.bottom - h - 14).max(r.top),
        w,
        h,
        SWP_NOACTIVATE,
    );
    let mut cursor = POINT { x: 0, y: 0 };
    let inside = GetCursorPos(&mut cursor) != 0
        && WindowFromPoint(cursor) == hwnd
        && ScreenToClient(hwnd, &mut cursor) != 0;
    update_hover(hwnd, inside.then_some(cursor));
    InvalidateRect(hwnd, null(), 0);
}
unsafe fn menu(hwnd: HWND) {
    let m = CreatePopupMenu();
    let counts = CreatePopupMenu();
    let n = app(|a| a.prefs.count);
    for i in 1..=5 {
        AppendMenuW(
            counts,
            if n == i { MF_CHECKED } else { 0 },
            i,
            wide(&format!("{} 个项目", i)).as_ptr(),
        );
    }
    AppendMenuW(
        m,
        MF_POPUP,
        counts as usize,
        wide(&format!("默认显示  ·  {n} 个项目")).as_ptr(),
    );
    let limits = CreatePopupMenu();
    let limit = app(|a| a.prefs.limit);
    for i in 1..=5 {
        AppendMenuW(
            limits,
            if limit == i { MF_CHECKED } else { 0 },
            10 + i,
            wide(&format!("{i} 次")).as_ptr(),
        );
    }
    AppendMenuW(
        m,
        MF_POPUP,
        limits as usize,
        wide(&format!("每会话上限  ·  {limit} 次")).as_ptr(),
    );
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(
        m,
        if app(|a| a.prefs.dark) { MF_CHECKED } else { 0 },
        8,
        windows_sys::w!("深色模式"),
    );
    let start = startup::enabled();
    AppendMenuW(
        m,
        match start {
            Ok(true) => MF_CHECKED,
            Ok(false) => 0,
            Err(_) => MF_GRAYED,
        },
        9,
        if start.is_ok() {
            windows_sys::w!("登录时启动到托盘")
        } else {
            windows_sys::w!("登录启动项不可用或路径冲突")
        },
    );
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(m, 0, 6, windows_sys::w!("退出 One Resume"));
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(
        m,
        TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_NONOTIFY,
        p.x,
        p.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(m);
    if id == 6 {
        DestroyWindow(hwnd);
    } else if id == 8 {
        app(|a| a.change(|s| s.dark = !s.dark));
        layout(hwnd);
    } else if id == 9 {
        if let Ok(old) = start {
            let action = if old {
                "移除当前用户的 One Resume 登录启动项，登录后不再自动运行。"
            } else {
                "添加当前用户的 One Resume 登录启动项，登录后在托盘运行并沿用当前监控和续跑设置。"
            };
            if MessageBoxW(
                hwnd,
                wide(&format!("{action}可在此菜单撤销。确认修改？")).as_ptr(),
                windows_sys::w!("登录启动设置"),
                MB_YESNO | MB_DEFBUTTON2,
            ) == IDYES
                && startup::toggle(old).is_err()
            {
                MessageBoxW(
                    hwnd,
                    windows_sys::w!("无法修改启动项，请检查权限或路径。"),
                    windows_sys::w!("One Resume"),
                    MB_ICONERROR,
                );
            }
        }
    } else if (11..=15).contains(&id) {
        let new_limit = (id - 10) as usize;
        if new_limit <= limit
            || app(|a| a.prefs.automatic.is_empty())
            || MessageBoxW(
                hwnd,
                wide(&format!(
                    "提高至 {new_limit} 次会允许已选会话继续尝试，可能消耗额度。确定提高？"
                ))
                .as_ptr(),
                windows_sys::w!("调整自动续跑上限"),
                MB_YESNO | MB_DEFBUTTON2,
            ) == IDYES
        {
            app(|a| a.change(|s| s.limit = new_limit));
            layout(hwnd);
        }
    } else if (1..=5).contains(&id) {
        app(|a| {
            a.change(|s| s.count = id as usize);
            a.all = false;
            a.page = 0;
        });
        layout(hwnd);
    }
}
unsafe fn click(hwnd: HWND, x: i32, y: i32) {
    if y < 49 {
        if x >= 357 {
            ShowWindow(hwnd, SW_HIDE);
        } else if x >= 310 {
            menu(hwnd);
        }
        return;
    }
    let mut enable = None;
    let mut manual = None;
    app(|a| {
        let h = a.height();
        if y < HEADER {
            if x >= 315 {
                a.change(|s| s.paused = !s.paused)
            }
            return;
        }
        if y >= h - FOOTER {
            if x >= 300 {
                a.manual_refresh()
            }
            return;
        }
        if a.can_expand() && y >= h - FOOTER - NAV {
            if x < 250 && a.can_expand() {
                a.all = !a.all;
                a.page = 0;
                a.offset = 0;
            } else if a.all && x >= 335 && a.page * 5 + 5 < a.list.len() {
                a.page += 1
            } else if a.all && (250..335).contains(&x) {
                a.page = a.page.saturating_sub(1)
            }
            return;
        }
        let mut top = HEADER;
        let mut hit = None;
        let mut pin = None;
        for p in a.rows() {
            let expanded = a.open == p.path;
            if y < top + PROJECT {
                if pin_hit(x, y - top) {
                    pin = Some(p.path.clone());
                    break;
                }
                hit = Some((
                    p.path.clone(),
                    expanded,
                    false,
                    a.sessions(p).count(),
                    (333..386).contains(&x) && (10..47).contains(&(y - top)),
                ));
                break;
            }
            top += PROJECT;
            let detail = a.detail_height(p);
            if y < top + detail {
                let rel = y - top;
                if let Some(row) = resume_index(expanded, x, rel) {
                    let index = row + if expanded { a.offset } else { 0 };
                    if let Some(session) = a.sessions(p).nth(index) {
                        if let Some(engine::Notice::Manual(target)) =
                            engine::notes().get(&session.id)
                        {
                            if target.path == p.path && target.native == session.native {
                                manual = Some((target.clone(), p.caption(session)));
                                return;
                            }
                        }
                    }
                }
                if !expanded {
                    hit = Some((p.path.clone(), false, false, 0, false));
                } else if rel < PATH_ROW {
                    hit = Some((p.path.clone(), true, true, a.sessions(p).count(), false));
                }
                break;
            }
            top += detail;
        }
        if let Some(path) = pin {
            a.change(|s| s.pinned = (s.pinned.as_ref() != Some(&path)).then_some(path));
        } else if let Some((path, expanded, detail, len, toggle)) = hit {
            if detail {
                if x > 300 && len > 2 {
                    a.offset = if a.offset + 2 < len { a.offset + 2 } else { 0 }
                }
            } else if toggle {
                if a.prefs.automatic.contains(&path) {
                    a.change(|s| {
                        s.enabled.remove(&path);
                        s.automatic.remove(&path);
                    });
                } else {
                    enable = Some(path)
                }
            } else {
                a.open = if expanded { String::new() } else { path };
                a.offset = 0;
            }
        }
    });
    if let Some(path) = enable {
        let limit = app(|a| a.prefs.limit);
        let text=format!("为项目 {path} 开启自动续跑？\n\n当前及新建的 Codex 会话发生额度中断后，将在额度恢复时继续原任务。可能消耗额度并按原权限修改文件。每会话累计最多 {limit} 次。历史中断需手动续跑。");
        if MessageBoxW(
            hwnd,
            wide(&text).as_ptr(),
            windows_sys::w!("开启项目自动续跑"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
        {
            app(|a| {
                a.change(|s| {
                    s.enabled.insert(path.clone());
                    s.automatic.insert(path);
                })
            });
        }
    }
    if let Some((target, caption)) = manual {
        if confirm::show(hwnd, &caption, &target.path, &target.native, &target.turn)
            && !engine::request(target)
        {
            MessageBoxW(
                hwnd,
                windows_sys::w!("会话已变更或有请求正在处理，请刷新后核对。"),
                windows_sys::w!("未发送"),
                MB_ICONWARNING,
            );
        }
    }
    layout(hwnd);
}
unsafe fn app_icon(size: i32) -> HICON {
    LoadImageW(
        GetModuleHandleW(null()),
        1usize as _,
        IMAGE_ICON,
        size,
        size,
        LR_DEFAULTCOLOR,
    )
}
unsafe fn tray(hwnd: HWND, op: u32) -> bool {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY;
    data.hIcon = app_icon(GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd)));
    let tip = wide(concat!(
        "One Resume ",
        env!("CARGO_PKG_VERSION"),
        " · Codex"
    ));
    data.szTip[..tip.len()].copy_from_slice(&tip);
    let result = Shell_NotifyIconW(op, &data) != 0;
    DestroyIcon(data.hIcon);
    result
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static RECREATE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    if msg >= 0xc000
        && msg
            == *RECREATE.get_or_init(|| RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")))
    {
        if !tray(hwnd, NIM_ADD) {
            ShowWindow(hwnd, SW_SHOW);
        }
        return 0;
    }
    match msg {
        WM_PAINT | WM_PRINTCLIENT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                w as HDC
            };
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let mem = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
            let old = SelectObject(mem, bitmap);
            app(|a| Canvas(mem, a.scale, a.prefs.dark).draw(a));
            BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bitmap);
            DeleteDC(mem);
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
        }
        WM_MOUSEMOVE => {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            });
            update_hover(
                hwnd,
                Some(POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                }),
            );
        }
        WM_MOUSELEAVE => update_hover(hwnd, None),
        WM_LBUTTONUP => {
            let dpi = app(|a| a.scale);
            click(
                hwnd,
                (l as i32 & 65535) * 96 / dpi,
                ((l >> 16) as i32 & 65535) * 96 / dpi,
            );
        }
        WM_TIMER => {
            if w == 2 {
                if IsWindowVisible(hwnd) != 0 {
                    InvalidateRect(hwnd, null(), 0);
                    if let Some(id) = engine::take_failure() {
                        let message = format!(
                            "无法读取 One，未发送续跑指令。请恢复连接后重试。\n\n会话 ID：{id}"
                        );
                        MessageBoxW(
                            hwnd,
                            wide(&message).as_ptr(),
                            windows_sys::w!("核对失败"),
                            MB_ICONWARNING,
                        );
                    }
                }
                return 0;
            }
            if IsWindowVisible(hwnd) != 0 {
                app(|a| a.refresh());
                layout(hwnd);
            }
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
        }
        WM_DESTROY => {
            tray(hwnd, NIM_DELETE);
            PostQuitMessage(0);
        }
        TRAY => match l as u32 {
            WM_LBUTTONUP => {
                if IsWindowVisible(hwnd) != 0 {
                    ShowWindow(hwnd, SW_HIDE);
                } else {
                    app(|a| a.refresh());
                    layout(hwnd);
                    ShowWindow(hwnd, SW_SHOW);
                    SetForegroundWindow(hwnd);
                }
            }
            WM_RBUTTONUP => menu(hwnd),
            _ => {}
        },
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = windows_sys::w!("OneResumeCodexWindow");
        let existing = FindWindowW(class, null());
        if !existing.is_null() {
            ShowWindow(existing, SW_SHOW);
            SetForegroundWindow(existing);
            return;
        }
        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.hInstance = instance;
        wc.hIcon = LoadIconW(instance, 1usize as _);
        wc.lpszClassName = class;
        wc.lpfnWndProc = Some(procedure);
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.style = CS_DROPSHADOW;
        RegisterClassW(&wc);
        app(|a| {
            a.scale = 96;
            match Settings::load() {
                Ok(s) => a.prefs = s,
                Err(_) => a.settings_error = true,
            };
            a.refresh()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            windows_sys::w!("One Resume"),
            WS_POPUP,
            0,
            0,
            W,
            400,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        app(|a| a.scale = GetDpiForWindow(hwnd).max(96) as i32);
        layout(hwnd);
        if !tray(hwnd, NIM_ADD) {
            MessageBoxW(hwnd, windows_sys::w!("无法创建托盘图标"), class, MB_OK);
            return;
        }
        SetTimer(hwnd, 1, 5000, None);
        SetTimer(hwnd, 2, 1000, None);
        app(|a| engine::start(&a.prefs));
        if !std::env::args_os().any(|a| a == "--tray") {
            ShowWindow(hwnd, SW_SHOW);
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
