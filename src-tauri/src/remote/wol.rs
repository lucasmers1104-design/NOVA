//! Wake-on-LAN: where a magic packet must go to wake this PC, and whether Windows and the
//! network card are ready for it. What the BIOS/UEFI allows can't be read from Windows;
//! the check says so instead of guessing.

use serde::Serialize;

use crate::companion::protocol::WakeInfo;

/// "AA:BB:CC:DD:EE:FF"; `None` for an all-zero or all-ones address.
pub fn format_mac(bytes: [u8; 6]) -> Option<String> {
    if bytes == [0; 6] || bytes == [0xff; 6] {
        return None;
    }
    Some(bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
}

/// Accepts "aa-bb-cc-dd-ee-ff", "aa:bb:…" or "aabbccddeeff"; gives the canonical form.
pub fn parse_mac(text: &str) -> Option<String> {
    let hex: String = text.chars().filter(|c| !matches!(c, ':' | '-' | ' ' | '.')).collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 6];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    format_mac(bytes)
}

/// The network's broadcast address: the host bits all set.
pub fn broadcast(addr: std::net::Ipv4Addr, prefix: u8) -> std::net::Ipv4Addr {
    let prefix = prefix.min(32);
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    std::net::Ipv4Addr::from(u32::from(addr) | !mask)
}

/// Wired adapters first: a switched-off PC almost never wakes over WLAN.
fn wired(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("ethernet") || name.contains("lan") && !name.contains("wlan")
}

#[derive(Debug, Clone)]
pub struct Adapter {
    pub name: String,
    pub wake: WakeInfo,
    pub wired: bool,
}

