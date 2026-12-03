use crate::app::*;
use crate::language::t;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    net::Ipv4Addr,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn normalize_host(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 253 {
        return Err(t(
            "Host 請輸入 Gateway 的 IP 或主機名稱",
            "Enter the Gateway IP address or hostname.",
        )
        .into());
    }
    if let Ok(ip) = value.parse::<Ipv4Addr>() {
        return Ok(ip.to_string());
    }
    if value.contains('.') && value.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return Err(t(
            "Host 的 IPv4 位址格式不正確",
            "The IPv4 address is invalid.",
        )
        .into());
    }
    let name = value.strip_suffix('.').unwrap_or(value);
    if name.is_empty()
        || !name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(t(
            "Host 只需填 IP 或主機名稱，不要包含 http://、連接埠或路徑",
            "Enter only a Gateway IP address or hostname.",
        )
        .into());
    }
    Ok(value.to_ascii_lowercase())
}
impl AppSpec {
    pub fn save_agent_host(&mut self, value: &str) -> Result<(), String> {
        if self.role != "B" {
            return Err(t(
                "只有 VncAgent 可以設定 Host",
                "Only VncAgent can set the host.",
            )
            .into());
        }
        let host = normalize_host(value)?;
        let path = self.dir.join("config.json");
        let mut config = read_json(&path)?;
        if config["Role"].as_str() != Some("B") {
            return Err(t(
                "設定檔角色已變更，請重新開啟啟動器",
                "The configured role changed. Reopen the launcher.",
            )
            .into());
        }
        if config["AHost"].as_str() == Some(&host) {
            self.config = config;
            return Ok(());
        }
        config["AHost"] = serde_json::Value::String(host);
        let data = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary = self
            .dir
            .join(format!(".config-host-{}-{nonce}.tmp", std::process::id()));
        let result = (|| -> Result<(), String> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|e| format!("Host 設定無法寫入：{e}"))?;
            file.write_all(&data)
                .and_then(|_| file.sync_all())
                .map_err(|e| format!("Host 設定儲存失敗：{e}"))?;
            drop(file);
            fs::rename(&temporary, &path).map_err(|e| format!("Host 設定替換失敗：{e}"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        self.config = config;
        self.log("Gateway Host 設定已更新");
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_ipv4_and_dns_without_command_or_url_syntax() {
        assert_eq!(normalize_host(" 10.54.171.186 ").unwrap(), "10.54.171.186");
        assert_eq!(
            normalize_host("Gateway.OA.Example").unwrap(),
            "gateway.oa.example"
        );
        assert_eq!(normalize_host("localhost").unwrap(), "localhost");
        for bad in [
            "",
            "http://gateway",
            "gateway:8080",
            "999.1.2.3",
            "host/path",
            "host\" --service",
            "host name",
            "-gateway",
            "host..example",
        ] {
            assert!(normalize_host(bad).is_err(), "invalid host was accepted");
        }
    }
    #[test]
    fn save_updates_only_ahost_and_reloads_latest_settings() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("vnc-host-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let original = serde_json::json!({"Role":"B","AHost":"old-host","TunnelPort":8080,"Token":"dummy-test-token","CHost":"127.0.0.1","FutureSetting":{"enabled":true}});
        fs::write(
            dir.join("config.json"),
            serde_json::to_vec(&original).unwrap(),
        )
        .unwrap();
        let mut spec = AppSpec {
            dir: dir.clone(),
            exe: dir.join("Start.exe"),
            role: "B".into(),
            name: "Test".into(),
            title: "Agent".into(),
            custom_name: true,
            config: serde_json::json!({}),
        };
        spec.save_agent_host("New-Gateway.example").unwrap();
        let actual = read_json(&dir.join("config.json")).unwrap();
        let mut expected = original;
        expected["AHost"] = serde_json::json!("new-gateway.example");
        assert_eq!(actual, expected);
        assert_eq!(spec.config, expected);
        spec.role = "A".into();
        assert!(spec.save_agent_host("another-host").is_err());
        assert_eq!(read_json(&dir.join("config.json")).unwrap(), expected);
        fs::remove_file(dir.join("config.json")).unwrap();
        fs::remove_file(dir.join("Logs/service.log")).unwrap();
        fs::remove_file(dir.join("Logs/service.log.lock")).unwrap();
        fs::remove_dir(dir.join("Logs")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
