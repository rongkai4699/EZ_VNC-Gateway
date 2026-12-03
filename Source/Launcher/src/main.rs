#![windows_subsystem = "windows"]
#[cfg(not(target_feature = "crt-static"))]
compile_error!("Build from the Launcher directory or use scripts/build_release.py: static CRT is required for portable Start.exe.");
mod app;
mod config_file;
mod host;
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

    let _gateway_lock = if spec.role == "A" {
        let path = spec.dir.join("Logs/Operations/gateway.lock");
        Some(logging::Lock::acquire(&path).map_err(|error| {
            format!(
                "{} {error}",
                t(
                    "\u{7121}\u{6cd5}\u{53d6}\u{5f97} Gateway \u{670d}\u{52d9}\u{7ba1}\u{7406}\u{9396}\u{5b9a}\u{3002}",
                    "Could not lock Gateway service management.",
                )
            )
        })?)
    } else {
        None
    };

    if let Some(index) = args.iter().position(|value| value == "--host") {
        if action != "start" {
            return Err("Host can only be saved while starting the Agent".into());
        }
        let host = args.get(index + 1).ok_or("Missing Host value")?;
        let normalized = host::normalize_host(host)?;
        let current = manager::inspect(spec)?;
        if current.installed
            && current.state != SERVICE_STOPPED
            && spec.config["AHost"].as_str() != Some(&normalized)
        {
            return Err("Stop the Agent service before changing Host".into());
        }
        spec.save_agent_host(&normalized)?;
    }
    if let Some(index) = args.iter().position(|value| value == "--tunnel-port") {
        if spec.role != "A" || action != "start" {
            return Err("The tunnel port can only be set when starting the Gateway".into());
        }
        let port = args.get(index + 1).ok_or("Missing tunnel port")?;
        let current = manager::inspect(spec)?;
        if current.installed && current.state != SERVICE_STOPPED {
            return Err(t(
                "\u{8acb}\u{5148}\u{505c}\u{6b62} Gateway \u{670d}\u{52d9}\u{518d}\u{8b8a}\u{66f4}\u{9023}\u{63a5}\u{57e0}\u{3002}",
                "Stop the Gateway service before changing its tunnel port.",
            )
            .into());
        }
        spec.save_gateway_port(port)?;
    }
    manager::perform(spec, action)
}
