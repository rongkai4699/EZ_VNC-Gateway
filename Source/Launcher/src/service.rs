use crate::{app::*, processes::*};
use std::{
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicIsize, AtomicU32, Ordering},
        OnceLock,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Services::*, Threading::*},
};
static SPEC: OnceLock<AppSpec> = OnceLock::new();
static STATUS: AtomicIsize = AtomicIsize::new(0);
static STOP: AtomicIsize = AtomicIsize::new(0);
static STATE: AtomicU32 = AtomicU32::new(SERVICE_START_PENDING);
static CHECKPOINT: AtomicU32 = AtomicU32::new(1);
fn report(state: u32, win32: u32, specific: u32) {
    STATE.store(state, Ordering::SeqCst);
    let pending = state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING;
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: win32,
        dwServiceSpecificExitCode: specific,
        dwCheckPoint: if pending {
            CHECKPOINT.fetch_add(1, Ordering::SeqCst)
        } else {
            0
        },
        dwWaitHint: if pending { 45000 } else { 0 },
    };
    let handle = STATUS.load(Ordering::SeqCst) as SERVICE_STATUS_HANDLE;
    if !handle.is_null() {
        unsafe {
            SetServiceStatus(handle, &status);
        }
    }
}
unsafe extern "system" fn control(
    code: u32,
    _event: u32,
    _data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0, 0);
            let h = STOP.load(Ordering::SeqCst) as HANDLE;
            if !h.is_null() {
                SetEvent(h);
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120,
    }
}
pub fn dispatch(spec: AppSpec) -> Result<(), String> {
    let name = wide(&spec.name);
    SPEC.set(spec).map_err(|_| "Service already initialized")?;
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_ptr() as *mut u16,
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(win_error("連接 Windows Service 管理員失敗"));
    }
    Ok(())
}
unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let spec = SPEC.get().unwrap();
    let event = CreateEventW(null(), 1, 0, null());
    if event.is_null() {
        spec.log(&win_error("CreateEvent"));
        return;
    }
    STOP.store(event as isize, Ordering::SeqCst);
    let status =
        RegisterServiceCtrlHandlerExW(wide(&spec.name).as_ptr(), Some(control), null_mut());
    if status.is_null() {
        CloseHandle(event);
        spec.log(&win_error("註冊服務控制處理器失敗"));
        return;
    }
    STATUS.store(status as isize, Ordering::SeqCst);
    report(SERVICE_START_PENDING, 0, 0);
    spec.log("服務啟動，Rust launcher 1.0.0");
    spec.save_runtime("starting", "正在檢查設定與啟動程序", Vec::new());
    let result = run(spec, event);
    match result {
        Ok(()) => {
            spec.save_runtime("stopped", "服務與所有受管程序已停止", Vec::new());
            spec.log("服務已停止");
            report(SERVICE_STOPPED, 0, 0)
        }
        Err(error) => {
            if WaitForSingleObject(event, 0) != WAIT_TIMEOUT {
                spec.save_runtime("stopped", "啟動已取消，受管程序已清理", Vec::new());
                report(SERVICE_STOPPED, 0, 0)
            } else {
                spec.log(&format!("服務失敗：{error}"));
                spec.save_runtime("error", &error, Vec::new());
                report(SERVICE_STOPPED, 1066, 1)
            }
        }
    }
    STOP.store(0, Ordering::SeqCst);
    CloseHandle(event);
}
fn run(spec: &AppSpec, stop: HANDLE) -> Result<(), String> {
    spec.validate_files()?;
    if spec.role == "A" {
        require_free("0.0.0.0", spec.port("TunnelPort", 8080)?)?;
        require_free(
            spec.config["ViewerListenAddress"]
                .as_str()
                .unwrap_or("127.0.0.1"),
            spec.port("LocalPort", 5901)?,
        )?;
    } else {
        let (port, http) = spec.repeater_ports()?;
        require_free("0.0.0.0", port)?;
        require_free("0.0.0.0", http)?;
    }
    let job = Job::new()?;
    let mut children = Vec::new();
    let startup = (|| -> Result<(), String> {
        if spec.role == "B" {
            let child = job.spawn(
                spec,
                "Repeater",
                &spec.dir.join("Repeater/repeater.exe"),
                &spec.dir.join("Repeater"),
            )?;
            children.push(child);
            let (port, http) = spec.repeater_ports()?;
            wait_ready(children.last().unwrap(), &[port, http], stop, 25)?;
            report(SERVICE_START_PENDING, 0, 0);
        }
        let child = job.spawn(
            spec,
            "VncTunnel",
            &spec.dir.join("VncTunnel.exe"),
            &spec.dir,
        )?;
        children.push(child);
        if spec.role == "A" {
            wait_ready(
                children.last().unwrap(),
                &[
                    spec.port("TunnelPort", 8080)?,
                    spec.port("LocalPort", 5901)?,
                ],
                stop,
                25,
            )?;
        } else {
            if unsafe { WaitForSingleObject(stop, 1500) } != WAIT_TIMEOUT {
                return Err("啟動已取消".into());
            }
            if !children.last().unwrap().running() {
                return Err("VncTunnel 啟動後退出，請查看 Logs/VncTunnel.log".into());
            }
        }
        Ok(())
    })();
    if let Err(error) = startup {
        job.terminate();
        for child in &children {
            child.wait(5000);
        }
        return Err(error);
    }
    report(SERVICE_RUNNING, 0, 0);
    spec.save_runtime(
        "running",
        "服務正在執行",
        children.iter().map(Child::status).collect(),
    );
    let outcome = loop {
        if unsafe { WaitForSingleObject(stop, 2000) } != WAIT_TIMEOUT {
            break Ok(());
        }
        if let Some(child) = children.iter().find(|c| !c.running()) {
            break Err(format!(
                "{} 異常退出，代碼 {}；所有受管程序將一併停止。請查看 Logs/{}.log",
                child.name,
                child.exit_code(),
                child.name
            ));
        }
        spec.save_runtime(
            "running",
            "服務正在執行",
            children.iter().map(Child::status).collect(),
        );
    };
    report(SERVICE_STOP_PENDING, 0, 0);
    spec.save_runtime(
        "stopping",
        "正在停止隧道及其受管程序",
        children.iter().map(Child::status).collect(),
    );
    job.terminate();
    for child in &children {
        child.wait(5000);
    }
    drop(job);
    outcome
}