/// The adapter of the home network: a physical one with a private IPv4 address, wired first.
pub fn adapter() -> Option<Adapter> {
    let networks = sysinfo::Networks::new_with_refreshed_list().ok()?;
    let mut found: Vec<Adapter> = Vec::new();
    for (name, data) in networks.iter() {
        let name = name.to_string_lossy().to_string();
        if crate::companion::is_virtual_adapter(&name) {
            continue;
        }
        let Some(mac) = format_mac(data.mac_address().0) else { continue };
        let mut broadcasts: Vec<String> = data
            .ip_networks()
            .iter()
            .filter_map(|n| match n.addr {
                std::net::IpAddr::V4(v4) if v4.is_private() => Some(broadcast(v4, n.prefix).to_string()),
                _ => None,
            })
            .collect();
        broadcasts.dedup();
        broadcasts.truncate(3);
        if broadcasts.is_empty() {
            continue;
        }
        found.push(Adapter { wired: wired(&name), name, wake: WakeInfo { mac, broadcast: broadcasts } });
    }
    found.sort_by_key(|a| (!a.wired, !a.wake.broadcast.iter().any(|b| b.starts_with("192.168."))));
    found.into_iter().next()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// "ok", "warn" or "bad" per point, with a German sentence each.
    pub items: Vec<CheckItem>,
    pub adapter: Option<String>,
    pub mac: Option<String>,
    pub broadcast: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckItem {
    pub level: &'static str,
    pub text: String,
}

fn item(level: &'static str, text: impl Into<String>) -> CheckItem {
    CheckItem { level, text: text.into() }
}

/// What Windows says about the adapter: its Wake-on-LAN properties, whether it may wake the
/// PC (powercfg), and whether fast startup is on. Runs PowerShell without admin rights.
#[cfg(windows)]
fn windows_facts(adapter: &str) -> serde_json::Value {
    use std::os::windows::process::CommandExt;
    let name = adapter.replace('\'', "''");
    let script = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference='SilentlyContinue'; \
         $a = Get-NetAdapter -Name '{name}'; \
         $p = @(Get-NetAdapterAdvancedProperty -Name '{name}' | Where-Object {{ $_.RegistryKeyword -in '*WakeOnMagicPacket','S5WakeOnLan','*ModernStandbyWoLMagicPacket' }} | ForEach-Object {{ @{{ key = $_.RegistryKeyword; value = ($_.RegistryValue -join '') }} }}); \
         $armed = @(powercfg /devicequery wake_armed); \
         $hb = (Get-ItemProperty 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power' -Name HiberbootEnabled).HiberbootEnabled; \
         @{{ description = $a.InterfaceDescription; props = $p; armed = $armed; hiberboot = $hb }} | ConvertTo-Json -Compress -Depth 4"
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .output();
    output.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or(serde_json::Value::Null)
}

#[cfg(not(windows))]
fn windows_facts(_adapter: &str) -> serde_json::Value {
    serde_json::Value::Null
}

/// Turns Windows' facts into the points the settings page shows.
pub fn judge(adapter: Option<&Adapter>, facts: &serde_json::Value) -> Vec<CheckItem> {
    let mut items = Vec::new();
    let Some(adapter) = adapter else {
        items.push(item("bad", "NOVA findet keinen Netzwerkadapter im Heimnetz. Der PC muss per LAN-Kabel (oder WLAN) im Heimnetz sein."));
        return items;
    };
    if adapter.wired {
        items.push(item("ok", format!("Netzwerkadapter „{}“ ({}) per Kabel.", adapter.name, adapter.wake.mac)));
    } else {
        items.push(item("warn", format!("„{}“ ist kein LAN-Kabel. Aus dem ausgeschalteten Zustand wecken fast nur Kabel-Adapter zuverlässig.", adapter.name)));
    }
    let props = facts["props"].as_array().cloned().unwrap_or_default();
    let prop = |key: &str| props.iter().find(|p| p["key"] == key).and_then(|p| p["value"].as_str()).map(str::to_string);
    match prop("*WakeOnMagicPacket").as_deref() {
        Some("1") => items.push(item("ok", "„Bei Magic Packet aufwecken“ ist am Adapter eingeschaltet.")),
        Some(_) => items.push(item("bad", "„Bei Magic Packet aufwecken“ ist am Adapter ausgeschaltet. Geräte-Manager → Netzwerkadapter → Eigenschaften → Erweitert.")),
        None => items.push(item("warn", "Windows nennt für diesen Adapter keine Einstellung „Bei Magic Packet aufwecken“. Im Geräte-Manager unter Erweitert nachsehen.")),
    }
    if let Some(value) = prop("S5WakeOnLan") {
        if value == "1" {
            items.push(item("ok", "„Wake-On-Lan herunterfahren“ ist an: der Adapter hört auch bei ausgeschaltetem PC zu."));
        } else {
            items.push(item("bad", "„Wake-On-Lan herunterfahren“ ist aus: so wacht der PC nur aus dem Energiesparmodus auf."));
        }
    }
    let description = facts["description"].as_str().unwrap_or_default().to_lowercase();
    let armed = facts["armed"].as_array().is_some_and(|list| list.iter().filter_map(|d| d.as_str()).any(|d| !description.is_empty() && d.trim().to_lowercase() == description));
    if armed {
        items.push(item("ok", "Der Adapter darf den PC aufwecken (Energieverwaltung)."));
    } else if facts.is_object() {
        items.push(item("bad", "Der Adapter darf den PC nicht aufwecken. Geräte-Manager → Adapter → Energieverwaltung → „Gerät kann den Computer aus dem Ruhezustand aktivieren“."));
    }
    match facts["hiberboot"].as_u64() {
        Some(0) => items.push(item("ok", "Schnellstart ist aus.")),
        Some(_) => items.push(item("warn", "Windows-Schnellstart ist an. Fährt NOVA herunter, ist das kein Problem; übers Startmenü ausgeschaltet, wacht der PC oft nicht per Netzwerk auf. Systemsteuerung → Energieoptionen → „Schnellstart aktivieren“ ausschalten.")),
        None => {}
    }
    if facts.is_null() {
        items.push(item("warn", "Windows hat die Einstellungen des Adapters nicht verraten."));
    }
    items.push(item("warn", "Im BIOS/UEFI muss „Wake on LAN“ (auch „Power On by PCI-E“) an und „ErP/EuP“ aus sein. Das kann NOVA nicht prüfen."));
    items
}

pub fn check() -> Check {
    let adapter = adapter();
    let facts = adapter.as_ref().map(|a| windows_facts(&a.name)).unwrap_or(serde_json::Value::Null);
    Check {
        items: judge(adapter.as_ref(), &facts),
        adapter: adapter.as_ref().map(|a| a.name.clone()),
        mac: adapter.as_ref().map(|a| a.wake.mac.clone()),
        broadcast: adapter.map(|a| a.wake.broadcast).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs_are_canonical() {
        assert_eq!(parse_mac("aa-bb-cc-dd-ee-0f").as_deref(), Some("AA:BB:CC:DD:EE:0F"));
        assert_eq!(parse_mac("AABBCCDDEE0F").as_deref(), Some("AA:BB:CC:DD:EE:0F"));
        assert_eq!(parse_mac("aa:bb:cc:dd:ee").as_deref(), None);
        assert_eq!(parse_mac("00:00:00:00:00:00"), None);
        assert_eq!(parse_mac("zz:bb:cc:dd:ee:ff"), None);
    }

    #[test]
    fn broadcast_sets_the_host_bits() {
        assert_eq!(broadcast("192.168.178.23".parse().unwrap(), 24).to_string(), "192.168.178.255");
        assert_eq!(broadcast("10.1.2.3".parse().unwrap(), 16).to_string(), "10.1.255.255");
        assert_eq!(broadcast("10.1.2.3".parse().unwrap(), 32).to_string(), "10.1.2.3");
    }

    #[test]
    fn the_check_names_what_is_missing() {
        let adapter = Adapter { name: "Ethernet".into(), wired: true, wake: WakeInfo { mac: "AA:BB:CC:DD:EE:FF".into(), broadcast: vec!["192.168.1.255".into()] } };
        let good = serde_json::json!({ "description": "Realtek PCIe GbE Family Controller", "props": [{ "key": "*WakeOnMagicPacket", "value": "1" }, { "key": "S5WakeOnLan", "value": "1" }], "armed": ["HID-Tastatur", "Realtek PCIe GbE Family Controller"], "hiberboot": 0 });
        let items = judge(Some(&adapter), &good);
        assert!(items.iter().filter(|i| i.level == "bad").count() == 0, "{items:?}");
        let bad = serde_json::json!({ "description": "Realtek PCIe GbE Family Controller", "props": [{ "key": "*WakeOnMagicPacket", "value": "0" }], "armed": ["HID-Tastatur"], "hiberboot": 1 });
        let items = judge(Some(&adapter), &bad);
        assert_eq!(items.iter().filter(|i| i.level == "bad").count(), 2, "{items:?}");
        assert!(items.iter().any(|i| i.text.contains("Schnellstart ist an")));
        assert_eq!(judge(None, &serde_json::Value::Null)[0].level, "bad");
    }

    /// Asks this PC for real: `cargo test --lib real_wol_check -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_wol_check() {
        println!("{:#?}", check());
    }

    #[test]
    fn wlan_isnt_wired() {
        assert!(wired("Ethernet 2"));
        assert!(!wired("WLAN"));
        assert!(!wired("Wi-Fi"));
    }
}
