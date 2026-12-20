//! The system description of a `CNXN` message: the client's, and the TV's properties and
//! features (design D2 of the change adb-protocol).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The body of `CNXN` is `<system type>:<serial>:<properties>`. The serial is empty on every
//! current system. The properties are `key=value` pairs separated by `;`, for example
//!
//! ```text
//! device::ro.product.name=sloane;ro.product.model=AFTS;ro.product.device=sloane;features=shell_v2,cmd
//! ```
//!
//! Older systems end the list with a `;` and the body with a zero byte; both are accepted.

/// The features the client announces: the separated output and exit code of the shell, and
/// `cmd` (design D2). Not `delayed_ack` and not the sync features.
pub const CLIENT_FEATURES: [&str; 2] = ["shell_v2", "cmd"];

/// The system type of a client.
pub const HOST: &str = "host";

/// The system type of a TV in normal operation.
pub const DEVICE: &str = "device";

/// The property key of the product name.
const PRODUCT_NAME: &str = "ro.product.name";

/// The property key of the model.
const PRODUCT_MODEL: &str = "ro.product.model";

/// The property key of the device.
const PRODUCT_DEVICE: &str = "ro.product.device";

/// The property key of the feature list.
const FEATURES: &str = "features";

/// The system description of a `CNXN` message.
///
/// The TV's properties and features may be logged at debug level (design D11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemDescription {
    /// The system type: [`DEVICE`] for a TV, [`HOST`] for a client.
    pub system_type: String,
    /// The serial, empty on current systems.
    pub serial: String,
    /// `ro.product.name`.
    pub product_name: Option<String>,
    /// `ro.product.model`.
    pub model: Option<String>,
    /// `ro.product.device`.
    pub device: Option<String>,
    /// The features, in the order the TV lists them.
    pub features: Vec<String>,
    /// The other properties, as text and in their order.
    pub other: Vec<(String, String)>,
}

impl SystemDescription {
    /// The client's description: `host::features=shell_v2,cmd`.
    #[must_use]
    pub fn client() -> Self {
        Self {
            system_type: HOST.into(),
            features: CLIENT_FEATURES.iter().map(|&f| f.into()).collect(),
            ..Self::default()
        }
    }

    /// Reads the body of a `CNXN` message. Every body gives a description: a part that is
    /// missing stays empty, bytes that are not UTF-8 are replaced, and a property without `=`
    /// is kept with an empty value.
    #[must_use]
    pub fn parse(body: &[u8]) -> Self {
        let text = String::from_utf8_lossy(body);
        let text = text.trim_end_matches('\0');
        let (system_type, rest) = text.split_once(':').unwrap_or((text, ""));
        let (serial, properties) = rest.split_once(':').unwrap_or((rest, ""));
        let mut description = Self {
            system_type: system_type.into(),
            serial: serial.into(),
            ..Self::default()
        };
        for entry in properties.split(';').filter(|entry| !entry.is_empty()) {
            let (key, value) = entry.split_once('=').unwrap_or((entry, ""));
            match key {
                PRODUCT_NAME => description.product_name = Some(value.into()),
                PRODUCT_MODEL => description.model = Some(value.into()),
                PRODUCT_DEVICE => description.device = Some(value.into()),
                FEATURES => {
                    description.features = value
                        .split(',')
                        .filter(|feature| !feature.is_empty())
                        .map(String::from)
                        .collect();
                }
                _ => description.other.push((key.into(), value.into())),
            }
        }
        description
    }

