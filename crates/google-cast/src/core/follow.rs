//! Following the running app and the gate of its media status (design D6, D7).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The rules of the parent's `SocketClient.new_cast_status` (`socket_client.py:465-499`), with
//! one difference: a media status counts only from the followed transport and, after a join,
//! from the answer to the join's GET_STATUS on (D-CI-3).

use std::time::{Duration, Instant};

use crate::status::ReceiverStatus;

/// The app id of Audible, whose media channel is joined only a second after it is reported
/// (pychromecast#738).
pub(super) const AUDIBLE: &str = "25456794";

/// How long the join of Audible waits.
pub(super) const AUDIBLE_DELAY: Duration = Duration::from_secs(1);

/// The app the receiver status asks the client to follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) transport: String,
    pub(super) session: String,
    pub(super) app_id: Option<String>,
}

impl Target {
    /// The running app, when it talks on the media namespace and names its transport and
    /// session; `None` otherwise.
    ///
    /// The parent also follows an app without a session; without one, the gate of D7 could not
    /// tell two sessions apart and a seek could not name it.
    pub(super) fn of(status: &ReceiverStatus) -> Option<Self> {
        let app = status.app.as_ref().filter(|app| app.has_media())?;
        Some(Self {
            transport: app.transport_id.clone()?,
            session: app.session_id.clone()?,
            app_id: app.app_id.clone(),
        })
    }

    /// Whether the join waits for [`AUDIBLE_DELAY`]: Audible, and its transport not open yet.
    pub(super) fn delays_join(&self, open: bool) -> bool {
        !open && self.app_id.as_deref() == Some(AUDIBLE)
    }
}

/// The app the client follows.
#[derive(Debug, Clone)]
pub(super) struct Follow {
    /// Where its messages go and its media status comes from.
    pub(super) transport: String,
    /// Its session.
    pub(super) session: String,
    /// A number of this app, new for each app followed, so that an answer to a request sent to
    /// the app before is not taken as status of this one.
    pub(super) epoch: u64,
    /// How far the join is.
    pub(super) join: Join,
}

/// How far the join of the followed app is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Join {
    /// Nothing sent yet; the join is due at this time (Audible).
    Delayed(Instant),
    /// CONNECT and GET_STATUS sent; only the answer with this number is taken as status.
    Waiting(u32),
    /// The answer was taken, refused or did not come in time; broadcasts are taken too.
    Open,
}

impl Follow {
    /// Whether a media status from `source` is taken, and opens the gate when it is the answer
    /// the join waits for.
    ///
    /// `request_id` is the number of the message, 0 for a broadcast; `answered` is the epoch of
    /// the pending request it answered, if any.
    pub(super) fn takes(&mut self, source: &str, request_id: u32, answered: Option<u64>) -> bool {
        if source != self.transport {
            return false;
        }
        match self.join {
            Join::Delayed(_) => false,
            Join::Waiting(join) => {
                let taken = request_id == join;
                if taken {
                    self.join = Join::Open;
                }
                taken
            }
            Join::Open => request_id == 0 || answered == Some(self.epoch),
        }
    }

    /// When the delayed join is due.
    pub(super) fn due(&self) -> Option<Instant> {
        match self.join {
            Join::Delayed(at) => Some(at),
            Join::Waiting(_) | Join::Open => None,
        }
    }

    /// Opens the gate when the request `id` it waits for failed or timed out.
    pub(super) fn give_up(&mut self, id: u32) -> bool {
        let waiting = self.join == Join::Waiting(id);
        if waiting {
            self.join = Join::Open;
        }
        waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NS_MEDIA;
    use crate::status::App;

    fn status(app: Option<App>) -> ReceiverStatus {
        ReceiverStatus {
            app,
            ..ReceiverStatus::default()
        }
    }

    fn app(namespaces: &[&str], transport: Option<&str>, session: Option<&str>) -> App {
        App {
            app_id: Some("CC1AD845".into()),
            namespaces: namespaces.iter().map(|ns| (*ns).to_owned()).collect(),
            transport_id: transport.map(str::to_owned),
            session_id: session.map(str::to_owned),
            ..App::default()
        }
    }

    #[test]
    fn only_an_app_with_media_a_transport_and_a_session_is_followed() {
        let media = [NS_MEDIA];
        for (app, followed) in [
            (None, false),
            (Some(app(&media, Some("t1"), Some("s1"))), true),
            (
                Some(app(&["urn:x-cast:other"], Some("t1"), Some("s1"))),
                false,
            ),
            (Some(app(&[], Some("t1"), Some("s1"))), false),
            (Some(app(&media, None, Some("s1"))), false),
            (Some(app(&media, Some("t1"), None)), false),
        ] {
            let target = Target::of(&status(app.clone()));
            assert_eq!(target.is_some(), followed, "{app:?}");
        }
    }

    #[test]
    fn only_audible_on_a_closed_transport_waits() {
        let mut target = Target {
            transport: "t1".into(),
            session: "s1".into(),
            app_id: Some(AUDIBLE.into()),
        };
        assert!(target.delays_join(false));
        assert!(!target.delays_join(true));
        target.app_id = Some("CC1AD845".into());
        assert!(!target.delays_join(false));
    }

    #[test]
    fn the_gate_takes_the_answer_then_broadcasts_and_answers_of_this_app() {
        let mut follow = Follow {
            transport: "t1".into(),
            session: "s1".into(),
            epoch: 3,
            join: Join::Waiting(7),
        };
        assert!(
            !follow.takes("t1", 0, None),
            "a broadcast before the answer"
        );
        assert!(!follow.takes("t1", 6, Some(3)), "another answer before it");
        assert!(!follow.takes("t2", 7, Some(3)), "another transport");
        assert!(follow.takes("t1", 7, Some(3)), "the answer");
        assert_eq!(follow.join, Join::Open);
        assert!(follow.takes("t1", 0, None), "a broadcast after it");
        assert!(follow.takes("t1", 9, Some(3)), "an answer of this app");
        assert!(
            !follow.takes("t1", 9, Some(2)),
            "an answer of the app before"
        );
        assert!(!follow.takes("t1", 9, None), "an answer nobody waits for");
        assert!(!follow.takes("t2", 0, None), "another transport");
    }

    #[test]
    fn the_gate_opens_when_the_join_fails() {
        let mut follow = Follow {
            transport: "t1".into(),
            session: "s1".into(),
            epoch: 1,
            join: Join::Waiting(7),
        };
        assert!(!follow.give_up(6));
        assert!(follow.give_up(7));
        assert!(follow.takes("t1", 0, None));
    }

    #[test]
    fn a_delayed_join_takes_nothing() {
        let at = Instant::now();
        let mut follow = Follow {
            transport: "t1".into(),
            session: "s1".into(),
            epoch: 1,
            join: Join::Delayed(at),
        };
        assert_eq!(follow.due(), Some(at));
        assert!(!follow.takes("t1", 0, None));
    }
}
