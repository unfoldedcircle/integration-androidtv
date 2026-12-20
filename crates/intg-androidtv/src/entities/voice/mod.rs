//! The voice-assistant entity of a TV (`voice-assistant`; the change voice-assistant): its
//! definition with the voice profiles, its state, which follows the media-player entity, and the
//! handler of a voice session.
//!
//! The handler checks the format ([`plan::check`]), waits for the TV's connection, chooses what
//! makes the TV listen ([`plan::trigger`]), starts the session through the TV's task and passes
//! the audio to the TV as it arrives (design D1 to D8). The task owns the TV's voice session: a
//! handler that ends without finishing it, or is dropped, leaves the end to the task.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

pub mod plan;

use std::sync::Arc;
use std::time::Duration;

use androidtv_remote::ErrorKind;
use androidtv_remote::session::{VoiceConfig, VoiceStart, VoiceTrigger};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use ucr_integration::Text;
use ucr_integration::entity::{Entity, EntityHandle, VoiceAssistant, VoiceAssistantState};
use ucr_integration::voice::{VoiceError, VoiceHandler, VoiceProfile, VoiceSession};

use self::plan::{KeyInstead, Note, Offered};
use super::media_player::EntityConfig;
use super::state::{PlayerState, State};
use crate::device::commands::{CommandError, DeviceCommands, VoiceEnd, VoiceLink};

/// How long the handler waits for the task to tell how a session ended whose audio the TV
/// refused.
const END_LIMIT: Duration = Duration::from_secs(1);

/// The identifier of the voice-assistant entity of the TV `tv`: the Python driver's.
#[must_use]
pub fn entity_id(tv: &str) -> String {
    format!("voice_assistant.{tv}")
}

/// The definition of the voice-assistant entity of the TV `tv`, named `name`: the audio format of
/// design D1, no features, and the voice profiles of design D16.
#[must_use]
pub fn definition(tv: &str, name: Text, offered: Offered) -> Entity<VoiceAssistant> {
    let profiles = offered
        .profiles()
        .into_iter()
        .map(|profile| VoiceProfile::new(profile.id(), profile.name()));
    VoiceAssistant::entity(entity_id(tv), name)
        .with_audio(plan::audio())
        .with_profiles(profiles)
        .with_preferred_profile(offered.preferred().id())
}

/// The state of the voice-assistant entity for a state of the media player.
#[must_use]
pub fn voice_state(state: State) -> VoiceAssistantState {
    match state {
        State::Unknown => VoiceAssistantState::Unknown,
        State::Off => VoiceAssistantState::Off,
        State::On | State::Standby | State::Playing | State::Paused | State::Buffering => {
            VoiceAssistantState::On
        }
    }
}

/// Starts the updater of the voice-assistant entity: each change of the media player's state
/// that changes the entity's becomes an update of the SDK. It ends when the state's sender is
/// dropped or the SDK stops.
pub fn updater(
    id: String,
    entity: EntityHandle<VoiceAssistant>,
    mut state: watch::Receiver<PlayerState>,
) -> JoinHandle<()> {
    let mut shown = voice_state(state.borrow_and_update().state);
    tokio::spawn(async move {
        while state.changed().await.is_ok() {
            let next = voice_state(state.borrow_and_update().state);
            if next == shown {
                continue;
            }
            shown = next;
            if entity.update(next).await.is_err() {
                debug!(tv = %id, "the SDK has stopped: the updater of the voice entity ends");
                return;
            }
        }
    })
}

/// What the ready connection to the TV granted, as the view publishes it (design D2, D6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Granted {
    /// The TV granted voice.
    pub voice: bool,
    /// The TV granted push-to-talk.
    pub push_to_talk: bool,
    /// The TV rejected a push-to-talk session on this connection.
    pub rejected: bool,
}

/// The handler of the voice sessions of one TV.
#[derive(Clone)]
pub struct VoiceSessions {
    /// The TV's identifier, for the log.
    pub(crate) id: String,
    pub(crate) commands: DeviceCommands,
    /// The profiles the entity offers, from the stored TV.
    pub(crate) offered: watch::Receiver<Offered>,
    /// What the ready connection granted; `None` without one.
    pub(crate) connection: watch::Receiver<Option<Granted>>,
    /// The configuration of the TV's entities, with the TV's options: how long a start waits for
    /// the connection.
    pub(crate) config: watch::Receiver<Arc<EntityConfig>>,
}

