//! Showing an input and opening an app on a connection (design D7 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Both start an activity with the TV's `am start`, within 10 s, and return whether the TV
//! started it. That the TV then shows the input or the app is told by the queries
//! ([`query`](crate::query)).
//!
//! ```no_run
//! use adb_client::launch::{self, Category, InputMethod, Launched};
//! use adb_client::{Client, Error};
//!
//! # async fn example(client: Client, input: &str) -> Result<(), Error> {
//! let requests = client.requests();
//! let launched = launch::show_input(&requests, input, InputMethod::Passthrough).await?;
//! if let Launched::NotStarted { exit_code } = launched {
//!     println!("the TV did not start it: {exit_code:?}");
//! }
//! let launched =
//!     launch::open_app(&requests, "com.example.tv", None, Category::LeanbackLauncher).await?;
//! assert_eq!(launched, Launched::Started);
//! # Ok(())
//! # }
//! ```

use std::time::Duration;

use tracing::debug;

pub use crate::core::launch::{Category, InputMethod, Launched};

use crate::core::command::{CommandLimits, DEFAULT_COMMAND_TIME};
use crate::core::launch::{app_command, input_command, read_answer};
use crate::{Error, Requests};

/// How long the TV may take to start an input or an app: 10 s. When it passes, the result is
/// [`Error::NoAnswer`], and whether the TV started it is not known.
pub const LAUNCH_TIME: Duration = DEFAULT_COMMAND_TIME;

/// Shows the input with the identifier `id`
/// ([`TvInput::id`](crate::query::TvInput::id)) in the way `method`.
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for an identifier that is empty, longer than 255 bytes or not
///   printable ASCII. Nothing was sent.
/// - Those of [`Requests::shell`].
pub async fn show_input(
    requests: &Requests,
    id: &str,
    method: InputMethod,
) -> Result<Launched, Error> {
    let command = input_command(id, method)?;
    run(requests, &command, "an input").await
}

/// Opens an app as the TV's launcher would: the activity `activity` of `package`, or the one the
/// package has for `category`.
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for a package or an activity with other characters than ASCII
///   letters, digits, `.` and `_` (an activity also `$`), an empty one, or one over 255
///   characters. Nothing was sent.
/// - Those of [`Requests::shell`].
pub async fn open_app(
    requests: &Requests,
    package: &str,
    activity: Option<&str>,
    category: Category,
) -> Result<Launched, Error> {
    let command = app_command(package, activity, category)?;
    run(requests, &command, "an app").await
}

async fn run(requests: &Requests, command: &str, what: &'static str) -> Result<Launched, Error> {
    let limits = CommandLimits {
        time: LAUNCH_TIME,
        ..CommandLimits::default()
    };
    let output = requests.shell(command, limits).await?;
    let launched = read_answer(&output);
    debug!(what, ?launched, "asked the TV to start");
    Ok(launched)
}
