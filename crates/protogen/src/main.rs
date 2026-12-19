//! Generates the Rust types of the protocols from their `.proto` files: the Android TV Remote v2
//! protocol of `androidtv-remote`, the Cast channel of `google-cast` and the SHIELD's remote
//! service of `shield-remote`.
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

/// The protobuf definitions of one crate.
struct Target {
    /// The crate's directory, relative to `crates/`. Its definitions are in `proto/`, the
    /// generated files go to `src/proto/`.
    krate: &'static str,
    /// The `.proto` files to compile.
    protos: &'static [&'static str],
    /// The file prost writes for each protobuf package, and the plain module name it gets.
    outputs: &'static [(&'static str, &'static str)],
    /// Messages without a derived `Debug`: their payload must not reach a log, so the crate
    /// implements `Debug` itself.
    skip_debug: &'static [&'static str],
}

const TARGETS: &[Target] = &[
    Target {
        krate: "androidtv-remote",
        protos: &["remotemessage.proto", "keycodes.proto", "polo.proto"],
        outputs: &[
            ("remote.rs", "remote.rs"),
            ("polo.wire.protobuf.rs", "polo.rs"),
        ],
        skip_debug: &[],
    },
    Target {
        krate: "google-cast",
        protos: &["cast_channel.proto"],
        outputs: &[("extensions.api.cast_channel.rs", "cast_channel.rs")],
        // The JSON payload can hold access tokens (design D14 of the change cast-client).
        skip_debug: &[".extensions.api.cast_channel.CastMessage"],
    },
    Target {
        krate: "shield-remote",
        protos: &["shield.proto"],
        outputs: &[("shield.rs", "shield.rs")],
        // The pairing result holds the client's private key and certificate, the pairing code
        // the code and the client identifier (design D10 of the change shield-protocol).
        skip_debug: &[".shield.PairingResult", ".shield.PairingCode"],
    },
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for target in TARGETS {
        let krate = crates.join(target.krate);
        let proto_dir = krate.join("proto");
        let out_dir = krate.join("src/proto");
        std::fs::create_dir_all(&out_dir)?;

        let descriptors = protox::compile(target.protos, [&proto_dir])?;
        prost_build::Config::new()
            .out_dir(&out_dir)
            .skip_debug(target.skip_debug)
            .compile_fds(descriptors)?;

        // prost names a file after its protobuf package; give each a plain module name.
        for (generated, name) in target.outputs {
            if generated != name {
                std::fs::rename(out_dir.join(generated), out_dir.join(name))?;
            }
            println!("generated {}", out_dir.join(name).display());
        }
    }
    Ok(())
}
