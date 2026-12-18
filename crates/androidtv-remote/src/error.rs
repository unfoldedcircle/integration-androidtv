//! Errors of the protocol client.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::sync::Arc;
use std::time::Duration;

use rustls::AlertDescription;

/// What can go wrong when talking to an Android TV.
///
/// The same type is the reason a session ended. It is `Clone`, so that
/// [`Session::closed`](crate::session::Session::closed) can hand the reason out on every call;
/// the I/O error is shared for that.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The TCP connection could not be established or broke.
    #[error("connection failed: {0}")]
    Io(#[source] Arc<std::io::Error>),

    /// The TLS handshake failed for a reason other than the TV rejecting the identity.
    #[error("TLS failed: {0}")]
    Tls(#[source] rustls::Error),

    /// The TV ended the TLS connection with an error alert during the handshake or before
    /// "remote start": it does not accept the client identity and has to be paired (again).
    #[error("the TV does not accept the client certificate (TLS alert {0:?}); pairing is required")]
    Unauthorized(AlertDescription),

    /// A session that was ready ended; the error inside says why.
    #[error("the connection to the TV was lost: {0}")]
    Lost(Box<Error>),

    /// The TV did not take a write within the limit; the connection is considered dead.
    #[error("the TV did not take a write within {0:?}")]
    WriteStalled(Duration),

    /// A voice session is open or being opened on this connection already.
    #[error("a voice session is already open")]
    VoiceBusy,

    /// The TV did not grant voice when the session was negotiated.
    #[error("the TV did not grant voice for this connection")]
    VoiceNotGranted,

    /// There is no open voice session with this identifier.
    #[error("no open voice session {0}")]
    NoVoiceSession(i32),

    /// The TV did not grant push-to-talk: it does not offer it, or it was not asked for.
    #[error("the TV did not grant push-to-talk for this connection")]
    PushToTalkNotGranted,

    /// An audio configuration the TV does not take.
    #[error("invalid voice configuration: {0}")]
    InvalidVoiceConfig(String),

    /// The TV did not grant volume when the session was negotiated.
    #[error("the TV did not grant volume for this connection")]
    VolumeNotGranted,

    /// The TV has not reported its volume yet. A volume request names the output device of that
    /// report; the TV ignores one for another device.
    #[error("the TV has not reported its volume and output device yet")]
    NoVolumeState,

    /// A volume request that cannot be sent: nothing to set, or a level beyond the protocol.
    #[error("invalid volume request: {0}")]
    InvalidVolumeRequest(&'static str),

    /// The TV did not grant text input (the input-method feature) when the session was
    /// negotiated, or it was not asked for.
    #[error("the TV did not grant text input (IME) for this connection")]
    ImeNotGranted,

    /// No text field of the TV has the focus: a text request has nothing to edit.
    #[error("no text field of the TV has the focus")]
    NoTextField,

    /// A text request that cannot be sent: the TV has not reported the field's text, or the
    /// text is beyond the protocol.
    #[error("invalid text request: {0}")]
    InvalidTextRequest(&'static str),

    /// The TV did not answer a request in time; the session stays open.
    #[error("no answer from the TV within {0:?} while {1}")]
    RequestTimedOut(Duration, &'static str),

    /// The TV did not answer in time.
    #[error("no answer from the TV within {0:?} while {1}")]
    Timeout(Duration, &'static str),

    /// The TV closed the connection.
    #[error("the TV closed the connection")]
    ConnectionClosed,

    /// No message was exchanged for too long; the connection is considered dead.
    #[error("no message from the TV for {0:?}")]
    Idle(Duration),

    /// The TV sent something the protocol does not allow at this point.
    #[error("protocol error: {0}")]
    Protocol(String),

    /// The TV answered a pairing message with an error status.
    #[error("the TV rejected pairing with status {0}")]
    PairingRejected(i32),

    /// The pairing code is not six hexadecimal characters, or does not belong to this pairing.
    #[error("invalid pairing code: {0}")]
    InvalidCode(&'static str),

    /// The client certificate or key cannot be used.
    #[error("invalid identity: {0}")]
    Identity(String),

    /// The certificate of the TV cannot be read.
    #[error("unexpected TV certificate: {0}")]
    DeviceCertificate(String),

    /// A key code name or number the protocol does not know.
    #[error("unknown key code: {0}")]
    UnknownKeyCode(String),
}

/// What the owner of a connection does with an error (design D7 of the change protocol-crate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The TV does not accept the client identity: stop, mark the device as needing pairing.
    IdentityRejected,
    /// The connection could not be established: retry.
    Unreachable,
    /// A ready session ended: retry at once.
    Lost,
    /// The TV answered a pairing message with an error status.
    PairingRejected,
    /// The pairing code has a wrong form or check characters; the pairing stays open.
    InvalidCode,
    /// The TV broke the protocol.
    Protocol,
    /// The caller asked for something that cannot be done: an unknown key, a busy or missing
    /// voice session, voice, push-to-talk or volume not granted, an audio configuration the TV
    /// does not take, a volume request before the TV reported its volume or with nothing to set,
    /// a text request without text input granted, without a focused field or its text, an
    /// identity that cannot be used.
    InvalidRequest,
    /// The TV did not answer a request in time; the session stays open.
    RequestTimedOut,
}

impl Error {
    /// What the owner of the connection does with this error.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Unauthorized(_) => ErrorKind::IdentityRejected,
            Self::Io(_) | Self::Tls(_) | Self::Timeout(..) | Self::ConnectionClosed => {
                ErrorKind::Unreachable
            }
            Self::Lost(_) | Self::Idle(_) | Self::WriteStalled(_) => ErrorKind::Lost,
            Self::PairingRejected(_) => ErrorKind::PairingRejected,
            Self::InvalidCode(_) => ErrorKind::InvalidCode,
            Self::Protocol(_) | Self::DeviceCertificate(_) => ErrorKind::Protocol,
            Self::Identity(_)
            | Self::UnknownKeyCode(_)
            | Self::VoiceBusy
            | Self::VoiceNotGranted
            | Self::NoVoiceSession(_)
            | Self::PushToTalkNotGranted
            | Self::InvalidVoiceConfig(_)
            | Self::VolumeNotGranted
            | Self::NoVolumeState
            | Self::InvalidVolumeRequest(_)
            | Self::ImeNotGranted
            | Self::NoTextField
            | Self::InvalidTextRequest(_) => ErrorKind::InvalidRequest,
            Self::RequestTimedOut(..) => ErrorKind::RequestTimedOut,
        }
    }

    /// Maps an I/O error of a TLS stream to the error it stands for.
    ///
    /// rustls reports its own errors, including alerts sent by the TV, wrapped in an
    /// [`std::io::Error`]. An error alert becomes [`Error::Unauthorized`] with the alert.
    #[must_use]
    pub fn from_io(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            return Self::ConnectionClosed;
        }
        match err.downcast::<rustls::Error>() {
            Ok(tls) => Self::from_tls(tls),
            Err(err) => Self::Io(Arc::new(err)),
        }
    }

    pub(crate) fn from_tls(err: rustls::Error) -> Self {
        match err {
            rustls::Error::AlertReceived(alert) if is_error_alert(alert) => {
                Self::Unauthorized(alert)
            }
            other => Self::Tls(other),
        }
    }
}

/// Lets the error be used by the codec; an I/O error of a TLS stream may carry a TLS error.
impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::from_io(err)
    }
}

