#![windows_subsystem = "windows"]
#[cfg(not(target_feature = "crt-static"))]
compile_error!("Build from the Launcher directory or use scripts/build_release.py: static CRT is required for portable Start.exe.");
mod app;
mod config_file;
mod host;
mod installed;
mod language;
mod logging;
mod manager;
mod privilege;
mod processes;
mod service;
mod ui;
use app::*;

fn default_config() -> Result<serde_json::Value, String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };

    let mut config: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/default-config.json"
    )))
    .map_err(|error| error.to_string())?;
    let mut bytes = [0u8; 32];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(format!(
            "Could not generate the tunnel token (NTSTATUS {status:#x})"
        ));
    }
    config["Token"] = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into();
    Ok(config)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let interactive = !args
        .iter()
        .any(|s| matches!(s.as_str(), "--service" | "--manage" | "--status"));
    let outcome = (|| -> Result<(), String> {
        if interactive && installed::elevate_if_needed(&args)? {
            return Ok(());
        }
        let initializer = interactive.then_some(default_config as config_file::InitialConfig);
        let mut spec = AppSpec::load(&args, initializer)?;
        crate::language::initialize(&spec.dir);
        if args.iter().any(|s| s == "--service") {
            return service::dispatch(spec);
        }
        if let Some(i) = args.iter().position(|s| s == "--manage") {
            let action = args.get(i + 1).ok_or("Missing management action")?;
            let result = if !privilege::is_elevated() {
                Err("Administrator privileges are required to manage the service".into())
            } else {
                manage(&mut spec, action, &args)
            };
            if let Some(j) = args.iter().position(|s| s == "--operation") {
                let id = args.get(j + 1).ok_or("Missing operation id")?;
                if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err("Invalid operation id".into());
                }
                let reply = ActionResult {
                    ok: result.is_ok(),
                    message: result.clone().unwrap_or_else(|s| s),
                };
                std::fs::create_dir_all(spec.dir.join("Logs/Operations"))
                    .map_err(|e| e.to_string())?;
                let data = serde_json::to_vec(&reply).map_err(|e| e.to_string())?;
                std::fs::write(spec.operation_file(id), data).map_err(|e| e.to_string())?;
            }
            result.map(|_| ())
        } else if args.iter().any(|s| s == "--status") {
            let snapshot = manager::inspect(&spec)?;
            let data = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
            std::fs::write(spec.dir.join("launcher-status.json"), data)
                .map_err(|e| e.to_string())?;
            Ok(())
        } else {
            ui::run(spec)
        }
    })();
    if let Err(error) = outcome {
        if interactive {
            ui::error_box(&error);
        }
        std::process::exit(1);
    }
}

fn manage(spec: &mut AppSpec, action: &str, args: &[String]) -> Result<String, String> {
    use crate::language::t;
    use windows_sys::Win32::System::Services::SERVICE_STOPPED;

    let lock_name = if spec.role == "A" {
        "gateway.lock"
    } else {
        "agent.lock"
    };
    let path = spec.dir.join("Logs/Operations").join(lock_name);
    let _lock = logging::Lock::acquire(&path).map_err(|error| {
        format!(
            "{} {error}",
            t(
                "無法鎖定服務管理作業。",
                "Could not lock service management."
            )
        )
    })?;

    let setting = |flag: &str| -> Result<Option<&str>, String> {
        args.iter()
            .position(|value| value == flag)
            .map(|index| {
                args.get(index + 1)
                    .map(String::as_str)
                    .ok_or_else(|| format!("Missing {flag} value"))
            })
            .transpose()
    };
    let host = setting("--host")?.map(host::normalize_host).transpose()?;
    let port = setting("--tunnel-port")?;
    if host.is_some() || port.is_some() {
        if action != "start" {
            return Err("Tunnel settings can only be saved when starting the service".into());
        }
        let current = manager::inspect(spec)?;
        spec.config = read_json(&spec.dir.join("config.json"))?;
        if current.installed
            && current.state != SERVICE_STOPPED
            && (port.is_some() || host.as_deref() != spec.config["AHost"].as_str())
        {
            return Err(t(
                "請先停止服務再修改主機或隧道連接埠。",
                "Stop the service before changing the host or tunnel port.",
            )
            .into());
        }
        spec.save_network_settings(host.as_deref(), port)?;
    }
    manager::perform(spec, action)
}
