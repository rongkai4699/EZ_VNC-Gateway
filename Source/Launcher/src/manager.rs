use crate::app::*;
use crate::language::t;
use serde::Serialize;
use std::{
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::GetLastError, System::Services::*};
struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
fn manager(access: u32) -> Result<Sc, String> {
    let h = unsafe { OpenSCManagerW(null(), null(), access) };
    if h.is_null() {
        Err(win_error(t(
            "開啟服務管理員失敗",
            "Could not open Service Control Manager",
        )))
    } else {
        Ok(Sc(h))
    }
}
fn open(scm: &Sc, name: &str, access: u32) -> Result<Option<Sc>, String> {
    let h = unsafe { OpenServiceW(scm.0, wide(name).as_ptr(), access) };
    if h.is_null() {
        if unsafe { GetLastError() } == 1060 {
            Ok(None)
        } else {
            Err(win_error(t("開啟服務失敗", "Could not open the service")))
        }
    } else {
        Ok(Some(Sc(h)))
    }
}
fn query(service: &Sc) -> Result<SERVICE_STATUS_PROCESS, String> {
    let mut status: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
    let mut bytes = 0;
    let ok = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            &mut status as *mut _ as *mut u8,
            std::mem::size_of_val(&status) as u32,
            &mut bytes,
        )
    };
    if ok == 0 {
        Err(win_error(t(
            "讀取服務狀態失敗",
            "Could not read the service status",
        )))
    } else {
        Ok(status)
    }
}
struct RegisteredConfig {
    path: String,
    start_type: u32,
    local_system: bool,
}

unsafe fn copy_config_string(value: *const u16) -> String {
    if value.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *value.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(value, len))
}

