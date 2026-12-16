//! What the certificate of an Android TV tells about the device.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use rustls_pki_types::CertificateDer;
use x509_parser::oid_registry::OID_X509_DN_QUALIFIER;
use x509_parser::prelude::{FromDer, X509Certificate};
use x509_parser::public_key::PublicKey;

use crate::Error;

/// The public RSA key of a certificate, as the big-endian bytes the pairing secret is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsaPublicKey {
    /// Modulus without leading zero bytes.
    pub modulus: Vec<u8>,
    /// Public exponent without leading zero bytes.
    pub exponent: Vec<u8>,
}

impl RsaPublicKey {
    /// Size of the modulus in bits.
    #[must_use]
    pub fn bits(&self) -> usize {
        match self.modulus.first() {
            Some(first) => self.modulus.len() * 8 - first.leading_zeros() as usize,
            None => 0,
        }
    }
}

/// The parts of a TV's certificate the protocol uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCertificate {
    /// Device name, as set by the user on the TV.
    pub name: String,
    /// MAC address as written in the certificate, usually `AA:BB:CC:DD:EE:FF`.
    pub mac: String,
    /// The certificate's subject in text form, for diagnostics.
    pub subject: String,
    /// Signature algorithm of the certificate as an object identifier, for diagnostics.
    pub signature_algorithm: String,
    /// The RSA key of the TV.
    pub public_key: RsaPublicKey,
}

impl DeviceCertificate {
    /// Reads the certificate a TV presented in the TLS handshake.
    ///
    /// # Errors
    ///
    /// [`Error::DeviceCertificate`] if it is not an X.509 certificate with an RSA key.
    pub fn parse(der: &CertificateDer<'_>) -> Result<Self, Error> {
        let (_, cert) = X509Certificate::from_der(der.as_ref())
            .map_err(|e| Error::DeviceCertificate(format!("not an X.509 certificate: {e}")))?;
        let subject = cert.subject();
        let text_of = |attr: Option<&x509_parser::x509::AttributeTypeAndValue<'_>>| {
            attr.and_then(|a| a.as_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let common_name = text_of(subject.iter_common_name().next());
        let dn_qualifier = text_of(subject.iter_by_oid(&OID_X509_DN_QUALIFIER).next());
        let (name, mac) = name_and_mac(&common_name, &dn_qualifier);

        Ok(Self {
            name,
            mac,
            subject: subject.to_string(),
            signature_algorithm: cert.signature_algorithm.algorithm.to_id_string(),
            public_key: rsa_public_key(&cert)?,
        })
    }

    /// The identifier the driver uses for the device: the MAC address without separators.
    #[must_use]
    pub fn device_id(&self) -> String {
        self.mac.replace(':', "")
    }
}

/// Reads the RSA key of a certificate.
pub(crate) fn rsa_public_key(cert: &X509Certificate<'_>) -> Result<RsaPublicKey, Error> {
    match cert.public_key().parsed() {
        Ok(PublicKey::RSA(key)) => Ok(RsaPublicKey {
            modulus: trim_leading_zeros(key.modulus).to_vec(),
            exponent: trim_leading_zeros(key.exponent).to_vec(),
        }),
        Ok(_) => Err(Error::DeviceCertificate("the key is not an RSA key".into())),
        Err(e) => Err(Error::DeviceCertificate(format!(
            "the public key cannot be read: {e}"
        ))),
    }
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    &bytes[zeros..]
}

/// Extracts the device name and MAC address from the subject of a TV's certificate.
///
/// Two forms are known:
///
/// - NVIDIA SHIELD: `CN=atvremote/darcy/darcy/SHIELD Android TV/XX:XX:XX:XX:XX:XX`
/// - Nexus Player: `dnQualifier=fugu/fugu/Nexus Player`, `CN=atvremote/XX:XX:XX:XX:XX:XX`
fn name_and_mac(common_name: &str, dn_qualifier: &str) -> (String, String) {
    let cn_parts: Vec<&str> = common_name.split('/').collect();
    let mac = cn_parts.last().copied().unwrap_or_default();
    let name = if !dn_qualifier.is_empty() {
        dn_qualifier.rsplit('/').next().unwrap_or_default()
    } else if cn_parts.len() > 1 {
        cn_parts[cn_parts.len() - 2]
    } else {
        // A common name without any separator.
        common_name
    };
    (name.to_owned(), mac.to_owned())
}

#[cfg(test)]
mod tests {
    use rcgen::{
        CertificateParams, DistinguishedName, DnType, DnValue, KeyPair, PKCS_RSA_SHA256, RsaKeySize,
    };