impl VoiceHandler for VoiceSessions {
    async fn session(&self, mut session: VoiceSession) -> Result<(), VoiceError> {
        let tv = self.id.as_str();
        let raw = match plan::check(session.audio()) {
            Ok(raw) => raw,
            Err(refused) => {
                warn!(tv, %refused, "a voice session is refused");
                return Err(VoiceError::invalid_audio(refused.to_string()));
            }
        };
        let mut connection = self.connection.clone();
        let wait = connect_wait(&self.config.borrow());
        let granted = tokio::select! {
            () = session.aborted() => return Err(VoiceError::aborted()),
            granted = connected(&mut connection, wait) => granted,
        };
        let Some(granted) = granted else {
            info!(tv, "a voice session: the TV is not connected");
            return Err(VoiceError::service_unavailable("the TV is not connected"));
        };
        if !granted.voice {
            info!(tv, "a voice session: the TV did not grant voice");
            return Err(VoiceError::service_unavailable(
                "the TV did not grant voice on this connection",
            ));
        }
        let offered = *self.offered.borrow();
        let (trigger, note) = plan::trigger(
            session.profile_id(),
            offered,
            plan::Connection {
                granted: granted.push_to_talk,
                rejected: granted.rejected,
            },
        );
        log_note(tv, &note);
        let start = VoiceStart {
            trigger,
            config: VoiceConfig::Raw(raw),
            ..VoiceStart::default()
        };
        let first = match trigger {
            // The Remote records once the TV asked for the session (design D3).
            VoiceTrigger::Key(_) => None,
            // At once, and the TV is told at the first audio (design D3).
            VoiceTrigger::PushToTalk => {
                session.ready().await?;
                match session.next_chunk().await? {
                    Some(first) => Some(first.to_vec()),
                    None => {
                        info!(tv, "a push-to-talk session without audio: nothing was sent");
                        return Ok(());
                    }
                }
            }
        };
        let asked = Instant::now();
        let link = tokio::select! {
            () = session.aborted() => return Err(VoiceError::aborted()),
            link = self.commands.voice(start) => link.map_err(|failed| start_error(tv, &failed))?,
        };
        info!(
            tv,
            session = link.session(),
            trigger = trigger_name(trigger),
            rate = plan::SAMPLE_RATE,
            waited = ?asked.elapsed(),
            "a voice session began"
        );
        session.ready().await?;
        stream(tv, &mut session, link, first).await
    }
}

/// How long a start waits for the TV's connection, from `voice_start`: the TV's connection wait,
/// as long as the SDK holds a command of the TV while it connects (design D6 of the change
/// voice-assistant, D5 of the change connect-wait). The SDK's wait does not cover a voice start,
/// which is not an entity command.
fn connect_wait(config: &EntityConfig) -> Duration {
    Duration::from_millis(u64::from(config.options.connect_wait_ms()))
}

/// Waits for a ready connection, at most `wait`; `None` without one. With a wait of zero, only
/// a connection that is ready now counts.
async fn connected(
    connection: &mut watch::Receiver<Option<Granted>>,
    wait: Duration,
) -> Option<Granted> {
    if wait.is_zero() {
        return *connection.borrow();
    }
    let ready = tokio::time::timeout(wait, connection.wait_for(Option::is_some)).await;
    match ready {
        Ok(Ok(granted)) => *granted,
        _ => None,
    }
}

/// Passes the audio to the TV as it arrives, until the Remote or the TV ends the session.
async fn stream(
    tv: &str,
    session: &mut VoiceSession,
    mut link: VoiceLink,
    first: Option<Vec<u8>>,
) -> Result<(), VoiceError> {
    let mut chunks = 0_usize;
    let mut bytes = 0_usize;
    let mut next = first;
    loop {
        if let Some(chunk) = next.take() {
            chunks += 1;
            bytes += chunk.len();
            if let Err(failed) = link.send(chunk).await {
                debug!(tv, error = %failed, "the TV took no more audio");
                let end = tokio::time::timeout(END_LIMIT, link.ended()).await;
                return match end {
                    Ok(end) => ended(tv, end, chunks),
                    Err(_) => Err(VoiceError::unexpected("the TV took no more audio")),
                };
            }
        }
        let read = tokio::select! {
            biased;
            end = link.ended() => return ended(tv, end, chunks),
            read = session.next_chunk() => read,
        };
        // An aborted session drops the link: the task ends the TV's session.
        match read? {
            Some(chunk) => next = Some(chunk.to_vec()),
            None => {
                let finished = link.finish().await;
                debug!(tv, chunks, bytes, "the audio of the voice session");
                return match finished {
                    Ok(()) => {
                        info!(tv, chunks, "the Remote ended the voice session");
                        Ok(())
                    }
                    Err(failed) => {
                        info!(tv, error = %failed, "the voice session ended with an error");
                        Err(VoiceError::unexpected("the connection to the TV was lost"))
                    }
                };
            }
        }
    }
}

