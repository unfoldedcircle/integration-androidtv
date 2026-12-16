//! Passes the version of the build to the driver (design D2, D4 of the change rust-workspace).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

#[path = "src/version.rs"]
#[allow(dead_code)]
mod version;

fn main() {
    println!("cargo:rerun-if-env-changed=UC_VERSION");
    let uc_version = std::env::var("UC_VERSION").ok();
    let package_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    match version::build_version(uc_version.as_deref(), &package_version) {
        Ok(version) => println!("cargo:rustc-env=DRIVER_VERSION={version}"),
        Err(message) => {
            println!("cargo:error={message}");
            std::process::exit(1);
        }
    }
}
