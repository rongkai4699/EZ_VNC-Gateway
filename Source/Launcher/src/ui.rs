mod about;
mod theme;

use crate::{
    app::*,
    language::{self, t},
    manager,
};
use std::{
    os::windows::process::CommandExt,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        LibraryLoader::GetModuleHandleW,
        Services::*,
        Threading::*,
    },
    UI::{
        Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETMARGINS},
        Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
        Shell::*,
        WindowsAndMessaging::*,
    },
};
struct ComScope(bool);
impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
const TOGGLE: usize = 1001;
const DELETE: usize = 1003;
const LOGS: usize = 1004;
const PORT: usize = 1005;
const HOST: usize = 1006;
const ABOUT: usize = 1007;
const DONE: u32 = WM_APP + 1;
const CLIENT_WIDTH: i32 = 444;

struct Presentation {
    running: bool,
    pending: bool,
    label: &'static str,
    action: Option<&'static str>,
}
fn presentation(state: u32) -> Presentation {
    match state {
        SERVICE_RUNNING => Presentation {
            running: true,
            pending: false,
            label: t("● 已啟動", "● Running"),
            action: Some("stop"),
        },
        SERVICE_START_PENDING => Presentation {
            running: false,
            pending: true,
            label: t("啟動中…", "Starting…"),
            action: None,
        },
        SERVICE_STOP_PENDING => Presentation {
            running: true,
            pending: true,
            label: t("停止中…", "Stopping…"),
            action: None,
        },
        SERVICE_STOPPED | 0 => Presentation {
            running: false,
            pending: false,
            label: t("● 已停止", "● Stopped"),
            action: Some("start"),
        },
        _ => Presentation {
            running: false,
            pending: true,
            label: t("狀態變更中…", "Changing status…"),
            action: None,
        },
    }
}
struct Ui {
    spec: AppSpec,
    theme: theme::Theme,
    font: HFONT,
    heading_font: HFONT,
    status_font: HFONT,
    status: HWND,
    port: HWND,
    port_label: HWND,
    host: HWND,
    host_label: HWND,
    language_selector: HWND,
    about: HWND,
    buttons: [HWND; 3],
    busy: bool,
    running: bool,
}
pub fn error_box(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("VNC").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
unsafe fn control(
    parent: HWND,
    class: &str,
    value: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
) -> HWND {
    let handle = CreateWindowExW(
        0,
        wide(class).as_ptr(),
        wide(value).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        id as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(handle, WM_SETFONT, font as usize, 1);
    handle
}
unsafe fn text(hwnd: HWND, value: &str) {
    SetWindowTextW(hwnd, wide(value).as_ptr());
}
fn port_label(spec: &AppSpec) -> &'static str {
    if spec.role == "A" {
        t("隧道連接埠", "Tunnel port")
    } else {
        t("Gateway 連接埠", "Gateway port")
    }
}

unsafe fn network_edit(
    hwnd: HWND,
    label: &str,
    value: &str,
    y: i32,
    id: usize,
    font: HFONT,
) -> (HWND, HWND) {
    let label = control(hwnd, "STATIC", label, 0, 20, y + 3, 130, 26, 0, font);
    let edit = control(
        hwnd,
        "EDIT",
        value,
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        154,
        y,
        CLIENT_WIDTH - 174,
        28,
        id,
        font,
    );
    SendMessageW(edit, EM_SETLIMITTEXT, 253, 0);
    SendMessageW(
        edit,
        EM_SETMARGINS,
        (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
        (6 << 16) | 6,
    );
    (label, edit)
}

unsafe fn edit_value(hwnd: HWND) -> String {
    let mut value = [0u16; 254];
    let read = GetWindowTextW(hwnd, value.as_mut_ptr(), value.len() as i32);
    String::from_utf16_lossy(&value[..read as usize])
}

unsafe fn start_arguments(ui: &Ui) -> Result<Vec<(&'static str, String)>, String> {
    let port = parse_tunnel_port(&edit_value(ui.port))?;
    let mut arguments = vec![("--tunnel-port", port.to_string())];
    if !ui.host.is_null() {
        arguments.push(("--host", crate::host::normalize_host(&edit_value(ui.host))?));
    }
    Ok(arguments)
}

unsafe fn enable_settings(ui: &Ui, enabled: bool) {
    EnableWindow(ui.port, enabled.into());
    if !ui.host.is_null() {
        EnableWindow(ui.host, enabled.into());
    }
}

unsafe fn refresh(ui: &mut Ui) {
    match manager::inspect(&ui.spec) {
        Ok(snapshot) => {
            let view = presentation(snapshot.state);
            ui.running = view.running;
            text(ui.status, view.label);
            text(
                ui.buttons[0],
                if view.running {
                    t("停止", "Stop")
                } else {
                    t("啟動", "Start")
                },
            );
            EnableWindow(ui.buttons[0], if !ui.busy && !view.pending { 1 } else { 0 });
            EnableWindow(
                ui.buttons[1],
                if !ui.busy && !view.pending && snapshot.installed {
                    1
                } else {
                    0
                },
            );
            enable_settings(ui, !ui.busy && !view.pending && !view.running);
            InvalidateRect(ui.status, null(), 1);
        }
        Err(error) => {
            ui.running = false;
            text(ui.status, t("狀態未知", "Status unavailable"));
            text(ui.buttons[0], t("啟動", "Start"));
            EnableWindow(ui.buttons[0], 0);
            EnableWindow(ui.buttons[1], 0);
            enable_settings(ui, false);
            ui.spec.log(&format!("讀取 UI 狀態失敗：{error}"));
            InvalidateRect(ui.status, null(), 1);
        }
    }
}

static OPERATION: AtomicU32 = AtomicU32::new(1);
fn execute(spec: &AppSpec, action: &str, settings: Vec<(&str, String)>) -> ActionResult {
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64;
    let id = format!(
        "{micros:016x}{:08x}{:08x}",
        std::process::id(),
        OPERATION.fetch_add(1, Ordering::SeqCst)
    );
    let mut args = vec!["--manage", action, "--operation", &id];
    if spec.custom_name {
        args.extend(["--service-name", &spec.name]);
    }
    for (flag, value) in &settings {
        args.extend([*flag, value]);
    }
    let launch: Result<(), String> = if crate::privilege::is_elevated() {
        let mut command = std::process::Command::new(&spec.exe);
        command.args(&args);
        command
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else {
        unsafe {
            let _com = ComScope(CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0);
            let verb = wide("runas");
            let file = wide(&spec.exe);
            // The action, service name, operation ID, and setting value are validated tokens.
            let params = wide(args.join(" "));
            let cwd = wide(&spec.dir);
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = std::mem::size_of_val(&info) as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = params.as_ptr();
            info.lpDirectory = cwd.as_ptr();
            info.nShow = SW_HIDE;
            if ShellExecuteExW(&mut info) == 0 {
                Err(if GetLastError() == 1223 {
                    t(
                        "已取消系統管理員授權，沒有執行此操作",
                        "Administrator authorization was cancelled.",
                    )
                    .into()
                } else {
                    win_error(t(
                        "取得服務管理權限失敗",
                        "Could not request service management privileges",
                    ))
                })
            } else {
                let wait = WaitForSingleObject(info.hProcess, 120000);
                CloseHandle(info.hProcess);
                if wait == WAIT_TIMEOUT {
                    Err(t(
                        "服務管理操作仍在執行，請稍候並查看狀態",
                        "The service operation is still running. Check its status shortly.",
                    )
                    .into())
                } else {
                    Ok(())
                }
            }
        }
    };
    if let Err(message) = launch {
        return ActionResult { ok: false, message };
    }
    match std::fs::read(spec.operation_file(&id))
        .ok()
        .and_then(|s| serde_json::from_slice::<ActionResult>(&s).ok())
    {
        Some(result) => {
            let _ = std::fs::remove_file(spec.operation_file(&id));
            result
        }
        None => ActionResult {
            ok: false,
            message: t(
                "未收到管理操作結果，請檢查資料夾權限及服務日誌",
                "No result from the service helper. Check folder permissions and logs.",
            )
            .into(),
        },
    }
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui;
    if data.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ui = &mut *data;
    match msg {
        WM_CREATE => {
            ui.font = CreateFontW(
                -17,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            ui.heading_font = CreateFontW(
                -22,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            ui.status_font = CreateFontW(
                -30,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            );
            control(
                hwnd,
                "STATIC",
                &ui.spec.title,
                0,
                20,
                16,
                198,
                32,
                0,
                ui.heading_font,
            );
            ui.language_selector = control(
                hwnd,
                "COMBOBOX",
                "",
                WS_TABSTOP | (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32,
                214,
                16,
                126,
                128,
                language::SELECTOR_ID,
                ui.font,
            );
            theme::combo(ui.language_selector);
            language::initialize_selector(ui.language_selector);
            ui.about = control(
                hwnd,
                "BUTTON",
                t("關於", "About"),
                WS_TABSTOP | BS_OWNERDRAW as u32,
                348,
                16,
                76,
                30,
                ABOUT,
                ui.font,
            );
            let agent = ui.spec.role == "B";
            let offset = if agent { 72 } else { 36 };
            if agent {
                (ui.host_label, ui.host) = network_edit(
                    hwnd,
                    t("主機", "Host"),
                    ui.spec.config["AHost"].as_str().unwrap_or(""),
                    61,
                    HOST,
                    ui.font,
                );
            }
            (ui.port_label, ui.port) = network_edit(
                hwnd,
                port_label(&ui.spec),
                &ui.spec.tunnel_port_text(),
                if agent { 97 } else { 61 },
                PORT,
                ui.font,
            );
            ui.status = control(
                hwnd,
                "STATIC",
                t("● 已停止", "● Stopped"),
                0x00000001, // SS_CENTER
                20,
                78 + offset,
                CLIENT_WIDTH - 40,
                44,
                0,
                ui.status_font,
            );
            ui.buttons = [
                control(
                    hwnd,
                    "BUTTON",
                    t("啟動", "Start"),
                    WS_TABSTOP | BS_OWNERDRAW as u32,
                    20,
                    164 + offset,
                    116,
                    36,
                    TOGGLE,
                    ui.font,
                ),
                control(
                    hwnd,
                    "BUTTON",
                    t("刪除服務", "Delete service"),
                    WS_TABSTOP | BS_OWNERDRAW as u32,
                    148,
                    164 + offset,
                    148,
                    36,
                    DELETE,
                    ui.font,
                ),
                control(
                    hwnd,
                    "BUTTON",
                    t("Log", "Logs"),
                    WS_TABSTOP | BS_OWNERDRAW as u32,
                    308,
                    164 + offset,
                    116,
                    36,
                    LOGS,
                    ui.font,
                ),
            ];
            refresh(ui);
            SetTimer(hwnd, 1, 1000, None);
            0
        }
        WM_ERASEBKGND => {
            ui.theme.erase(hwnd, wparam as HDC, &[ui.port, ui.host]);
            1
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let control = lparam as HWND;
            let input = msg == WM_CTLCOLORLISTBOX || control == ui.port || control == ui.host;
            if control == ui.status {
                let color = if ui.running { theme::GREEN } else { theme::RED };
                ui.theme.color(wparam as HDC, false, color)
            } else {
                theme::control_color(
                    &ui.theme,
                    wparam as HDC,
                    input,
                    !input || IsWindowEnabled(control) != 0,
                )
            }
        }
        WM_DRAWITEM => {
            let item = &*(lparam as *const DRAWITEMSTRUCT);
            if theme::draw(item, ui.font, item.CtlID as usize == TOGGLE) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER => {
            refresh(ui);
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xffff;
            if id == language::SELECTOR_ID && (wparam >> 16) as u32 == CBN_SELCHANGE {
                match language::change_selection(&ui.spec.dir, ui.language_selector) {
                    Ok(true) => {
                        text(ui.port_label, port_label(&ui.spec));
                        if !ui.host_label.is_null() {
                            text(ui.host_label, t("主機", "Host"));
                        }
                        text(ui.buttons[1], t("刪除服務", "Delete service"));
                        text(ui.buttons[2], t("Log", "Logs"));
                        text(ui.about, t("關於", "About"));
                        InvalidateRect(ui.about, null(), 1);
                        refresh(ui);
                    }
                    Ok(false) => {}
                    Err(error) => error_box(&format!(
                        "{} {error}",
                        t("無法儲存語言設定。", "Could not save the display language.")
                    )),
                }
                return 0;
            }
            if id == ABOUT && (wparam >> 16) as u32 == BN_CLICKED {
                let product = ui.spec.title.clone();
                if !about::show(
                    hwnd,
                    &product,
                    about::Theme {
                        background: theme::BACKGROUND,
                        input: theme::INPUT,
                        text: theme::TEXT,
                        frame: theme::window,
                        button: |item, font| {
                            theme::draw(item, font, true);
                        },
                    },
                ) {
                    error_box(t(
                        "無法開啟關於視窗。",
                        "Could not open the About dialog.",
                    ));
                }
                return 0;
            }
            if id == LOGS {
                let path = ui.spec.dir.join("Logs");
                if let Err(error) = std::fs::create_dir_all(&path) {
                    error_box(&error.to_string());
                    return 0;
                }
                ShellExecuteW(
                    hwnd,
                    wide("open").as_ptr(),
                    wide(path).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
                return 0;
            }
            if ui.busy {
                return 0;
            }
            let action = match id {
                TOGGLE => match manager::inspect(&ui.spec) {
                    Ok(snapshot) => match presentation(snapshot.state).action {
                        Some(action) => action,
                        None => {
                            refresh(ui);
                            return 0;
                        }
                    },
                    Err(error) => {
                        error_box(&error);
                        return 0;
                    }
                },
                DELETE => "delete",
                _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
            };
            let settings = if action == "start" {
                match start_arguments(ui) {
                    Ok(settings) => settings,
                    Err(error) => {
                        error_box(&error);
                        return 0;
                    }
                }
            } else {
                Vec::new()
            };
            ui.busy = true;
            enable_settings(ui, false);
            EnableWindow(ui.buttons[0], 0);
            EnableWindow(ui.buttons[1], 0);
            text(
                ui.status,
                match action {
                    "start" => t("啟動中…", "Starting…"),
                    "stop" => t("停止中…", "Stopping…"),
                    _ => t("停止中…", "Stopping…"),
                },
            );
            let spec = ui.spec.clone();
            let window = hwnd as isize;
            let language = language::current();
            std::thread::spawn(move || {
                language::set_current(language);
                let result = Box::new(execute(&spec, action, settings));
                let p = Box::into_raw(result);
                unsafe {
                    if PostMessageW(window as HWND, DONE, 0, p as isize) == 0 {
                        drop(Box::from_raw(p));
                    }
                }
            });
            0
        }
        DONE => {
            let result = Box::from_raw(lparam as *mut ActionResult);
            ui.busy = false;
            if result.ok {
                if let Ok(config) = read_json(&ui.spec.dir.join("config.json")) {
                    ui.spec.config = config;
                    text(ui.port, &ui.spec.tunnel_port_text());
                    if !ui.host.is_null() {
                        text(ui.host, ui.spec.config["AHost"].as_str().unwrap_or(""));
                    }
                }
            }
            ui.spec.log(&format!("UI 操作結果：{}", result.message));
            refresh(ui);
            if !result.ok {
                error_box(&result.message);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let owned = Box::from_raw(data);
            DeleteObject(owned.font);
            DeleteObject(owned.heading_font);
            DeleteObject(owned.status_font);
            drop(owned);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
pub fn run(spec: AppSpec) -> Result<(), String> {
    unsafe {
        SetProcessDPIAware();
        let class = wide("VncRustServiceLauncher");
        let instance = GetModuleHandleW(null());
        let icon = |width, height| {
            LoadImageW(instance, 1usize as _, IMAGE_ICON, width, height, LR_SHARED) as HICON
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon(GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(win_error(t(
                "註冊視窗類別失敗",
                "Could not register the window class",
            )));
        }
        let title = wide(&spec.title);
        let client_height = if spec.role == "B" { 298 } else { 262 };
        let state = Box::new(Ui {
            spec,
            theme: theme::Theme::new(),
            font: null_mut(),
            heading_font: null_mut(),
            status_font: null_mut(),
            status: null_mut(),
            port: null_mut(),
            port_label: null_mut(),
            host: null_mut(),
            host_label: null_mut(),
            language_selector: null_mut(),
            about: null_mut(),
            buttons: [null_mut(); 3],
            busy: false,
            running: false,
        });
        let ptr = Box::into_raw(state);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: CLIENT_WIDTH,
            bottom: client_height,
        };
        AdjustWindowRectEx(&mut rect, style, 0, 0);
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            instance,
            ptr as *const _,
        );
        if window.is_null() {
            drop(Box::from_raw(ptr));
            return Err(win_error("建立控制台失敗"));
        }
        theme::window(window);
        ShowWindow(window, SW_SHOWNORMAL);
        UpdateWindow(window);
        let mut message: MSG = std::mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result <= 0 {
                break;
            }
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggle_tracks_real_service_state() {
        assert_eq!(presentation(0).action, Some("start"));
        assert_eq!(presentation(SERVICE_STOPPED).action, Some("start"));
        assert_eq!(presentation(SERVICE_RUNNING).action, Some("stop"));
        assert!(!presentation(SERVICE_STOPPED).running);
        assert!(presentation(SERVICE_RUNNING).running);
    }
    #[test]
    fn transitions_cannot_start_a_second_operation() {
        for state in [SERVICE_START_PENDING, SERVICE_STOP_PENDING] {
            assert!(presentation(state).pending);
            assert!(presentation(state).action.is_none());
        }
    }
}