/// The result of a session that ended without the handler (design D7, D8).
fn ended(tv: &str, end: VoiceEnd, chunks: usize) -> Result<(), VoiceError> {
    match end {
        VoiceEnd::ByTv => {
            info!(tv, chunks, "the TV ended the voice session");
            Ok(())
        }
        // The task logged the warning.
        VoiceEnd::Rejected => Err(VoiceError::service_unavailable(
            "the TV could not start push-to-talk: choose the voice profile \"Voice search\"",
        )),
        VoiceEnd::Lost => {
            info!(tv, chunks, "the voice session ended with the connection");
            Err(VoiceError::unexpected("the connection to the TV was lost"))
        }
    }
}

/// The error of a start the task did not begin (design D8).
fn start_error(tv: &str, failed: &CommandError) -> VoiceError {
    info!(tv, error = %failed, "the voice session did not begin");
    let message = failed.to_string();
    match failed {
        CommandError::Failed(ErrorKind::RequestTimedOut) => VoiceError::timeout(message),
        CommandError::NotConnected
        | CommandError::NeedsPairing
        | CommandError::Busy
        | CommandError::Stopped
        | CommandError::VoiceNotGranted
        | CommandError::ShieldNotConnected => VoiceError::service_unavailable(message),
        _ => VoiceError::unexpected(message),
    }
}

/// Logs why a session does not do what the Remote named (design D2, D14).
fn log_note(tv: &str, note: &Note) {
    if let Some(profile) = &note.unknown {
        warn!(
            tv,
            profile, "the Remote named an unknown voice profile: the preferred one is used"
        );
    }
    match note.key_instead {
        Some(KeyInstead::NotGranted) => info!(
            tv,
            "the TV did not grant push-to-talk on this connection: the search key is used"
        ),
        Some(KeyInstead::Rejected) => info!(
            tv,
            "the TV rejected push-to-talk on this connection: the search key is used"
        ),
        None => {}
    }
}

fn trigger_name(trigger: VoiceTrigger) -> &'static str {
    match trigger {
        VoiceTrigger::Key(_) => "search key",
        VoiceTrigger::PushToTalk => "push-to-talk",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn the_definition_has_the_audio_and_the_profiles_of_the_tv() {
        let defined = |push_to_talk| -> Value {
            let entity = definition(
                "0A1B2C3D4E01",
                Text::en("Living room Voice Command"),
                Offered { push_to_talk },
            );
            entity.definition()
        };
        let with = defined(true);
        assert_eq!(with["entity_id"], "voice_assistant.0A1B2C3D4E01");
        assert_eq!(
            with["options"]["audio_cfg"],
            json!({"channels": 1, "sample_rate": 16000, "sample_format": "I16"})
        );
        assert_eq!(
            with["options"]["profiles"],
            json!([
                {"id": "ptt", "name": "Push-to-talk"},
                {"id": "search", "name": "Voice search"}
            ])
        );
        assert_eq!(with["options"]["preferred_profile"], "ptt");
        let without = defined(false);
        assert_eq!(
            without["options"]["profiles"],
            json!([{"id": "search", "name": "Voice search"}])
        );
        assert_eq!(without["options"]["preferred_profile"], "search");
    }

    #[test]
    fn the_state_follows_the_media_player() {
        assert_eq!(voice_state(State::Unknown), VoiceAssistantState::Unknown);
        assert_eq!(voice_state(State::Off), VoiceAssistantState::Off);
        for on in [
            State::On,
            State::Standby,
            State::Playing,
            State::Paused,
            State::Buffering,
        ] {
            assert_eq!(voice_state(on), VoiceAssistantState::On, "{on:?}");
        }
    }

    #[test]
    fn each_error_of_a_start_has_its_result() {
        use ucr_integration::voice::VoiceErrorKind;

        let kind = |failed: CommandError| start_error("tv", &failed).kind();
        assert_eq!(
            kind(CommandError::Failed(ErrorKind::RequestTimedOut)),
            VoiceErrorKind::Timeout
        );
        for unavailable in [
            CommandError::NotConnected,
            CommandError::NeedsPairing,
            CommandError::Busy,
            CommandError::Stopped,
            CommandError::VoiceNotGranted,
        ] {
            assert_eq!(
                kind(unavailable),
                VoiceErrorKind::ServiceUnavailable,
                "{unavailable:?}"
            );
        }
        assert_eq!(
            kind(CommandError::Failed(ErrorKind::InvalidRequest)),
            VoiceErrorKind::Unexpected
        );
        assert!(ended("tv", VoiceEnd::ByTv, 3).is_ok());
        let rejected = ended("tv", VoiceEnd::Rejected, 0).expect_err("an error");
        assert_eq!(rejected.kind(), VoiceErrorKind::ServiceUnavailable);
        let lost = ended("tv", VoiceEnd::Lost, 2).expect_err("an error");
        assert_eq!(lost.kind(), VoiceErrorKind::Unexpected);
    }
}
