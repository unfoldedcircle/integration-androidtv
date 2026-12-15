//! Generates the Rust types of the Android TV Remote v2 protocol from the `.proto` files.
//!
//! The generated files are committed, so building the workspace needs neither `protoc` nor this
//! tool. Run it after changing a `.proto` file:
//!
//! ```shell
//! cargo run -p protogen
//! ```
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let krate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../androidtv-remote");
    let proto_dir = krate.join("proto");
    let out_dir = krate.join("src/proto");
    std::fs::create_dir_all(&out_dir)?;

    let descriptors = protox::compile(["remotemessage.proto", "polo.proto"], [&proto_dir])?;
    prost_build::Config::new()
        .out_dir(&out_dir)
        .compile_fds(descriptors)?;

    // prost names a file after its protobuf package; give the pairing types a plain module name.
    std::fs::rename(
        out_dir.join("polo.wire.protobuf.rs"),
        out_dir.join("polo.rs"),
    )?;
    for file in ["remote.rs", "polo.rs"] {
        println!("generated {}", out_dir.join(file).display());
    }
    Ok(())
}
