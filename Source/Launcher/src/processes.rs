use crate::app::*;
use std::{
    fs::File,
    net::TcpListener,
    os::windows::io::{AsRawHandle, FromRawHandle},
    path::Path,
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Threading::*},
};

pub struct Job {
    handle: HANDLE,
}
impl Job {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            if handle.is_null() {
                return Err(win_error("建立子程序群組失敗"));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                let e = win_error("設定子程序清理失敗");
                CloseHandle(handle);
                return Err(e);
            }
            Ok(Self { handle })
        }
    }
    pub fn spawn(
        &self,
        spec: &AppSpec,
        name: &str,
        exe: &Path,
        cwd: &Path,
    ) -> Result<Child, String> {
        let log_path = spec.dir.join("Logs").join(format!("{name}.log"));
        let input = File::open("NUL").map_err(|e| e.to_string())?;
        unsafe {
            let mut read = std::ptr::null_mut();
            let mut write = std::ptr::null_mut();
            let attributes = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>()
                    as u32,
                lpSecurityDescriptor: std::ptr::null_mut(),
                bInheritHandle: 1,
            };
            if windows_sys::Win32::System::Pipes::CreatePipe(&mut read, &mut write, &attributes, 0)
                == 0
            {
                return Err(win_error("Create output pipe"));
            }
            let reader = File::from_raw_handle(read);
            let writer = File::from_raw_handle(write);
            if SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0) == 0
                || SetHandleInformation(
                    input.as_raw_handle() as HANDLE,
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                ) == 0
            {
                return Err(win_error("Configure output pipe"));
            }
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of_val(&si) as u32;
            si.dwFlags = STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW;
            si.wShowWindow = 0;
            si.hStdOutput = write;
            si.hStdError = write;
            si.hStdInput = input.as_raw_handle() as HANDLE;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let mut command = wide(format!("\"{}\"", exe.display()));
            if CreateProcessW(
                wide(exe).as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                null(),
                wide(cwd).as_ptr(),
                &si,
                &mut pi,
            ) == 0
            {
                return Err(win_error(&format!("Start {name}")));
            }
            if AssignProcessToJobObject(self.handle, pi.hProcess) == 0 {
                let error = win_error("Assign child to Job Object");
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
                return Err(error);
            }
            if ResumeThread(pi.hThread) == u32::MAX {
                let error = win_error("Resume child");
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
                return Err(error);
            }
            CloseHandle(pi.hThread);
            drop(writer);
            let log_spec = spec.clone();
            let collector = match std::thread::Builder::new()
                .name(format!("log-{name}"))
                .spawn(move || crate::logging::collect(reader, log_path, log_spec))
            {
                Ok(thread) => thread,
                Err(error) => {
                    TerminateProcess(pi.hProcess, 1);
                    CloseHandle(pi.hProcess);
                    return Err(error.to_string());
                }
            };
            spec.log(&format!(
                "Started {name} PID={} path={}",
                pi.dwProcessId,
                exe.display()
            ));
            Ok(Child {
                name: name.into(),
                handle: pi.hProcess,
                pid: pi.dwProcessId,
                collector: Some(collector),
            })
        }
    }
    pub fn terminate(&self) {
        unsafe {
            TerminateJobObject(self.handle, 0);
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}
pub struct Child {
    pub name: String,
    pub handle: HANDLE,
    pub pid: u32,
    collector: Option<std::thread::JoinHandle<()>>,
}
impl Child {
    pub fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT }
    }
    pub fn status(&self) -> ChildStatus {
        ChildStatus {
            name: self.name.clone(),
            pid: self.pid,
            running: self.running(),
        }
    }
    pub fn exit_code(&self) -> u32 {
        let mut code = 0;
        unsafe {
            GetExitCodeProcess(self.handle, &mut code);
        }
        code
    }
    pub fn wait(&self, millis: u32) {
        unsafe {
            WaitForSingleObject(self.handle, millis);
        }
    }
}
impl Drop for Child {
    fn drop(&mut self) {
        if !self.running() {
            if let Some(collector) = self.collector.take() {
                let _ = collector.join();
            }
        }
        unsafe {
            CloseHandle(self.handle);
        }
    }
}
fn listener_owners(port: u16) -> Result<Vec<u32>, String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    unsafe {
        let mut bytes = 0;
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut bytes,
            0,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if bytes == 0 {
            return Err(win_error("?? TCP ?????"));
        }
        let mut data = vec![0u64; (bytes as usize + 7) / 8];
        let result = GetExtendedTcpTable(
            data.as_mut_ptr() as *mut _,
            &mut bytes,
            0,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if result != 0 {
            return Err(format!("?? TCP ??????Win32 {result}"));
        }
        let table = data.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        let rows =
            std::slice::from_raw_parts((*table).table.as_ptr(), (*table).dwNumEntries as usize);
        Ok(rows
            .iter()
            .filter(|row| u16::from_be(row.dwLocalPort as u16) == port)
            .map(|row| row.dwOwningPid)
            .collect())
    }
}
pub fn require_free(address: &str, port: u16) -> Result<(), String> {
    let owners = listener_owners(port)?;
    if !owners.is_empty() {
        return Err(format!(
            "? {port} ?? PID {:?} ????????? start.cmd????????",
            owners
        ));
    }
    let address = format!("{address}:{port}");
    let listener = TcpListener::bind(&address).map_err(|e| format!("? {address} ?????{e}"))?;
    drop(listener);
    Ok(())
}
pub fn wait_ready(child: &Child, ports: &[u16], stop: HANDLE, seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if unsafe { WaitForSingleObject(stop, 0) } != WAIT_TIMEOUT {
            return Err("啟動已取消".into());
        }
        if !child.running() {
            return Err(format!(
                "{} 提前退出，代碼 {}，請查看 Logs/{}.log",
                child.name,
                child.exit_code(),
                child.name
            ));
        }
        if ports.iter().all(|port| {
            listener_owners(*port)
                .map(|pids| pids.contains(&child.pid))
                .unwrap_or(false)
        }) {
            thread::sleep(Duration::from_millis(200));
            if child.running() {
                return Ok(());
            }
        }
        if Instant::now() > deadline {
            return Err(format!(
                "{} 未於 {} 秒內開始監聽 {:?}，請查看對應日誌",
                child.name, seconds, ports
            ));
        }
        unsafe {
            WaitForSingleObject(stop, 200);
        }
    }
}
