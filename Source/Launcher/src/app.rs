use crate::language::t;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::GetLastError;

pub const DEFAULT_TUNNEL_PORT: u16 = 8080;

fn invalid_tunnel_port() -> String {
    t(
        "\u{8acb}\u{8f38}\u{5165} 1 \u{5230} 65535 \u{4e4b}\u{9593}\u{7684}\u{9023}\u{63a5}\u{57e0}\u{3002}",
        "Enter a tunnel port from 1 to 65535.",
    )
    .into()
}

pub fn parse_tunnel_port(value: &str) -> Result<u16, String> {
    let value = value.trim();
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_tunnel_port());
    }
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(invalid_tunnel_port)
}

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
pub use crate::config_file::read_json;
fn config_save_error(error: std::io::Error) -> String {
    format!(
        "{} {error}",
        t(
            "\u{7121}\u{6cd5}\u{5132}\u{5b58} config.json\u{3002}",
            "Could not save config.json.",
        )
    )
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
    pub fn load(
        args: &[String],
        initial_config: Option<crate::config_file::InitialConfig>,
    ) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = exe
            .parent()
            .ok_or("Missing executable directory")?
            .to_path_buf();
        let config = crate::config_file::load(&dir.join("config.json"), initial_config)?;
        let role = config["Role"]
            .as_str()
            .ok_or("config.json 缺少 Role")?
            .to_string();
        let (name, title) = match role.as_str() {
            "A" => ("VncGatewayService", "EZ_VNC-Gateway"),
            "B" => ("VncAgentService", "EZ_VNC-Agent"),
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
    pub fn tunnel_port(&self) -> Result<u16, String> {
        match self.config.get("TunnelPort") {
            None => Ok(DEFAULT_TUNNEL_PORT),
            Some(value) => value
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
                .ok_or_else(invalid_tunnel_port),
        }
    }
    pub fn tunnel_port_text(&self) -> String {
        self.config.get("TunnelPort").map_or_else(
            || DEFAULT_TUNNEL_PORT.to_string(),
            |value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned)
            },
        )
    }
    pub fn save_network_settings(
        &mut self,
        host: Option<&str>,
        port: Option<&str>,
    ) -> Result<(), String> {
        if host.is_some() && self.role != "B" {
            return Err(t(
                "只有 Agent 可以設定主機",
                "Only Agent can set the Gateway host.",
            )
            .into());
        }
        let host = host.map(crate::host::normalize_host).transpose()?;
        let port = port.map(parse_tunnel_port).transpose()?;
        let path = self.dir.join("config.json");
        let mut config = read_json(&path)?;
        if config["Role"].as_str() != Some(self.role.as_str()) {
            return Err(t(
                "\u{8a2d}\u{5b9a}\u{6a94}\u{89d2}\u{8272}\u{4e0d}\u{7b26}\u{ff0c}\u{8acb}\u{91cd}\u{65b0}\u{958b}\u{555f}\u{555f}\u{52d5}\u{5668}\u{3002}",
                "The configured role does not match. Reopen the launcher.",
            )
            .into());
        }
        let previous = config.clone();
        if let Some(host) = host {
            config["AHost"] = host.into();
        }
        if let Some(port) = port {
            config["TunnelPort"] = port.into();
        }
        if config != previous {
            let data = serde_json::to_vec_pretty(&config).map_err(|error| error.to_string())?;
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let temporary = self
                .dir
                .join(format!(".config-{}-{nonce}.tmp", std::process::id()));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(config_save_error)?;
            let result = file.write_all(&data).and_then(|_| file.sync_all());
            drop(file);
            let result = result.and_then(|_| fs::rename(&temporary, &path));
            if let Err(error) = result {
                let _ = fs::remove_file(&temporary);
                return Err(config_save_error(error));
            }
            self.log("Updated tunnel connection settings");
        }
        self.config = config;
        Ok(())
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
    #[test]
    fn gateway_port_defaults_validates_and_persists_without_replacing_other_settings() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("vnc-port-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.json");
        let original = serde_json::json!({
            "Role": "A", "LocalPort": 5901, "FutureSetting": {"enabled": true}
        });
        fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let mut spec = AppSpec {
            dir: dir.clone(),
            exe: dir.join("Start.exe"),
            role: "A".into(),
            name: "Test".into(),
            title: "VNC".into(),
            custom_name: true,
            config: original.clone(),
        };
        assert_eq!(spec.tunnel_port().unwrap(), 8080);
        assert_eq!(spec.tunnel_port_text(), "8080");
        assert_eq!(parse_tunnel_port(" 1 ").unwrap(), 1);
        assert_eq!(parse_tunnel_port("65535").unwrap(), 65535);
        for invalid in ["", "0", "-1", "+1", "65536", "80.80", "80 80"] {
            assert!(
                spec.save_network_settings(None, Some(invalid)).is_err(),
                "{invalid}"
            );
        }
        assert_eq!(read_json(&path).unwrap(), original);
        spec.save_network_settings(None, Some("18443")).unwrap();
        let mut saved = original;
        saved["TunnelPort"] = serde_json::json!(18443);
        assert_eq!(read_json(&path).unwrap(), saved);
        spec.role = "B".into();
        assert!(spec.save_network_settings(None, Some("18444")).is_err());
        spec.config = read_json(&path).unwrap();
        assert_eq!(spec.tunnel_port().unwrap(), 18443);
        assert_eq!(spec.tunnel_port_text(), "18443");
        spec.config["TunnelPort"] = serde_json::json!("invalid");
        assert!(spec.tunnel_port().is_err());
        fs::remove_file(path).unwrap();
        fs::remove_file(dir.join("Logs/service.log")).unwrap();
        fs::remove_file(dir.join("Logs/service.log.lock")).unwrap();
        fs::remove_dir(dir.join("Logs")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
