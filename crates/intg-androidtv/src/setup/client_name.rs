//! The client name a TV shows while it pairs and lists among its paired remotes (design D4 of
//! the change setup-flow, decision Q14).
//!
//! `UC_CLIENT_NAME` when it is set and not empty, used unchanged; else the host name of the
//! Remote without its domain, followed by [`PREVIEW_SUFFIX`] while the driver is a preview; else
//! [`FALLBACK`]. Pure: the environment and the host name are passed in, [`from_system`] reads
//! them.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

/// The variable that overrides the client name.
pub const VARIABLE: &str = "UC_CLIENT_NAME";

/// Where Linux keeps the host name.
pub const HOSTNAME_FILE: &str = "/proc/sys/kernel/hostname";

/// The client name without a host name, such as on a development machine without
/// [`HOSTNAME_FILE`].
pub const FALLBACK: &str = "Unfolded Circle Remote";

/// What follows the host name while the driver is a preview installed next to the released
/// driver, so that a TV keeps the pairing of the released driver (#39). The cutover (M8)
/// removes it, so that the identities imported from the Python driver stay valid.
pub const PREVIEW_SUFFIX: &str = " (Preview)";

/// The client name cannot be in a certificate: it is not ASCII.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientNameError {
    name: String,
}

impl std::fmt::Display for ClientNameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the client name {:?} is not ASCII and cannot be in a certificate: set {VARIABLE} to an ASCII name",
            self.name
        )
    }
}

impl std::error::Error for ClientNameError {}

/// The client name from the value of [`VARIABLE`] and the content of [`HOSTNAME_FILE`], each
/// `None` where there is none.
///
/// # Errors
///
/// [`ClientNameError`] when the name is not ASCII: the identity of a pairing carries it as a
/// DNS name in its certificate.
pub fn client_name(
    variable: Option<&str>,
    hostname: Option<&str>,
) -> Result<String, ClientNameError> {
    let name = match variable.filter(|value| !value.is_empty()) {
        Some(value) => value.to_owned(),
        None => {
            let host = hostname
                .map(str::trim)
                .and_then(|host| host.split('.').next())
                .filter(|host| !host.is_empty());
            match host {
                Some(host) => format!("{host}{PREVIEW_SUFFIX}"),
                None => FALLBACK.to_owned(),
            }
        }
    };
    if name.is_ascii() {
        Ok(name)
    } else {
        Err(ClientNameError { name })
    }
}

/// The client name of this system: [`VARIABLE`] from the environment and [`HOSTNAME_FILE`].
///
/// # Errors
///
/// As [`client_name`].
pub fn from_system() -> Result<String, ClientNameError> {
    let variable = std::env::var(VARIABLE).ok();
    let hostname = std::fs::read_to_string(HOSTNAME_FILE).ok();
    client_name(variable.as_deref(), hostname.as_deref())
}

/// The name a TV stores with the driver's ADB key (design D11 of the change adb-features): the
/// client name of the pairings with a `-` for each space, since the name of a key has none, and cut
/// at [`adb_client::NAME_MAX_LEN`] characters. [`FALLBACK`] for a client name that cannot be shown.
#[must_use]
pub fn adb_key_name(client_name: &str) -> String {
    let name = |text: &str| -> String {
        let characters = text.trim().chars();
        let characters = characters.map(|c| if c == ' ' { '-' } else { c });
        characters
            .filter(char::is_ascii_graphic)
            .take(adb_client::NAME_MAX_LEN)
            .collect()
    };
    Some(name(client_name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| name(FALLBACK))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_name_without_its_domain_with_the_preview_suffix() {
        assert_eq!(
            client_name(None, Some("remote-3.local\n")).as_deref(),
            Ok("remote-3 (Preview)")
        );
        assert_eq!(
            client_name(None, Some("remote-3")).as_deref(),
            Ok("remote-3 (Preview)")
        );
        // An empty variable counts as not set.
        assert_eq!(
            client_name(Some(""), Some("remote-two")).as_deref(),
            Ok("remote-two (Preview)")
        );
    }

    #[test]
    fn the_variable_is_used_unchanged() {
        assert_eq!(
            client_name(Some("Kitchen Remote"), Some("remote-3")).as_deref(),
            Ok("Kitchen Remote")
        );
        assert_eq!(
            client_name(Some("Kitchen Remote"), None).as_deref(),
            Ok("Kitchen Remote")
        );
    }

    #[test]
    fn without_a_host_name_the_fallback() {
        for hostname in [None, Some(""), Some("\n"), Some(".local")] {
            assert_eq!(
                client_name(None, hostname).as_deref(),
                Ok(FALLBACK),
                "{hostname:?}"
            );
        }
    }

    #[test]
    fn a_name_that_is_not_ascii_is_an_error_that_names_the_variable() {
        let error = client_name(Some("Küche"), None).expect_err("not ASCII");
        assert!(error.to_string().contains(VARIABLE), "{error}");
        assert!(client_name(None, Some("wohnzimmer-fernseh-ü")).is_err());
    }

    #[test]
    fn the_name_of_the_adb_key_is_the_client_name_without_spaces() {
        assert_eq!(adb_key_name("remote-3 (Preview)"), "remote-3-(Preview)");
        assert_eq!(adb_key_name(" Kitchen Remote\n"), "Kitchen-Remote");
        for unusable in ["", " ", "\t", "ü"] {
            assert_eq!(adb_key_name(unusable), "Unfolded-Circle-Remote");
        }
        let long = adb_key_name(&"a b".repeat(60));
        assert_eq!(long.len(), adb_client::NAME_MAX_LEN);
        let key = adb_client::Key::generate().expect("a key");
        for name in [long, adb_key_name(""), adb_key_name("remote-3 (Preview)")] {
            assert!(key.public_form(&name).is_ok(), "{name}");
        }
    }

    #[test]
    fn the_preview_name_can_be_in_a_certificate() {
        let name = client_name(None, Some("remote-3")).expect("a name");
        assert!(androidtv_remote::Identity::generate(&name).is_ok());
    }
}
