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

#[path = "src/driver_json.rs"]
#[allow(dead_code)]
mod driver_json;

fn main() {
    println!("cargo:rerun-if-env-changed=UC_VERSION");
    let uc_version = std::env::var("UC_VERSION").ok();
    let package_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    match version::build_version(uc_version.as_deref(), &package_version) {
        Ok(version) => println!("cargo:rustc-env=DRIVER_VERSION={version}"),
        Err(message) => fail(&message),
    }

    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let out = std::env::var("OUT_DIR").unwrap_or_default();

    // The identifier and name of the archive, so that the running driver presents itself as its
    // archive does (driver_json module).
    println!("cargo:rerun-if-env-changed=UC_DRIVER_ID");
    println!("cargo:rerun-if-env-changed=UC_DRIVER_NAME");
    let source = Path::new(&manifest).join("../../driver.json");
    println!("cargo:rerun-if-changed={}", source.display());
    let json = std::fs::read_to_string(&source)
        .unwrap_or_else(|e| fail(&format!("{} cannot be read: {e}", source.display())));
    let id = std::env::var("UC_DRIVER_ID").ok();
    let name = std::env::var("UC_DRIVER_NAME").ok();
    match driver_json::effective(&json, id.as_deref(), name.as_deref()) {
        Ok(json) => {
            if let Err(error) = std::fs::write(Path::new(&out).join("driver.json"), json) {
                fail(&format!(
                    "the driver.json of the build cannot be written: {error}"
                ));
            }
        }
        Err(message) => fail(&message),
    }

    let dir = Path::new(&manifest).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let documents = match locales::documents(&dir) {
        Ok(documents) => documents,
        Err(error) => fail(&format!(
            "the catalogs in {} cannot be read: {error}",
            dir.display()
        )),
    };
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