fn registered_config(service: &Sc) -> Result<RegisteredConfig, String> {
    let mut needed = 0;
    unsafe {
        QueryServiceConfigW(service.0, null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        return Err(win_error(t(
            "讀取服務啟動路徑失敗",
            "Could not read the service startup path",
        )));
    }
    let mut memory = vec![
        0usize;
        (needed as usize + std::mem::size_of::<usize>() - 1)
            / std::mem::size_of::<usize>()
    ];
    let ptr = memory.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
    if unsafe { QueryServiceConfigW(service.0, ptr, needed, &mut needed) } == 0 {
        return Err(win_error(t(
            "讀取服務設定失敗",
            "Could not read the service configuration",
        )));
    }
    unsafe {
        let account = copy_config_string((*ptr).lpServiceStartName);
        Ok(RegisteredConfig {
            path: copy_config_string((*ptr).lpBinaryPathName),
            start_type: (*ptr).dwStartType,
            local_system: account.eq_ignore_ascii_case("LocalSystem")
                || account.eq_ignore_ascii_case(r".\LocalSystem")
                || account.eq_ignore_ascii_case(r"NT AUTHORITY\SYSTEM"),
        })
    }
}
pub fn same_command(actual: &str, expected: &str) -> bool {
    actual.trim().eq_ignore_ascii_case(expected.trim())
}
#[derive(Serialize)]
pub struct Snapshot {
    pub installed: bool,
    pub state: u32,
    pub state_text: String,
    pub pid: u32,
    pub registered_path: String,
    pub expected_path: String,
    pub path_correct: bool,
    pub start_type: u32,
    pub auto_start: bool,
    pub local_system: bool,
}
pub fn state_text(state: u32) -> String {
    match state {
        SERVICE_STOPPED => t("已停止", "Stopped"),
        SERVICE_START_PENDING => t("啟動中", "Starting"),
        SERVICE_STOP_PENDING => t("停止中", "Stopping"),
        SERVICE_RUNNING => t("執行中", "Running"),
        SERVICE_PAUSED => t("已暫停", "Paused"),
        _ => t("狀態變更中", "Changing status"),
    }
    .into()
}
pub fn inspect(spec: &AppSpec) -> Result<Snapshot, String> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let expected = spec.command();
    if let Some(service) = open(
        &scm,
        &spec.name,
        SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
    )? {
        let status = query(&service)?;
        let config = registered_config(&service)?;
        Ok(Snapshot {
            installed: true,
            start_type: config.start_type,
            auto_start: config.start_type == SERVICE_AUTO_START,
            local_system: config.local_system,
            state: status.dwCurrentState,
            state_text: state_text(status.dwCurrentState),
            pid: status.dwProcessId,
            path_correct: same_command(&config.path, &expected),
            registered_path: config.path,
            expected_path: expected,
        })
    } else {
        Ok(Snapshot {
            installed: false,
            start_type: 0,
            auto_start: false,
            local_system: false,
            state: 0,
            state_text: t("尚未註冊", "Not registered").into(),
            pid: 0,
            registered_path: String::new(),
            expected_path: expected,
            path_correct: false,
        })
    }
}
fn wait_state(service: &Sc, desired: u32, seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let s = query(service)?;
        if s.dwCurrentState == desired {
            return Ok(());
        }
        if desired == SERVICE_RUNNING && s.dwCurrentState == SERVICE_STOPPED {
            return Err(format!(
                "服務啟動後停止，Win32={}，服務代碼={}；請查看 Logs/service.log 與 runtime.json",
                s.dwWin32ExitCode, s.dwServiceSpecificExitCode
            ));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "等待服務{}逾時，目前{}",
                state_text(desired),
                state_text(s.dwCurrentState)
            ));
        }
        thread::sleep(Duration::from_millis(200));
    }
}
fn stop(service: &Sc) -> Result<(), String> {
    let state = query(service)?.dwCurrentState;
    if state == SERVICE_STOPPED {
        return Ok(());
    }
    if state != SERVICE_STOP_PENDING {
        let mut status = unsafe { std::mem::zeroed() };
        if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0
            && unsafe { GetLastError() } != 1062
        {
            return Err(win_error(t("停止服務失敗", "Could not stop the service")));
        }
    }
    wait_state(service, SERVICE_STOPPED, 35)
}
pub fn perform(spec: &AppSpec, action: &str) -> Result<String, String> {
    if !matches!(action, "start" | "stop" | "delete") {
        return Err("Unknown service action".into());
    }
    let scm = manager(
        SC_MANAGER_CONNECT
            | if action == "start" {
                SC_MANAGER_CREATE_SERVICE
            } else {
                0
            },
    )?;
    let access = SERVICE_QUERY_CONFIG
        | SERVICE_QUERY_STATUS
        | SERVICE_START
        | SERVICE_STOP
        | SERVICE_CHANGE_CONFIG
        | 0x00010000;
    let existing = open(&scm, &spec.name, access)?;
    if action == "start" {
        spec.validate_files()?;
        let expected = spec.command();
        let mut notes = Vec::new();
        let service = if let Some(service) = existing {
            let current = registered_config(&service)?;
            let fix_path = !same_command(&current.path, &expected);
            if fix_path || !current.local_system {
                stop(&service)?;
            }
            if fix_path {
                notes.push(t(
                    "已停止舊路徑服務並修正啟動路徑",
                    "Stopped the previous service instance and corrected its startup path",
                ));
            }
            if !current.local_system {
                notes.push(t(
                    "已將服務登入身分改為 LocalSystem",
                    "Changed the service account to LocalSystem",
                ));
            }
            let local_system = wide("LocalSystem");
            let empty_password = [0u16];
            let (account, password) = if current.local_system {
                (null(), null())
            } else {
                (local_system.as_ptr(), empty_password.as_ptr())
            };
            if unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_NO_CHANGE,
                    SERVICE_AUTO_START,
                    SERVICE_NO_CHANGE,
                    wide(&expected).as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    account,
                    password,
                    wide(&spec.title).as_ptr(),
                )
            } == 0
            {
                return Err(win_error(t(
                    "修正服務設定失敗",
                    "Could not correct the service configuration",
                )));
            }
            service
        } else {
            let h = unsafe {
                CreateServiceW(
                    scm.0,
                    wide(&spec.name).as_ptr(),
                    wide(&spec.title).as_ptr(),
                    access,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    wide(&expected).as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    null(),
                    null(),
                )
            };
            if h.is_null() {
                return Err(win_error(t(
                    "註冊服務失敗",
                    "Could not register the service",
                )));
            }
            notes.push(t("已註冊服務", "Service registered"));
            Sc(h)
        };
        let state = query(&service)?.dwCurrentState;
        if state == SERVICE_RUNNING {
            notes.push(t("服務已在執行", "Service is already running"));
        } else {
            if state == SERVICE_STOP_PENDING {
                wait_state(&service, SERVICE_STOPPED, 35)?;
            }
            if state != SERVICE_START_PENDING
                && unsafe { StartServiceW(service.0, 0, null()) } == 0
                && unsafe { GetLastError() } != 1056
            {
                return Err(win_error(t("啟動服務失敗", "Could not start the service")));
            }
            wait_state(&service, SERVICE_RUNNING, 40)?;
            notes.push(t("服務已啟動", "Service started"));
        }
        let message = notes.join("；");
        spec.log(&format!("管理操作 start: {message}"));
        Ok(message)
    } else if let Some(service) = existing {
        stop(&service)?;
        if action == "delete" {
            if unsafe { DeleteService(service.0) } == 0 {
                return Err(win_error(t("刪除服務失敗", "Could not delete the service")));
            }
            drop(service);
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match open(&scm, &spec.name, SERVICE_QUERY_STATUS) {
                    Ok(None) => break,
                    Ok(Some(s)) => drop(s),
                    Err(error) => {
                        if unsafe { GetLastError() } != 1072 {
                            return Err(error);
                        }
                    }
                }
                if Instant::now() > deadline {
                    return Err("服務已停止且標記刪除，其他服務管理視窗仍持有控制代碼；關閉 services.msc 後會完成刪除".into());
                }
                thread::sleep(Duration::from_millis(200));
            }
            spec.log("管理操作 delete: 服務已停止並刪除");
            Ok(t("服務已停止並刪除", "Service stopped and deleted").into())
        } else {
            spec.log("管理操作 stop: 服務與受管程序已停止");
            Ok(t(
                "服務與受管程序已停止",
                "Service and managed processes stopped",
            )
            .into())
        }
    } else {
        Ok(t("服務尚未註冊", "Service is not registered").into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_comparison_preserves_arguments() {
        assert!(same_command(
            " \"C:\\VNC\\Start.exe\" --service ",
            "\"c:\\vnc\\start.exe\" --service"
        ));
        assert!(!same_command(
            "\"C:\\old\\Start.exe\" --service",
            "\"C:\\new\\Start.exe\" --service"
        ));
        assert!(!same_command(
            "\"C:\\VNC\\Start.exe\"",
            "\"C:\\VNC\\Start.exe\" --service"
        ));
    }
}
