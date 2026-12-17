//! Passes the version of the build to the driver (design D2, D4 of the change rust-workspace),
//! and makes every catalog document of `locales/` part of the driver (design D10 of the change
//! setup-flow), so that a language is added with a file.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::Path;

#[path = "src/version.rs"]
#[allow(dead_code)]
mod version;

#[path = "src/setup/locales.rs"]
mod locales;

fn main() {
    println!("cargo:rerun-if-env-changed=UC_VERSION");
    let uc_version = std::env::var("UC_VERSION").ok();
    let package_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    match version::build_version(uc_version.as_deref(), &package_version) {
        Ok(version) => println!("cargo:rustc-env=DRIVER_VERSION={version}"),
        Err(message) => fail(&message),
    }

    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let dir = Path::new(&manifest).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let documents = match locales::documents(&dir) {
        Ok(documents) => documents,
        Err(error) => fail(&format!(
            "the catalogs in {} cannot be read: {error}",
            dir.display()
        )),
    };
    let out = std::env::var("OUT_DIR").unwrap_or_default();
    if let Err(error) = std::fs::write(
        Path::new(&out).join("locales.rs"),
        locales::table(&documents),
    ) {
        fail(&format!(
            "the list of the catalogs cannot be written: {error}"
        ));
    }
}

fn fail(message: &str) -> ! {
    println!("cargo:error={message}");
    std::process::exit(1);
}
