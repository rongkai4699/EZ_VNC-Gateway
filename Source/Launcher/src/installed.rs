use crate::{app::wide, language::t, privilege::is_elevated};
use std::{
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_CANCELLED},
    UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
};

pub fn uses_protected_directory(exe: &Path) -> bool {
    exe.with_file_name("ez-vnc-installed.ini").is_file()
}

pub fn needs_elevation(exe: &Path) -> bool {
    uses_protected_directory(exe) && !is_elevated()
}

pub fn open_manager(exe: &Path, service_name: Option<&str>) -> Result<(), String> {
    let arguments = match service_name {
        Some(name)
            if !name.is_empty()
                && name.len() <= 120
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) =>
        {
            format!("--service-name {name}")
        }
        Some(_) => return Err("Invalid service name".into()),
        None => String::new(),
    };
    let file = wide(exe);
    let parameters = wide(arguments);
    let directory = wide(exe.parent().ok_or("Missing executable directory")?);
    let verb = wide("runas");
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC;
    info.hwnd = null_mut();
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = if parameters.len() == 1 {
        null()
    } else {
        parameters.as_ptr()
    };
    info.lpDirectory = directory.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } != 0 || unsafe { GetLastError() } == ERROR_CANCELLED {
        Ok(())
    } else {
        Err(crate::app::win_error(t(
            "無法以系統管理員身分開啟程式",
            "Could not open the manager as administrator",
        )))
    }
}

pub fn elevate_if_needed(args: &[String]) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    if !needs_elevation(&exe) {
        return Ok(false);
    }
    let service = if let Some(index) = args.iter().position(|arg| arg == "--service-name") {
        Some(args.get(index + 1).ok_or("Missing service name")?.as_str())
    } else {
        None
    };
    crate::language::initialize(exe.parent().ok_or("Missing executable directory")?);
    open_manager(&exe, service)?;
    Ok(true)
}
