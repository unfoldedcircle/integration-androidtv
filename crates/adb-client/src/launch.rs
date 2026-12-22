//! Showing an input and opening an app on a connection (design D7 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Both start an activity with the TV's `am start`, within 10 s, and return whether the TV
//! started it. For an app without a known activity the TV is first asked for it, which is a
//! second command with a time of its own. That the TV then shows the input or the app is told by the queries
//! ([`query`]).
//!
//! ```no_run
//! use adb_client::launch::{self, Category, InputMethod, Launched};
//! use adb_client::{Client, query::QueryError};
//!
//! # async fn example(client: Client, input: &str) -> Result<(), QueryError> {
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
use crate::core::launch::{app_command, check_package, input_command, read_answer};
use crate::query::{self, QueryError};
use crate::{Component, Error, Requests};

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

/// Asks the TV which activity `package` has for `category`: the first in the TV's order if there
/// are several, `None` if there is none or the package is not installed.
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for a package with other characters than ASCII letters, digits,
///   `.` and `_`, an empty one, or one over 255 characters. Nothing was sent.
/// - Those of the queries ([`QueryError`]).
pub async fn find_activity(
    requests: &Requests,
    package: &str,
    category: Category,
) -> Result<Option<Component>, QueryError> {
    check_package(package)?;
    let apps = query::activities(requests, category).await?;
    let mut activities = apps.activities.into_iter();
    Ok(activities.find(|activity| activity.package() == package))
}

/// Opens an app as the TV's launcher would: the activity `activity` of `package`, or without one
/// the activity [`find_activity`] finds; [`Launched::NoActivity`] if it finds none. A caller that
/// has the activity, from [`query::apps`] or the helper, saves the TV a command by
/// giving it.
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for a package or an activity with other characters than ASCII
///   letters, digits, `.` and `_` (an activity also `$`), an empty one, or one over 255
///   characters. Nothing was sent.
/// - Without an activity, those of [`find_activity`]. The TV was not asked to start anything.
/// - Those of [`Requests::shell`].
pub async fn open_app(
    requests: &Requests,
    package: &str,
    activity: Option<&str>,
    category: Category,
) -> Result<Launched, QueryError> {
    let found;
    let activity = match activity {
        Some(activity) => activity,
        None => {
            let Some(component) = find_activity(requests, package, category).await? else {
                debug!(?category, "the package has no such activity");
                return Ok(Launched::NoActivity);
            };
            found = component;
            found.activity()
        }
    };
    let command = app_command(package, activity, category)?;
    Ok(run(requests, &command, "an app").await?)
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
