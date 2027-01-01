use super::*;
const RESUME: i32 = 100;

#[repr(C, align(4))]
struct Template {
    header: DLGTEMPLATE,
    // Default menu, dialog class and empty title.
    extra: [u16; 3],
}

struct Details<'a> {
    caption: &'a str,
    path: &'a str,
    session: &'a str,
    turn: &'a str,
    font: HFONT,
    heading: HFONT,
}

pub(super) unsafe fn show(
    owner: HWND,
    caption: &str,
    path: &str,
    session: &str,
    turn: &str,
) -> bool {
    let template = Template {
        header: DLGTEMPLATE {
            style: WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_MODALFRAME | DS_CENTER) as u32,
            dwExtendedStyle: 0,
            cdit: 0,
            x: 0,
            y: 0,
            cx: 260,
            cy: 140,
        },
        extra: [0; 3],
    };
    let mut details = Details {
        caption,
        path,
        session,
        turn,
        font: null_mut(),
        heading: null_mut(),
    };
    let result = DialogBoxIndirectParamW(
        GetModuleHandleW(null()),
        &template.header,
        owner,
        Some(dialog),
        &mut details as *mut _ as isize,
    );
    DeleteObject(details.font);
    DeleteObject(details.heading);
    result == RESUME as isize
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            let d = &mut *(l as *mut Details);
            SetWindowTextW(hwnd, windows_sys::w!("One Resume"));
            let dpi = GetDpiForWindow(hwnd);
            let px = |v: i32| v * dpi as i32 / 96;
            let mut r = RECT {
                left: 0,
                top: 0,
                right: px(460),
                bottom: px(266),
            };
            AdjustWindowRectExForDpi(
                &mut r,
                GetWindowLongW(hwnd, GWL_STYLE) as _,
                0,
                GetWindowLongW(hwnd, GWL_EXSTYLE) as _,
                dpi,
            );
            let mut area: RECT = zeroed();
            GetWindowRect(hwnd, &mut area);
            let width = r.right - r.left;
            let height = r.bottom - r.top;
            SetWindowPos(
                hwnd,
                null_mut(),
                (area.left + area.right - width) / 2,
                (area.top + area.bottom - height) / 2,
                width,
                height,
                SWP_NOZORDER,
            );
            let font = |size, weight| {
                CreateFontW(
                    -px(size),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    windows_sys::w!("Microsoft YaHei UI"),
                )
            };
            d.font = font(14, 400);
            d.heading = font(19, 650);
            let add = |class, style, id: i32, x, y, width, height, text: &str, font: HFONT| {
                let child = CreateWindowExW(
                    0,
                    class,
                    wide(text).as_ptr(),
                    WS_CHILD | WS_VISIBLE | style,
                    px(x),
                    px(y),
                    px(width),
                    px(height),
                    hwnd,
                    id as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
                SendMessageW(child, WM_SETFONT, font as _, 0);
                child
            };
            let label = |id, x, y, width, text: &str, font| {
                add(
                    windows_sys::w!("STATIC"),
                    0x80 | 0x4000, /* SS_NOPREFIX | SS_ENDELLIPSIS */
                    id,
                    x,
                    y,
                    width,
                    27,
                    text,
                    font,
                )
            };
            label(10, 24, 17, 412, "继续这个会话？", d.heading);
            for (i, (key, value)) in [
                ("标题", d.caption),
                ("项目", d.path),
                ("会话 ID", d.session),
                ("轮次 ID", d.turn),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 60 + i as i32 * 26;
                label(11 + i as i32, 24, y, 65, key, d.font);
                add(
                    windows_sys::w!("EDIT"),
                    (ES_READONLY | ES_AUTOHSCROLL) as u32 | WS_TABSTOP,
                    20 + i as i32,
                    96,
                    y,
                    340,
                    23,
                    value,
                    d.font,
                );
            }
            label(
                15,
                24,
                176,
                412,
                "本次续跑计入次数上限，不影响项目自动续跑开关。",
                d.font,
            );
            let cancel = add(
                windows_sys::w!("BUTTON"),
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                IDCANCEL,
                244,
                214,
                88,
                32,
                "取消",
                d.font,
            );
            add(
                windows_sys::w!("BUTTON"),
                WS_TABSTOP,
                RESUME,
                342,
                214,
                94,
                32,
                "立即续跑",
                d.font,
            );
            SendMessageW(hwnd, DM_SETDEFID, IDCANCEL as _, 0);
            PostMessageW(hwnd, WM_NEXTDLGCTL, cancel as _, 1);
            return 0;
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => {
            let id = GetDlgCtrlID(l as HWND);
            SetTextColor(
                w as HDC,
                match id {
                    11..=14 => MUTED,
                    10 => BLUE,
                    _ => INK,
                },
            );
            SetBkColor(w as HDC, WHITE);
            return GetStockObject(WHITE_BRUSH) as isize;
        }
        WM_COMMAND if matches!(w as u16 as i32, RESUME | IDCANCEL) => {
            EndDialog(hwnd, w as u16 as isize);
        }
        WM_CLOSE => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        _ => return 0,
    }
    1
}

#[test]
#[ignore]
fn preview_dialog() {
    unsafe {
        assert!(!show(
            null_mut(),
            "2",
            r"D:\projects\example-agent",
            "01234567-89ab-4cde-8abc-0123456789ab",
            "12345678-abcd-4321-8765-0123456789ab"
        ));
    }
}