/// Whether an alert from the TV is an error alert. Before "remote start" an error alert means the
/// TV does not accept the identity (spec "A TV that rejects the identity is told apart", design
/// D8); a clean close is not one.
fn is_error_alert(alert: AlertDescription) -> bool {
    !matches!(
        alert,
        AlertDescription::CloseNotify | AlertDescription::UserCanceled
    )
}

#[cfg(test)]
mod tests {
    use super::{Error, ErrorKind};
    use rustls::AlertDescription;
    use std::time::Duration;

    #[test]
    fn each_error_has_the_kind_of_the_design() {
        let cases = [
            (
                Error::Unauthorized(AlertDescription::HandshakeFailure),
                ErrorKind::IdentityRejected,
            ),
            (Error::ConnectionClosed, ErrorKind::Unreachable),
            (
                Error::Timeout(Duration::from_secs(10), "connecting"),
                ErrorKind::Unreachable,
            ),
            (
                Error::Lost(Box::new(Error::ConnectionClosed)),
                ErrorKind::Lost,
            ),
            (Error::Idle(Duration::from_secs(16)), ErrorKind::Lost),
            (
                Error::WriteStalled(Duration::from_secs(10)),
                ErrorKind::Lost,
            ),
            (Error::PairingRejected(400), ErrorKind::PairingRejected),
            (
                Error::InvalidCode("the code does not match"),
                ErrorKind::InvalidCode,
            ),
            (Error::Protocol("x".into()), ErrorKind::Protocol),
            (
                Error::UnknownKeyCode("NOPE".into()),
                ErrorKind::InvalidRequest,
            ),
            (Error::VoiceBusy, ErrorKind::InvalidRequest),
            (Error::VoiceNotGranted, ErrorKind::InvalidRequest),
            (Error::NoVoiceSession(3), ErrorKind::InvalidRequest),
            (Error::PushToTalkNotGranted, ErrorKind::InvalidRequest),
            (
                Error::InvalidVoiceConfig("44100 Hz".into()),
                ErrorKind::InvalidRequest,
            ),
            (Error::VolumeNotGranted, ErrorKind::InvalidRequest),
            (Error::NoVolumeState, ErrorKind::InvalidRequest),
            (
                Error::InvalidVolumeRequest("nothing to set"),
                ErrorKind::InvalidRequest,
            ),
            (Error::ImeNotGranted, ErrorKind::InvalidRequest),
            (Error::NoTextField, ErrorKind::InvalidRequest),
            (
                Error::InvalidTextRequest("the text is beyond the protocol"),
                ErrorKind::InvalidRequest,
            ),
            (
                Error::RequestTimedOut(Duration::from_secs(2), "waiting for voice begin"),
                ErrorKind::RequestTimedOut,
            ),
        ];
        for (error, kind) in cases {
            assert_eq!(error.kind(), kind, "{error}");
        }
    }

