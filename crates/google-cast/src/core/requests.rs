//! The requests on the wire and who waits for their answers (design D10).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! Each GET_STATUS, SEEK and SET_VOLUME carries a request number. The number starts at 1,
//! increases, wraps and skips 0, which marks a broadcast, and a number that is still pending. At
//! most [`COMMAND_QUEUE`](crate::COMMAND_QUEUE) requests of the caller and one receiver and one
//! media GET_STATUS of the core are pending, so a number is never used twice at a time.

use std::time::Instant;

use crate::REQUEST_TIMEOUT;

/// The number the caller gives a request; its reply carries it back.
pub type RequestId = u64;

/// Who waits for an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    /// A request of the caller.
    Caller(RequestId),
    /// The core's own receiver GET_STATUS: at the start and after a CLOSE of the receiver.
    Receiver,
    /// The core's own media GET_STATUS: the join of an app, a refresh, or the question whether an app
    /// still plays.
    Media,
}

/// A request that was sent and has no answer yet.
#[derive(Debug, Clone)]
pub(super) struct Pending {
    /// The request number on the wire.
    pub(super) id: u32,
    /// The namespace the answer comes on.
    pub(super) namespace: &'static str,
    /// Who waits.
    pub(super) owner: Owner,
    /// The app followed when it was sent (see `Follow::epoch`).
    pub(super) epoch: u64,
    /// When it fails without an answer.
    pub(super) deadline: Instant,
}

/// The pending requests and the next request number.
#[derive(Debug)]
pub(super) struct Requests {
    next: u32,
    pending: Vec<Pending>,
}

impl Requests {
    pub(super) fn new() -> Self {
        Self {
            next: 1,
            pending: Vec::new(),
        }
    }

    /// Registers a request sent at `now` and returns its number.
    ///
    /// A request of the core replaces the pending one of the same owner, so that the core never
    /// waits for more than one of each.
    pub(super) fn open(
        &mut self,
        namespace: &'static str,
        owner: Owner,
        epoch: u64,
        now: Instant,
    ) -> u32 {
        if !matches!(owner, Owner::Caller(_)) {
            self.cancel(owner);
        }
        let id = self.next_id();
        self.pending.push(Pending {
            id,
            namespace,
            owner,
            epoch,
            deadline: now + REQUEST_TIMEOUT,
        });
        id
    }

    /// Removes and returns the request a message with `id` on `namespace` answers.
    pub(super) fn answer(&mut self, id: u32, namespace: &str) -> Option<Pending> {
        let at = self
            .pending
            .iter()
            .position(|p| p.id == id && p.namespace == namespace)?;
        Some(self.pending.remove(at))
    }

    /// Removes and returns the requests whose time ran out at `now`, oldest first.
    pub(super) fn expire(&mut self, now: Instant) -> Vec<Pending> {
        let (expired, pending) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| p.deadline <= now);
        self.pending = pending;
        expired
    }

    /// Forgets the pending request of a core `owner`, if there is one.
    pub(super) fn cancel(&mut self, owner: Owner) {
        self.pending.retain(|p| p.owner != owner);
    }

    /// Removes and returns every pending request, at the end of the connection.
    pub(super) fn drain(&mut self) -> Vec<Pending> {
        std::mem::take(&mut self.pending)
    }

    /// Whether a request of `owner` is pending.
    pub(super) fn has(&self, owner: Owner) -> bool {
        self.pending.iter().any(|p| p.owner == owner)
    }

    /// How many requests of the caller are pending.
    pub(super) fn callers(&self) -> usize {
        self.pending
            .iter()
            .filter(|p| matches!(p.owner, Owner::Caller(_)))
            .count()
    }

    /// When the first pending request fails.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.pending.iter().map(|p| p.deadline).min()
    }

    /// The next number: not 0 and not pending.
    fn next_id(&mut self) -> u32 {
        loop {
            let id = self.next;
            self.next = self.next.wrapping_add(1).max(1);
            // At most 18 are pending, so this ends after at most 19 rounds.
            if !self.pending.iter().any(|p| p.id == id) {
                return id;
            }
        }
    }
}

#[cfg(test)]
impl Requests {
    /// How many requests of the core are pending.
    pub(super) fn core(&self) -> usize {
        self.pending.len() - self.callers()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NS_MEDIA, NS_RECEIVER};
    use std::time::Duration;

    #[test]
    fn numbers_start_at_one_and_increase() {
        let now = Instant::now();
        let mut r = Requests::new();
        let ids: Vec<u32> = (0..3)
            .map(|i| r.open(NS_RECEIVER, Owner::Caller(i), 0, now))
            .collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn numbers_wrap_and_skip_zero_and_the_pending_ones() {
        let now = Instant::now();
        let mut r = Requests::new();
        // 1 stays pending across the wrap.
        assert_eq!(r.open(NS_RECEIVER, Owner::Caller(0), 0, now), 1);
        r.next = u32::MAX;
        assert_eq!(r.open(NS_RECEIVER, Owner::Caller(1), 0, now), u32::MAX);
        assert_eq!(r.open(NS_RECEIVER, Owner::Caller(2), 0, now), 2);
    }

    #[test]
    fn a_request_of_the_core_replaces_its_pending_one() {
        let now = Instant::now();
        let mut r = Requests::new();
        r.open(NS_MEDIA, Owner::Media, 1, now);
        r.open(NS_MEDIA, Owner::Media, 2, now);
        r.open(NS_RECEIVER, Owner::Receiver, 0, now);
        r.open(NS_RECEIVER, Owner::Caller(7), 0, now);
        r.open(NS_RECEIVER, Owner::Caller(8), 0, now);
        assert_eq!(r.core(), 2);
        assert_eq!(r.callers(), 2);
        assert!(r.answer(1, NS_MEDIA).is_none(), "replaced");
        assert_eq!(r.answer(2, NS_MEDIA).map(|p| p.epoch), Some(2));
    }

    #[test]
    fn an_answer_needs_the_number_and_the_namespace() {
        let now = Instant::now();
        let mut r = Requests::new();
        let id = r.open(NS_RECEIVER, Owner::Caller(5), 0, now);
        assert!(r.answer(id, NS_MEDIA).is_none());
        assert!(r.answer(id + 1, NS_RECEIVER).is_none());
        assert_eq!(
            r.answer(id, NS_RECEIVER).map(|p| p.owner),
            Some(Owner::Caller(5))
        );
        assert!(r.answer(id, NS_RECEIVER).is_none(), "answered once");
    }

    #[test]
    fn a_request_expires_after_the_request_limit() {
        let now = Instant::now();
        let mut r = Requests::new();
        r.open(NS_RECEIVER, Owner::Caller(1), 0, now);
        r.open(
            NS_RECEIVER,
            Owner::Caller(2),
            0,
            now + Duration::from_secs(1),
        );
        assert_eq!(r.deadline(), Some(now + REQUEST_TIMEOUT));
        assert!(
            r.expire(now + REQUEST_TIMEOUT - Duration::from_millis(1))
                .is_empty()
        );
        let expired = r.expire(now + REQUEST_TIMEOUT);
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].owner, Owner::Caller(1));
        assert_eq!(r.callers(), 1);
    }
}
