//! The identity type (task 3.4 of the change shield-protocol): PKCS#8 key and X.509 certificate
//! from DER, to and from PEM, `Debug` without the key.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use fake_tv::shield::issue_identity;
use shield_remote::{Error, Identity};

#[test]
fn an_issued_identity_is_taken_from_der_and_written_and_read_as_pem() {
    let issued = issue_identity();
    let identity =
        Identity::from_der(issued.private_key.clone(), issued.certificate.clone()).expect("valid");
    assert_eq!(
        identity.certificate().as_ref(),
        issued.certificate.as_slice()
    );

    let key_pem = identity.private_key_pem();
    let certificate_pem = identity.certificate_pem();
    assert!(key_pem.starts_with("-----BEGIN PRIVATE KEY-----\n"));
    assert!(key_pem.ends_with("-----END PRIVATE KEY-----\n"));
    assert!(certificate_pem.starts_with("-----BEGIN CERTIFICATE-----\n"));

    let back = Identity::from_pem(&key_pem, &certificate_pem).expect("reads back");
    assert_eq!(back.certificate(), identity.certificate());
    assert_eq!(back.private_key_pem(), key_pem);
}

#[test]
fn a_key_of_another_certificate_is_refused() {
    let first = issue_identity();
    let second = issue_identity();
    let error = Identity::from_der(first.private_key, second.certificate).expect_err("mismatch");
    assert!(matches!(error, Error::Identity(_)), "{error:?}");
}

#[test]
fn debug_shows_neither_the_key_nor_the_certificate() {
    let issued = issue_identity();
    let identity = Identity::from_der(issued.private_key, issued.certificate).expect("valid");
    let text = format!("{identity:?}");
    assert_eq!(text, "Identity { .. }");
    let clone = identity.clone();
    assert_eq!(clone.certificate(), identity.certificate());
}
