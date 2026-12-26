//! Diệt virus và tường lửa: phân biệt "đang tắt" với "không kiểm được".

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    On,
    Off,
    #[default]
    Unknown,
}

/// Đặt `$mp`, `$protection`. Giá trị `$null` nghĩa là Windows không trả lời.
pub const PROTECTION_PS: &str = r#"
$mp = $null
try { $mp = Get-MpComputerStatus -ErrorAction Stop } catch {}
$avProducts = $null
try {
    $avProducts = @(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction Stop | ForEach-Object {
        [PSCustomObject]@{ name = [string]$_.displayName; guid = [string]$_.instanceGuid; productState = [uint32]$_.productState }
    })
} catch {}
$fwProfiles = $null
try {
    $fwProfiles = @(Get-NetFirewallProfile -ErrorAction Stop | ForEach-Object {
        [PSCustomObject]@{ name = [string]$_.Name; enabled = [bool]$_.Enabled }
    })
} catch {}
$protection = [PSCustomObject]@{
    defenderOn = if ($mp) { [bool]$mp.AntivirusEnabled -and [bool]$mp.RealTimeProtectionEnabled } else { $null }
    products = $avProducts
    firewall = $fwProfiles
}
"#;

const DEFENDER_GUID: &str = "{D68DDC3A-831F-4fae-9E44-DA132C1ACF46}";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallStatus {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntivirusProduct {
    name: String,
    guid: String,
    product_state: u32,
}

impl AntivirusProduct {
    /// Bốn bit 12–15 là trạng thái chạy: 1 là đang bật; 0 tắt, 2 tạm ngưng, 3 hết hạn.
    fn is_active(&self) -> bool {
        self.product_state & 0xF000 == 0x1000
    }

    fn is_defender(&self) -> bool {
        self.guid.eq_ignore_ascii_case(DEFENDER_GUID)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProtectionProbe {
    pub defender_on: Option<bool>,
    pub products: Option<Vec<AntivirusProduct>>,
    pub firewall: Option<Vec<FirewallStatus>>,
}

impl ProtectionProbe {
    /// Phần mềm diệt virus hãng khác đang bật.
    pub fn other_antivirus(&self) -> Vec<String> {
        self.products
            .iter()
            .flatten()
            .filter(|p| p.is_active() && !p.is_defender())
            .map(|p| p.name.clone())
            .collect()
    }

    pub fn antivirus_state(&self) -> CheckState {
        let any_active = self.products.iter().flatten().any(|p| p.is_active());
        if any_active || self.defender_on == Some(true) {
            return CheckState::On;
        }
        match (&self.products, self.defender_on) {
            // Windows Server không có Security Center: Defender tắt chưa chắc là máy không được bảo vệ.
            (None, _) => CheckState::Unknown,
            (Some(list), None) if list.is_empty() => CheckState::Unknown,
            _ => CheckState::Off,
        }
    }

    pub fn firewall_state(&self) -> CheckState {
        match self.firewall.as_deref() {
            None | Some([]) => CheckState::Unknown,
            Some(list) if list.iter().all(|p| p.enabled) => CheckState::On,
            Some(_) => CheckState::Off,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(json: &str) -> ProtectionProbe {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn unreadable_is_unknown_not_off() {
        let nothing = probe(r#"{"defenderOn":null,"products":null,"firewall":null}"#);
        assert_eq!(nothing.antivirus_state(), CheckState::Unknown);
        assert_eq!(nothing.firewall_state(), CheckState::Unknown);
        // Không có Security Center thì không kết luận được từ riêng Defender.
        assert_eq!(probe(r#"{"defenderOn":false}"#).antivirus_state(), CheckState::Unknown);
        assert_eq!(probe(r#"{"defenderOn":true}"#).antivirus_state(), CheckState::On);
        assert_eq!(probe(r#"{"products":[]}"#).antivirus_state(), CheckState::Unknown);
        assert_eq!(probe(r#"{"firewall":[]}"#).firewall_state(), CheckState::Unknown);
    }

    #[test]
    fn other_vendor_counts_only_while_it_is_running() {
        let with = |state: u32| {
            probe(&format!(
                r#"{{"defenderOn":false,"products":[
                    {{"name":"Windows Defender","guid":"{{D68DDC3A-831F-4FAE-9E44-DA132C1ACF46}}","productState":393472}},
                    {{"name":"Kaspersky","guid":"{{X}}","productState":{state}}}]}}"#
            ))
        };
        let on = with(266_240);
        assert_eq!(on.antivirus_state(), CheckState::On);
        assert_eq!(on.other_antivirus(), ["Kaspersky"]);
        for state in [262_144, 0x42000, 0x43000] {
            assert_eq!(with(state).antivirus_state(), CheckState::Off);
            assert!(with(state).other_antivirus().is_empty());
        }
    }

    #[test]
    fn one_disabled_firewall_profile_is_off() {
        let p = probe(r#"{"firewall":[{"name":"Domain","enabled":true},{"name":"Public","enabled":false}]}"#);
        assert_eq!(p.firewall_state(), CheckState::Off);
    }
}
