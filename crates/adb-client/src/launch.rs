//! Showing an input and opening an app on a connection (design D7 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Both start an activity with the TV's `am start`, within 10 s, and return whether the TV
//! started it. For an app without a known activity the TV is first asked for it, which is a
//! second command with a time of its own. That the TV then shows the input or the app is told by the
//! queries ([`query`]; [`Inputs::shows`](crate::query::Inputs::shows) for an input).
//!
//! TVs need different ways to show an input, one of them the key of an HDMI port instead of an
//! activity. [`input_methods`] gives those of a TV in their order, and [`show_input_by`] tries
//! them; [`show_input`] is one way alone.
//!
//! ```no_run
//! use adb_client::launch::{self, Category, Launched};
//! use adb_client::query::{Product, QueryError};
//! use adb_client::Client;
//!
//! # async fn example(client: Client, input: &str) -> Result<(), QueryError> {
//! let requests = client.requests();
//! // What the TV says about itself, and the HDMI port of the input.
//! let product = Product::new("TPV", "2021/22 Philips UHD Android TV");
//! let methods = launch::input_methods(&product, Some(2));
//! let shown = launch::show_input_by(&requests, input, &methods).await?;
//! if let Launched::NotStarted { exit_code } = shown.launched {
//!     println!("the TV did not start it, last by {:?}: {exit_code:?}", shown.method);
//! }
//! let launched =
//!     launch::open_app(&requests, "com.example.tv", None, Category::LeanbackLauncher).await?;
//! assert_eq!(launched, Launched::Started);
//! # Ok(())
//! # }
//! ```

use std::time::Duration;

use tracing::debug;

pub use crate::core::input_method::{InputKey, InputMethod, TvApp, input_methods};
pub use crate::core::launch::{Category, Launched};

use crate::core::command::{CommandLimits, CommandOutput, DEFAULT_COMMAND_TIME};
use crate::core::input_method::tries_next;
use crate::core::launch::{app_command, check_package, input_command, read_answer};
use crate::query::{self, QueryError};
use crate::{Component, Error, Requests};

/// How long the TV may take to start an input or an app: 10 s. When it passes, the result is
/// [`Error::NoAnswer`], and whether the TV started it is not known.
pub const LAUNCH_TIME: Duration = DEFAULT_COMMAND_TIME;

/// Shows the input with the identifier `id`
/// ([`TvInput::id`](crate::query::TvInput::id)) in the way `method`, and in no other.
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for an identifier that is empty, longer than 255 bytes or not
///   printable ASCII, unless the method is a key, which needs none. Nothing was sent.
/// - Those of [`Requests::shell`].
pub async fn show_input(
    requests: &Requests,
    id: &str,
    method: InputMethod,
) -> Result<Launched, Error> {
    let command = input_command(id, method)?;
    let launched = read_answer(&run(requests, &command).await?);
    debug!(?method, ?launched, "asked the TV to show an input");
    Ok(launched)
}

/// How [`show_input_by`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
#[non_exhaustive]
pub struct InputShown {
    /// The method that was used: the one the TV took, or the last one it was asked with.
    pub method: InputMethod,
    /// What the TV did with it. Of a key, [`Launched::Started`] says only that the TV was given it.
    pub launched: Launched,
}

/// Shows the input with the identifier `id` by the first of `methods`
/// ([`input_methods`]) the TV takes.
///
/// The next method is tried only when the TV answered that nothing was started
/// ([`tries_next`]). After no answer or a lost connection the TV may have shown the input, so it
/// is not asked again; and a key has no such answer, so nothing follows it. Each method has
/// [`LAUNCH_TIME`].
///
/// # Errors
///
/// - [`Error::InvalidRequest`] for an identifier [`show_input`] refuses with one of the methods,
///   and for no method. Nothing was sent.
/// - Those of [`Requests::shell`], of the method that was tried last.
pub async fn show_input_by(
    requests: &Requests,
    id: &str,
    methods: &[InputMethod],
) -> Result<InputShown, Error> {
    // All of them first: a refusal sends nothing.
    let commands = methods
        .iter()
        .map(|&method| Ok((method, input_command(id, method)?)))
        .collect::<Result<Vec<_>, Error>>()?;
    let mut last = Err(Error::InvalidRequest("no method to show an input"));
    for (method, command) in commands {
        let output = run(requests, &command).await?;
        let launched = read_answer(&output);
        debug!(?method, ?launched, "asked the TV to show an input");
        last = Ok(InputShown { method, launched });
        if !tries_next(method, &output) {
            break;
        }
    }
    last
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
    let launched = read_answer(&run(requests, &command).await?);
    debug!(?launched, "asked the TV to open an app");
    Ok(launched)
}

async fn run(requests: &Requests, command: &str) -> Result<CommandOutput, Error> {
    let limits = CommandLimits {
        time: LAUNCH_TIME,
        ..CommandLimits::default()
    };
    requests.shell(command, limits).await
}
