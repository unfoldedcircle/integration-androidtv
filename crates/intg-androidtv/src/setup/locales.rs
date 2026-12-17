//! The list of the catalog documents in `locales/`, shared by the build script, which writes it
//! into the build, and by the tests of the catalog (design D10 of the change setup-flow). Only
//! the standard library: the build script has no other dependency.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io;
use std::path::{Path, PathBuf};

/// Every `.json` document of `dir`, sorted by name, with its language: the name without the
/// extension, such as `de_CH`.
///
/// # Errors
///
/// When the directory or one of its entries cannot be read.
pub fn documents(dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut documents = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
            && let Some(language) = path.file_stem().and_then(|stem| stem.to_str())
        {
            documents.push((language.to_owned(), path));
        }
    }
    documents.sort();
    Ok(documents)
}

/// The Rust expression of the list of documents: a slice of `(language, include_str!(path))`,
/// for `include!` in the driver.
#[must_use]
pub fn table(documents: &[(String, PathBuf)]) -> String {
    let mut table = String::from("&[\n");
    for (language, path) in documents {
        table.push_str(&format!(
            "    ({language:?}, include_str!({:?})),\n",
            path.display().to_string()
        ));
    }
    table.push_str("]\n");
    table
}
