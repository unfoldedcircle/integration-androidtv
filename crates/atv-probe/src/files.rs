//! Loading and storing the client identity.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::io::Write;
use std::path::Path;

use androidtv_remote::Identity;

use crate::{Error, IdentityFiles};

fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::File {
        path: path.to_owned(),
        source,
    }
}

/// Loads the identity from the given files.
pub(crate) fn load(files: &IdentityFiles) -> Result<Identity, Error> {
    let cert = std::fs::read(&files.cert).map_err(file_error(&files.cert))?;
    let key = std::fs::read(&files.key).map_err(file_error(&files.key))?;
    Ok(Identity::from_pem(&cert, &key)?)
}

/// Loads the identity, or generates and stores one if neither file exists.
///
/// Returns whether the identity is new.
pub(crate) async fn load_or_generate(
    files: &IdentityFiles,
    client_name: &str,
) -> Result<(Identity, bool), Error> {
    if files.cert.exists() || files.key.exists() {
        return Ok((load(files)?, false));
    }
    let name = client_name.to_owned();
    let generated = tokio::task::spawn_blocking(move || Identity::generate(&name))
        .await
        .map_err(|e| Error::Input(format!("key generation was interrupted: {e}")))??;

    write_new(&files.key, generated.key_pem.as_bytes(), true)?;
    write_new(&files.cert, generated.certificate_pem.as_bytes(), false)?;
    Ok((generated.identity, true))
}

/// Creates `path` with `contents`; a private file is readable by its owner only.
fn write_new(path: &Path, contents: &[u8], private: bool) -> Result<(), Error> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path).map_err(file_error(path))?;
    file.write_all(contents).map_err(file_error(path))
}