    #[test]
    fn an_alert_after_ready_is_a_lost_connection() {
        let lost = Error::Lost(Box::new(Error::Unauthorized(
            AlertDescription::InternalError,
        )));
        assert_eq!(lost.kind(), ErrorKind::Lost);
        assert!(lost.to_string().contains("lost"));
    }

    #[test]
    fn every_error_alert_rejects_the_identity_but_a_clean_close_does_not() {
        for alert in [
            AlertDescription::BadCertificate,
            AlertDescription::CertificateUnknown,
            AlertDescription::HandshakeFailure,
            AlertDescription::AccessDenied,
            AlertDescription::InternalError,
        ] {
            let error = Error::from_tls(rustls::Error::AlertReceived(alert));
            assert_eq!(error.kind(), ErrorKind::IdentityRejected, "{alert:?}");
        }
        for alert in [
            AlertDescription::CloseNotify,
            AlertDescription::UserCanceled,
        ] {
            let error = Error::from_tls(rustls::Error::AlertReceived(alert));
            assert_eq!(error.kind(), ErrorKind::Unreachable, "{alert:?}");
        }
    }

    #[test]
    fn an_invalid_code_does_not_show_the_code() {
        // The variant takes only static reasons, so no code typed by a user can end up in it.
        let error = Error::InvalidCode("the code does not belong to this pairing");
        assert!(!error.to_string().contains("1A2B3C"));
    }
}
