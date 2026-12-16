//! The version a build presents, shared by the build script and the driver.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

/// The most characters of a version that the Remote accepts in an archive (packaging-release).
pub const MAX_LEN: usize = 20;

/// The version of a build: the value of `UC_VERSION` that CI sets (a tag `v0.20.0-alpha.1` or the
/// description of the commit), without a leading `v`, or else the version of `Cargo.toml`.
///
/// # Errors
///
/// When the version is empty or longer than [`MAX_LEN`] characters.
pub fn build_version(uc_version: Option<&str>, package_version: &str) -> Result<String, String> {
    let version = match uc_version.map(str::trim) {
        Some(value) if !value.is_empty() => value.strip_prefix('v').unwrap_or(value),
        _ => package_version,
    };
    if version.is_empty() {
        return Err("the version is empty".to_owned());
    }
    if version.chars().count() > MAX_LEN {
        return Err(format!(
            "the version {version} has more than {MAX_LEN} characters: the Remote refuses the archive"
        ));
    }
    Ok(version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::build_version;

    #[test]
    fn without_uc_version_the_package_version() {
        assert_eq!(
            build_version(None, "0.20.0-alpha.0").as_deref(),
            Ok("0.20.0-alpha.0")
        );
        assert_eq!(
            build_version(Some(" "), "0.20.0-alpha.0").as_deref(),
            Ok("0.20.0-alpha.0")
        );
    }

    #[test]
    fn uc_version_wins_without_its_v() {
        assert_eq!(
            build_version(Some("v0.20.0-alpha.1"), "0.20.0-alpha.0").as_deref(),
            Ok("0.20.0-alpha.1")
        );
        assert_eq!(
            build_version(Some("0.20.0-alpha.1g1a2b"), "x").as_deref(),
            Ok("0.20.0-alpha.1g1a2b")
        );
    }

    #[test]
    fn a_version_over_20_characters_fails() {
        assert!(build_version(Some("0.20.0-alpha.12g1a2b3c"), "x").is_err());
        assert!(build_version(Some("0.20.0-alpha.1g1a2b3"), "x").is_ok());
    }
}
