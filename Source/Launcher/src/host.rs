use crate::app::*;
use crate::language::t;
use std::net::Ipv4Addr;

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
        self.save_config_value("B", "AHost", normalize_host(value)?.into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };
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
