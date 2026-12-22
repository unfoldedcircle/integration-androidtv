//! The queries of the TV's shell on a connection (design D2 of the change adb-helper): one
//! function per query of [`core::query`](crate::core::query).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Each function runs one fixed command that only reads, within 10 s and a limit of its output,
//! and returns the value or a [`QueryError`]. "Nothing in front", "no session", "no input shown"
//! and "no apps" are values, told apart from an output that is not recognised.
//!
//! The queries work on every TV with ADB, also on one without `shell_v2`. The exit code is not
//! used: a `grep` that finds nothing ends with 1.
//!
//! ```no_run
//! use adb_client::{Client, query};
//!
//! # async fn example(client: Client) -> Result<(), query::QueryError> {
//! let requests = client.requests();
//! let foreground = query::foreground(&requests).await?;
//! if foreground.wakefulness.in_use()
//!     && let Some(activity) = foreground.activity
//! {
//!     println!("in front: {}", activity.package());
//! }
//! let media = query::media(&requests).await?;
//! for session in &media.sessions {
//!     println!("{}: {:?} at {:?}", session.package, session.state, session.position_at(media.clock));
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Nothing a TV prints is logged but the package of the app in front (design D17).

use tokio::time::Instant;
use tracing::debug;

pub use crate::core::query::apps::Apps;
pub use crate::core::query::foreground::Foreground;
pub use crate::core::query::input_labels::{InputLabel, InputLabels};
pub use crate::core::query::inputs::{Inputs, TvInput};
pub use crate::core::query::media::{Media, MediaSession};
pub use crate::core::query::product::Product;

use crate::core::launch::Category;
use crate::core::query::{Query, apps, decode, foreground, input_labels, inputs, media, product};
use crate::{Error, Requests};

/// Why a query has no value (design D2).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QueryError {
    /// The output holds no line the crate knows: another print form of Android, or a TV without
    /// the service. Asking again on this connection does not help.
    #[error("the TV's output of the query \"{query}\" is not recognised")]
    Unrecognised {
        /// The name of the query ([`Query::name`]).
        query: &'static str,
    },
    /// The output reached its limit and the command was ended: the query failed. The connection
    /// stays open.
    #[error("the TV's output of the query \"{query}\" is over {limit} bytes")]
    Cut {
        /// The name of the query ([`Query::name`]).
        query: &'static str,
        /// The limit of the output in bytes ([`Query::output`]).
        limit: usize,
    },
    /// The command had no answer; the errors are those of [`Requests::shell`].
    #[error(transparent)]
    Client(#[from] Error),
}

/// Asks for the app in front and the TV's wakefulness.
///
/// The TV names the last app also while it is in standby: show an app only while
/// [`Wakefulness::in_use`](crate::Wakefulness::in_use) is true.
///
/// # Errors
///
/// Those of [`QueryError`]. The connection stays open with each of them, unless it is the reason
/// the connection ended for.
pub async fn foreground(requests: &Requests) -> Result<Foreground, QueryError> {
    let foreground = run(requests, &foreground::QUERY, foreground::parse, |value| {
        usize::from(value.activity.is_some())
    })
    .await?;
    debug!(
        package = foreground.activity.as_ref().map(|activity| activity.package()),
        wakefulness = ?foreground.wakefulness,
        "the app in front"
    );
    Ok(foreground)
}

/// Asks for the TV's media sessions with their states, positions and titles, and the TV's clock.
///
/// # Errors
///
/// As for [`foreground`](fn@foreground).
pub async fn media(requests: &Requests) -> Result<Media, QueryError> {
    run(requests, &media::QUERY, media::parse, |value| {
        value.sessions.len()
    })
    .await
}

/// Asks for the TV's inputs with kind, HDMI port and state, and the input being shown.
///
/// # Errors
///
/// As for [`foreground`](fn@foreground).
pub async fn inputs(requests: &Requests) -> Result<Inputs, QueryError> {
    run(requests, &inputs::QUERY, inputs::parse, |value| {
        value.inputs.len()
    })
    .await
}

/// Asks for the labels the user gave the TV's inputs, and for the inputs the user hid, of the user
/// account the TV shows. The TV's own labels are told by the helper only
/// ([`Helper::inputs`](crate::helper::Helper::inputs)), which cannot read these.
///
/// The form of the settings it reads is from Android's source and not checked on a TV yet.
///
/// # Errors
///
/// As for [`foreground`](fn@foreground).
pub async fn input_labels(requests: &Requests) -> Result<InputLabels, QueryError> {
    run(
        requests,
        &input_labels::QUERY,
        input_labels::parse,
        |value| value.labels.len() + value.hidden.len(),
    )
    .await
}

/// Asks for the activities the TV's launcher offers. They have no names: the TV's shell does not
/// print them.
///
/// # Errors
///
/// As for [`foreground`](fn@foreground).
pub async fn apps(requests: &Requests) -> Result<Apps, QueryError> {
    activities(requests, Category::LeanbackLauncher).await
}

/// Asks for the activities with `category`: [`apps`](fn@apps) for either launcher.
pub(crate) async fn activities(
    requests: &Requests,
    category: Category,
) -> Result<Apps, QueryError> {
    run(requests, category.activities(), apps::parse, |value| {
        value.activities.len()
    })
    .await
}

/// Asks for the TV's manufacturer and model, which decide how an input is shown
/// ([`launch::input_methods`](crate::launch::input_methods)). A caller that has both from another
/// source does not need to ask ([`Product::new`]).
///
/// # Errors
///
/// As for [`foreground`](fn@foreground).
pub async fn product(requests: &Requests) -> Result<Product, QueryError> {
    run(requests, &product::QUERY, product::parse, |value| {
        usize::from(value.manufacturer.is_some()) + usize::from(value.model.is_some())
    })
    .await
}

/// Runs the command of `query` and reads its output. `entries` counts what was read, for the
/// log.
async fn run<T>(
    requests: &Requests,
    query: &Query,
    parse: fn(&str) -> Option<T>,
    entries: fn(&T) -> usize,
) -> Result<T, QueryError> {
    let started = Instant::now();
    let output = requests.shell(query.command, query.limits()).await?;
    let bytes = output.stdout.len();
    let time = started.elapsed();
    if output.cut {
        debug!(query = query.name, bytes, ?time, "the output was cut");
        return Err(QueryError::Cut {
            query: query.name,
            limit: query.output,
        });
    }
    let Some(value) = parse(&decode(&output.stdout)) else {
        debug!(
            query = query.name,
            bytes,
            ?time,
            "the output is not recognised"
        );
        return Err(QueryError::Unrecognised { query: query.name });
    };
    let entries = entries(&value);
    debug!(query = query.name, bytes, ?time, entries, "a query");
    Ok(value)
}