    use super::*;

    /// Object identifier of `dnQualifier`.
    const DN_QUALIFIER: [u64; 4] = [2, 5, 4, 46];

    /// Builds a self-signed certificate with the given subject, as a TV would present it.
    fn build_cert(
        key: &KeyPair,
        common_name: Option<&str>,
        dn_qualifier: Option<&str>,
    ) -> CertificateDer<'static> {
        let mut name = DistinguishedName::new();
        if let Some(common_name) = common_name {
            name.push(DnType::CommonName, common_name);
        }
        if let Some(dn_qualifier) = dn_qualifier {
            name.push(
                DnType::CustomDnType(DN_QUALIFIER.to_vec()),
                DnValue::PrintableString(dn_qualifier.try_into().expect("printable")),
            );
        }
        let mut params = CertificateParams::default();
        params.distinguished_name = name;
        params.self_signed(key).expect("signs").der().clone()
    }

    fn rsa_key() -> KeyPair {
        KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).expect("generates")
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_parse_name_and_mac
    #[test]
    fn parse_name_and_mac() {
        let key = rsa_key();
        let cases = [
            // NVIDIA SHIELD
            (
                "atvremote/darcy/darcy/SHIELD Android TV/AA:BB:CC:DD:EE:FF",
                None,
                ("SHIELD Android TV", "AA:BB:CC:DD:EE:FF"),
            ),
            // Nexus Player
            (
                "atvremote/AA:BB:CC:DD:EE:FF",
                Some("fugu/fugu/Nexus Player"),
                ("Nexus Player", "AA:BB:CC:DD:EE:FF"),
            ),
            // A subject without any "/" separator.
            ("atvremote", None, ("atvremote", "atvremote")),
        ];

        for (common_name, dn_qualifier, (name, mac)) in cases {
            let parsed =
                DeviceCertificate::parse(&build_cert(&key, Some(common_name), dn_qualifier))
                    .expect("parses");
            assert_eq!(
                (parsed.name.as_str(), parsed.mac.as_str()),
                (name, mac),
                "{common_name}"
            );
        }
    }

    /// Ported from androidtvremote2 0.3.3, tests/test_androidtv_remote.py::test_parse_name_and_mac_without_a_common_name
    #[test]
    fn parse_name_and_mac_without_a_common_name() {
        let cert = build_cert(&rsa_key(), None, Some("fugu/Nexus Player"));

        let parsed = DeviceCertificate::parse(&cert).expect("parses");
        assert_eq!(parsed.name, "Nexus Player");
        assert_eq!(parsed.mac, "");
    }

    #[test]
    fn shield_form() {
        let (name, mac) = name_and_mac(
            "atvremote/darcy/darcy/SHIELD Android TV/AA:BB:CC:DD:EE:FF",
            "",
        );
        assert_eq!(name, "SHIELD Android TV");
        assert_eq!(mac, "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn nexus_player_form() {
        let (name, mac) = name_and_mac("atvremote/AA:BB:CC:DD:EE:FF", "fugu/fugu/Nexus Player");
        assert_eq!(name, "Nexus Player");
        assert_eq!(mac, "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn common_name_without_separator() {
        let (name, mac) = name_and_mac("Living room", "");
        assert_eq!(name, "Living room");
        assert_eq!(mac, "Living room");
    }

    #[test]
    fn leading_zeros_are_trimmed() {
        assert_eq!(trim_leading_zeros(&[0, 0, 1, 0]), &[1, 0]);
        assert_eq!(trim_leading_zeros(&[1, 0, 1]), &[1, 0, 1]);
    }

    #[test]
    fn bits_of_a_modulus() {
        let key = RsaPublicKey {
            modulus: vec![0x80; 256],
            exponent: vec![1, 0, 1],
        };
        assert_eq!(key.bits(), 2048);
        let key = RsaPublicKey {
            modulus: vec![0x01, 0x00],
            exponent: vec![3],
        };
        assert_eq!(key.bits(), 9);
    }
}