    /// The body of a `CNXN` message: the product properties, the other properties and the
    /// features, each only if present, without a closing `;` or zero byte.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let known = [
            (PRODUCT_NAME, &self.product_name),
            (PRODUCT_MODEL, &self.model),
            (PRODUCT_DEVICE, &self.device),
        ];
        let mut properties: Vec<String> = known
            .into_iter()
            .filter_map(|(key, value)| value.as_ref().map(|value| format!("{key}={value}")))
            .collect();
        properties.extend(
            self.other
                .iter()
                .map(|(key, value)| format!("{key}={value}")),
        );
        if !self.features.is_empty() {
            properties.push(format!("{FEATURES}={}", self.features.join(",")));
        }
        format!(
            "{}:{}:{}",
            self.system_type,
            self.serial,
            properties.join(";")
        )
        .into_bytes()
    }

    /// Whether the system lists `feature`.
    #[must_use]
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|&item| item.into()).collect()
    }

    #[test]
    fn the_client_announces_shell_v2_and_cmd() {
        let client = SystemDescription::client();
        assert_eq!(client.encode(), b"host::features=shell_v2,cmd");
        assert_eq!(SystemDescription::parse(&client.encode()), client);
        assert!(client.has_feature("shell_v2"));
        assert!(!client.has_feature("delayed_ack"));
    }

    #[test]
    fn a_tv_with_android_9() {
        let body = b"device::ro.product.name=QM163E_EU;ro.product.model=TPM191E;\
            ro.product.device=QM163E;features=cmd,stat_v2,shell_v2";
        let tv = SystemDescription::parse(body);
        assert_eq!(tv.system_type, DEVICE);
        assert_eq!(tv.serial, "");
        assert_eq!(tv.product_name.as_deref(), Some("QM163E_EU"));
        assert_eq!(tv.model.as_deref(), Some("TPM191E"));
        assert_eq!(tv.device.as_deref(), Some("QM163E"));
        assert_eq!(tv.features, strings(&["cmd", "stat_v2", "shell_v2"]));
        assert!(tv.other.is_empty());
        assert!(tv.has_feature("shell_v2"));
    }

    #[test]
    fn a_tv_with_android_11() {
        let body = b"device::ro.product.name=BRAVIA_ATV3_EU;ro.product.model=BRAVIA 4K VH2;\
            ro.product.device=BRAVIA_VH2;features=sendrecv_v2_brotli,remount_shell,sendrecv_v2,\
            abb_exec,fixed_push_mkdir,fixed_push_symlink_timestamp,abb,shell_v2,cmd,ls_v2,apex,\
            stat_v2,sendrecv_v2_lz4,sendrecv_v2_dry_run_send,track_app";
        let tv = SystemDescription::parse(body);
        assert_eq!(tv.product_name.as_deref(), Some("BRAVIA_ATV3_EU"));
        assert_eq!(tv.model.as_deref(), Some("BRAVIA 4K VH2"));
        assert_eq!(tv.device.as_deref(), Some("BRAVIA_VH2"));
        assert_eq!(tv.features.len(), 15);
        assert!(tv.has_feature("shell_v2"));
        assert!(tv.has_feature("cmd"));
        assert!(!tv.has_feature("delayed_ack"));
        // Written again, it is the same body.
        assert_eq!(tv.encode(), body);
    }

    #[test]
    fn a_fire_tv_with_fire_os_5() {
        // Android 5.1: no features, a closing `;` and a zero byte.
        let body = b"device::ro.product.name=full_sloane;ro.product.model=AFTS;\
            ro.product.device=sloane;\0";
        let tv = SystemDescription::parse(body);
        assert_eq!(tv.system_type, DEVICE);
        assert_eq!(tv.product_name.as_deref(), Some("full_sloane"));
        assert_eq!(tv.model.as_deref(), Some("AFTS"));
        assert_eq!(tv.device.as_deref(), Some("sloane"));
        assert!(tv.features.is_empty());
        assert!(!tv.has_feature("shell_v2"));
        assert!(tv.other.is_empty());
    }

    #[test]
    fn a_fire_tv_with_fire_os_7() {
        let body = b"device::ro.product.name=sheldon;ro.product.model=AFTSSS;\
            ro.product.device=sheldon;features=cmd,shell_v2,stat_v2";
        let tv = SystemDescription::parse(body);
        assert_eq!(tv.model.as_deref(), Some("AFTSSS"));
        assert_eq!(tv.features, strings(&["cmd", "shell_v2", "stat_v2"]));
    }

    #[test]
    fn an_empty_description() {
        for body in [&b""[..], b"\0", b"device::", b"device::;;"] {
            let tv = SystemDescription::parse(body);
            assert_eq!(tv.product_name, None, "{body:?}");
            assert_eq!(tv.model, None, "{body:?}");
            assert_eq!(tv.device, None, "{body:?}");
            assert!(tv.features.is_empty(), "{body:?}");
            assert!(tv.other.is_empty(), "{body:?}");
        }
        assert_eq!(SystemDescription::parse(b"").system_type, "");
        assert_eq!(SystemDescription::parse(b"device::").system_type, DEVICE);
    }

    #[test]
    fn unknown_keys_are_kept_as_text() {
        let body = b"device:0123456789:ro.product.model=X1;ro.build.version.sdk=30;\
            vendor.flag;features=shell_v2,,cmd;";
        let tv = SystemDescription::parse(body);
        assert_eq!(tv.serial, "0123456789");
        assert_eq!(tv.model.as_deref(), Some("X1"));
        assert_eq!(
            tv.other,
            [
                ("ro.build.version.sdk".to_string(), "30".to_string()),
                ("vendor.flag".to_string(), String::new()),
            ]
        );
        assert_eq!(tv.features, strings(&["shell_v2", "cmd"]));
    }

    #[test]
    fn a_value_may_hold_a_colon_and_bytes_that_are_not_utf8_are_replaced() {
        let tv = SystemDescription::parse(b"device::ro.product.model=A:B\xff");
        assert_eq!(tv.model.as_deref(), Some("A:B\u{fffd}"));
    }
}
