//! Finding a SHIELD on the network (design D11).
//!
//! A SHIELD announces its remote service by mDNS as [`MDNS_SERVICE_TYPE`] on port
//! [`PORT`](crate::PORT). Its TXT record `SERVER` holds the device identifier of
//! [`HostInfo::device_id`](crate::HostInfo::device_id), and `SERVER_CAPABILITY` the services it
//! offered when the service registered, as a decimal number. The crate does not search itself:
//! the caller's mDNS browser passes the TXT values to [`parse_txt`]. The access level answer is
//! the authoritative source of the offered services.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use crate::Services;

/// The mDNS service type of the SHIELD's remote service.
pub const MDNS_SERVICE_TYPE: &str = "_nv_shield_remote._tcp.local.";

/// The TXT key of the device identifier.
pub const TXT_DEVICE_ID: &str = "SERVER";

/// The TXT key of the offered services.
pub const TXT_SERVICES: &str = "SERVER_CAPABILITY";

/// What the TXT record of a SHIELD tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TxtInfo {
    /// The device identifier, if the record has a non-empty one.
    pub device_id: Option<String>,
    /// The services offered when the service registered, if the record has a valid number.
    pub services: Option<Services>,
}

/// Reads the TXT values of a SHIELD's announcement. Keys are compared without regard to case,
/// as mDNS does; other keys and values that cannot be read are left out.
pub fn parse_txt<'a>(records: impl IntoIterator<Item = (&'a str, &'a str)>) -> TxtInfo {
    let mut info = TxtInfo::default();
    for (key, value) in records {
        let value = value.trim();
        if key.eq_ignore_ascii_case(TXT_DEVICE_ID) {
            if !value.is_empty() {
                info.device_id = Some(value.to_owned());
            }
        } else if key.eq_ignore_ascii_case(TXT_SERVICES) {
            info.services = value.parse::<i32>().ok().map(Services::from_bits);
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_txt_record_is_read_with_and_without_its_values() {
        let cases = [
            (
                "both",
                vec![("SERVER", "a1b2c3d4"), ("SERVER_CAPABILITY", "81623")],
                TxtInfo {
                    device_id: Some("a1b2c3d4".into()),
                    services: Some(Services::from_bits(81_623)),
                },
            ),
            ("none", vec![], TxtInfo::default()),
            (
                "other keys only",
                vec![("model", "SHIELD"), ("txtvers", "1")],
                TxtInfo::default(),
            ),
            (
                "keys in another case",
                vec![("server", "a1b2"), ("Server_Capability", "64")],
                TxtInfo {
                    device_id: Some("a1b2".into()),
                    services: Some(Services::HOST_INFO),
                },
            ),
            (
                "empty identifier, no number",
                vec![("SERVER", ""), ("SERVER_CAPABILITY", "many")],
                TxtInfo::default(),
            ),
        ];
        for (case, records, expected) in cases {
            assert_eq!(parse_txt(records), expected, "{case}");
        }
    }

    #[test]
    fn the_service_type_is_the_shields() {
        assert_eq!(MDNS_SERVICE_TYPE, "_nv_shield_remote._tcp.local.");
        assert_eq!(crate::PORT, 8987);
    }
}
