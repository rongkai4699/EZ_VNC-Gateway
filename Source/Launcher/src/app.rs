use crate::language::t;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::GetLastError;

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
pub fn win_error(context: &str) -> String {
    let code = unsafe { GetLastError() };
    format!(
        "{context}: {} (Win32 {code})",
        std::io::Error::from_raw_os_error(code as i32)
    )
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}
#[derive(Clone, Debug)]
pub struct AppSpec {
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub role: String,
    pub name: String,
    pub title: String,
    pub custom_name: bool,
    pub config: serde_json::Value,
}
impl AppSpec {
    pub fn load(args: &[String]) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = exe
            .parent()
            .ok_or("Missing executable directory")?
            .to_path_buf();
        let config = read_json(&dir.join("config.json"))?;
        let role = config["Role"]
            .as_str()
            .ok_or("config.json 缺少 Role")?
            .to_string();
        let (name, title) = match role.as_str() {
            "A" => ("VncGatewayService", "VNC Gateway"),
            "B" => ("VncAgentService", "VNC Agent"),
            _ => return Err("Role 必須是 A 或 B".into()),
        };
        let custom = args
            .iter()
            .position(|s| s == "--service-name")
            .map(|i| args.get(i + 1).cloned().ok_or("Missing service name"))
            .transpose()?;
        let service_name = custom.clone().unwrap_or_else(|| name.into());
        if service_name.is_empty()
            || service_name.len() > 120
            || !service_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("Invalid service name".into());
        }
        Ok(Self {
            dir,
            exe,
            role,
            name: service_name,
            title: title.into(),
            custom_name: custom.is_some(),
            config,
        })
    }
    pub fn command(&self) -> String {
        let extra = if self.custom_name {
            format!(" --service-name {}", self.name)
        } else {
            String::new()
        };
        format!("\"{}\" --service{extra}", self.exe.display())
    }
    pub fn operation_file(&self, id: &str) -> PathBuf {
        self.dir.join("Logs/Operations").join(format!("{id}.json"))
    }
    pub fn port(&self, key: &str, default: u16) -> Result<u16, String> {
        let n = self.config[key].as_u64().unwrap_or(default as u64);
        u16::try_from(n)
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("Invalid {key}"))
    }
    pub fn validate_files(&self) -> Result<(), String> {
        if !self.dir.join("VncTunnel.exe").is_file() {
            return Err(t(
                "缺少 VncTunnel.exe，請保留完整資料夾",
                "VncTunnel.exe is missing. Keep the extracted folder together.",
            )
            .into());
        }
        if self.role == "B" {
            for file in ["Repeater/repeater.exe", "Repeater/settings2.txt"] {
                if !self.dir.join(file).is_file() {
                    return Err(format!("缺少 {file}"));
                }
            }
            if self.config["CHost"].as_str() != Some("127.0.0.1") {
                return Err(t(
                    "VncAgent 的 CHost 必須是 127.0.0.1，服務才能管理本機 Repeater",
                    "CHost must be 127.0.0.1 to manage the local Repeater.",
                )
                .into());
            }
            if self.repeater_ports()?.0 != self.port("CPort", 5901)? {
                return Err(t(
                    "config.json CPort 與 Repeater 接收埠不一致",
                    "CPort in config.json must match the Repeater listener.",
                )
                .into());
            }
        }
        Ok(())
    }
    pub fn repeater_ports(&self) -> Result<(u16, u16), String> {
        let data = fs::read(self.dir.join("Repeater/settings2.txt")).map_err(|e| e.to_string())?;
        if data.len() < 3176 {
            return Err("Repeater/settings2.txt 格式錯誤".into());
        }
        let a = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let http = u32::from_le_bytes(data[3168..3172].try_into().unwrap());
        if a == 0 || a > 65535 || http == 0 || http > 65535 {
            return Err(t("Repeater 埠設定錯誤", "Invalid Repeater port configuration").into());
        }
        Ok((a as u16, http as u16))
    }
    pub fn log(&self, message: &str) {
        let line = format!("[{}] {}\n", now(), message);
        let _ = crate::logging::append_service(&self.dir.join("Logs/service.log"), line.as_bytes());
    }
    pub fn save_runtime(&self, state: &str, message: &str, children: Vec<ChildStatus>) {
        let value = RuntimeStatus {
            state: state.into(),
            message: message.into(),
            updated: now(),
            service_pid: std::process::id(),
            children,
        };
        let _ = fs::create_dir_all(self.dir.join("Logs"));
        if let Ok(data) = serde_json::to_vec_pretty(&value) {
            let tmp = self
                .dir
                .join(format!("Logs/runtime.{}.tmp", std::process::id()));
            if fs::write(&tmp, data).is_ok() {
                let _ = fs::rename(tmp, self.dir.join("Logs/runtime.json"));
            }
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChildStatus {
    pub name: String,
    pub pid: u32,
    pub running: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RuntimeStatus {
    pub state: String,
    pub message: String,
    pub updated: u64,
    pub service_pid: u32,
    pub children: Vec<ChildStatus>,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quote_service_path() {
        let spec = AppSpec {
            dir: "C:/a path".into(),
            exe: "C:/a path/Start.exe".into(),
            role: "A".into(),
            name: "Test".into(),
            title: "VNC".into(),
            custom_name: false,
            config: serde_json::json!({}),
        };
        assert_eq!(spec.command(), "\"C:/a path/Start.exe\" --service");
    }
    #[test]
    fn invalid_ports_rejected() {
        let spec = AppSpec {
            dir: "".into(),
            exe: "".into(),
            role: "A".into(),
            name: "Test".into(),
            title: "".into(),
            custom_name: false,
            config: serde_json::json!({"LocalPort":70000}),
        };
        assert!(spec.port("LocalPort", 5901).is_err());
    }
}
