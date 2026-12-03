#![windows_subsystem = "windows"]
#[cfg(not(target_feature = "crt-static"))]
compile_error!("Build from the Launcher directory or use scripts/build_release.py: static CRT is required for portable Start.exe.");
mod app;
mod host;
mod language;
mod logging;
mod manager;
mod privilege;
mod processes;
mod service;
mod ui;
use app::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = (|| -> Result<(), String> {
        let mut spec = AppSpec::load(&args)?;
        crate::language::initialize(&spec.dir);
        if args.iter().any(|s| s == "--service") {
            return service::dispatch(spec);
        }
        if let Some(i) = args.iter().position(|s| s == "--manage") {
            let action = args.get(i + 1).ok_or("Missing management action")?;
            let result = if !privilege::is_elevated() {
                Err("Administrator privileges are required to manage the service".into())
            } else {
                (|| -> Result<String, String> {
                    if let Some(index) = args.iter().position(|s| s == "--host") {
                        if action != "start" {
                            return Err("Host can only be saved while starting the Agent".into());
                        }
                        let host = args.get(index + 1).ok_or("Missing Host value")?;
                        let normalized = host::normalize_host(host)?;
                        let current = manager::inspect(&spec)?;
                        if current.installed
                            && current.state
                                != windows_sys::Win32::System::Services::SERVICE_STOPPED
                            && spec.config["AHost"].as_str() != Some(&normalized)
                        {
                            return Err("Stop the Agent service before changing Host".into());
                        }
                        spec.save_agent_host(&normalized)?;
                    }
                    manager::perform(&spec, action)
                })()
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
        if !args
            .iter()
            .any(|s| s == "--service" || s == "--manage" || s == "--status")
        {
            ui::error_box(&error);
        }
        std::process::exit(1);
    }
}
