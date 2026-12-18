//! The pure decisions of a voice session (design D1, D2 and D16 of the change voice-assistant):
//! whether the audio of a session is taken, which voice profiles the entity offers, and what makes
//! the TV listen.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;

use androidtv_remote::keycode::KeyCode;
use androidtv_remote::proto::remote::RemoteKeyCode;
use androidtv_remote::session::{RawConfig, VoiceTrigger};
use ucr_integration::voice::{AudioConfig, SampleFormat};

/// The sample rate the entity asks for and the TV is told: 16 kHz, the Integration API's default
/// (design D1).
pub const SAMPLE_RATE: u32 = 16_000;

/// The audio bytes in one "voice payload" message to the TV: the size tested on a device.
pub const CHUNK: usize = 200;

/// The identifier of the voice profile "Push-to-talk".
pub const PUSH_TO_TALK: &str = "ptt";

/// The name of the voice profile "Push-to-talk"; the same in every language (design D10).
pub const PUSH_TO_TALK_NAME: &str = "Push-to-talk";

/// The identifier of the voice profile "Voice search".
pub const VOICE_SEARCH: &str = "search";

/// The name of the voice profile "Voice search"; the same in every language (design D10).
pub const VOICE_SEARCH_NAME: &str = "Voice search";

/// The audio format the entity states: one channel of signed 16-bit samples at 16 kHz.
#[must_use]
pub fn audio() -> AudioConfig {
    AudioConfig::new(1, SAMPLE_RATE, SampleFormat::I16)
}

/// Audio in a format the driver does not take: nothing is sent to the TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub AudioConfig);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Refused(audio) = self;
        write!(
            f,
            "audio of {} channels at {} Hz, {:?}: only 1 channel at {SAMPLE_RATE} Hz, I16 is taken",
            audio.channels, audio.sample_rate, audio.sample_format
        )
    }
}

/// Checks the format of a session (design D1): one channel of signed 16-bit samples at 16 kHz
/// gives the TV's configuration, 16000 Hz in chunks of 200 bytes; any other format is refused.
/// The audio is never converted.
///
/// # Errors
///
/// [`Refused`] for any other format.
pub fn check(audio: AudioConfig) -> Result<RawConfig, Refused> {
    if audio.channels != 1
        || audio.sample_rate != SAMPLE_RATE
        || audio.sample_format != SampleFormat::I16
    {
        return Err(Refused(audio));
    }
    RawConfig::new(SAMPLE_RATE, CHUNK).map_err(|_| Refused(audio))
}

/// A voice profile of the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// "Push-to-talk": a session of the driver's own, without a key, at the first audio.
    PushToTalk,
    /// "Voice search": the search key, after which the TV asks for a session.
    VoiceSearch,
}

impl Profile {
    /// The identifier the Remote sends in `voice_start`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Profile::PushToTalk => PUSH_TO_TALK,
            Profile::VoiceSearch => VOICE_SEARCH,
        }
    }

    /// The name the user sees.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Profile::PushToTalk => PUSH_TO_TALK_NAME,
            Profile::VoiceSearch => VOICE_SEARCH_NAME,
        }
    }
}

/// The voice profiles the entity offers for a TV (design D16): "Push-to-talk" (preferred) and
/// "Voice search" for a TV stored as offering push-to-talk, "Voice search" alone otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offered {
    /// Whether the TV is stored as offering push-to-talk.
    pub push_to_talk: bool,
}

impl Offered {
    /// The profiles, the preferred one first.
    #[must_use]
    pub fn profiles(self) -> Vec<Profile> {
        if self.push_to_talk {
            vec![Profile::PushToTalk, Profile::VoiceSearch]
        } else {
            vec![Profile::VoiceSearch]
        }
    }

    /// The profile used when the Remote names none, or one that is not offered.
    #[must_use]
    pub fn preferred(self) -> Profile {
        if self.push_to_talk {
            Profile::PushToTalk
        } else {
            Profile::VoiceSearch
        }
    }

    /// The offered profile with this identifier.
    fn find(self, id: &str) -> Option<Profile> {
        self.profiles()
            .into_iter()
            .find(|profile| profile.id() == id)
    }
}

/// What the connection allows for push-to-talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    /// Whether the TV granted push-to-talk on the connection.
    pub granted: bool,
    /// Whether the TV rejected a push-to-talk session on the connection.
    pub rejected: bool,
}

/// Why a session does not do what the Remote named, for the log. Empty when it does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Note {
    /// The profile the Remote named that the entity does not offer: the preferred one is used.
    pub unknown: Option<String>,
    /// Why push-to-talk is not used and the search key is.
    pub key_instead: Option<KeyInstead>,
}

/// Why a push-to-talk session uses the search key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInstead {
    /// The TV did not grant push-to-talk on this connection.
    NotGranted,
    /// The TV rejected push-to-talk on this connection.
    Rejected,
}

/// The search key, after which the TV asks for a voice session.
#[must_use]
pub fn search_key() -> KeyCode {
    RemoteKeyCode::KeycodeSearch.into()
}

/// What makes the TV listen for a session (design D2): the profile the Remote named, the
/// preferred one when it named none or one the entity does not offer; push-to-talk only while
/// the connection granted it and the TV did not reject it, the search key otherwise.
#[must_use]
pub fn trigger(
    profile_id: Option<&str>,
    offered: Offered,
    connection: Connection,
) -> (VoiceTrigger, Note) {
    let (profile, unknown) = match profile_id {
        None => (offered.preferred(), None),
        Some(id) => match offered.find(id) {
            Some(profile) => (profile, None),
            None => (offered.preferred(), Some(id.to_owned())),
        },
    };
    let key_instead = match profile {
        Profile::VoiceSearch => None,
        Profile::PushToTalk if !connection.granted => Some(KeyInstead::NotGranted),
        Profile::PushToTalk if connection.rejected => Some(KeyInstead::Rejected),
        Profile::PushToTalk => {
            let note = Note {
                unknown,
                key_instead: None,
            };
            return (VoiceTrigger::PushToTalk, note);
        }
    };
    (
        VoiceTrigger::Key(search_key()),
        Note {
            unknown,
            key_instead,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_channel_of_i16_at_16_khz_is_taken() {
        let taken = check(audio()).expect("taken");
        assert_eq!((taken.sample_rate(), taken.chunk()), (16_000, 200));
        let refused = [
            AudioConfig::new(1, 8_000, SampleFormat::I16),
            AudioConfig::new(1, 11_025, SampleFormat::I16),
            AudioConfig::new(1, 22_050, SampleFormat::I16),
            AudioConfig::new(1, 24_000, SampleFormat::I16),
            AudioConfig::new(1, 44_100, SampleFormat::I16),
            AudioConfig::new(1, 48_000, SampleFormat::I16),
            AudioConfig::new(2, 16_000, SampleFormat::I16),
            AudioConfig::new(1, 16_000, SampleFormat::U8),
            AudioConfig::new(1, 16_000, SampleFormat::I32),
            AudioConfig::new(1, 16_000, SampleFormat::F32),
        ];
        for audio in refused {
            assert_eq!(check(audio), Err(Refused(audio)), "{audio:?}");
        }
    }

    #[test]
    fn the_profiles_follow_the_stored_push_to_talk_support() {
        let with = Offered { push_to_talk: true };
        assert_eq!(with.profiles(), [Profile::PushToTalk, Profile::VoiceSearch]);
        assert_eq!(with.preferred(), Profile::PushToTalk);
        let without = Offered {
            push_to_talk: false,
        };
        assert_eq!(without.profiles(), [Profile::VoiceSearch]);
        assert_eq!(without.preferred(), Profile::VoiceSearch);
        assert_eq!(
            (Profile::PushToTalk.id(), Profile::PushToTalk.name()),
            ("ptt", "Push-to-talk")
        );
        assert_eq!(
            (Profile::VoiceSearch.id(), Profile::VoiceSearch.name()),
            ("search", "Voice search")
        );
    }

    #[test]
    fn the_trigger_of_every_profile_and_connection() {
        let ptt = VoiceTrigger::PushToTalk;
        let key = VoiceTrigger::Key(search_key());
        let note = |unknown: Option<&str>, key_instead: Option<KeyInstead>| Note {
            unknown: unknown.map(str::to_owned),
            key_instead,
        };
        let none = || note(None, None);
        let not_granted = Some(KeyInstead::NotGranted);
        let after_rejection = Some(KeyInstead::Rejected);
        let granted = Connection {
            granted: true,
            rejected: false,
        };
        let denied = Connection {
            granted: false,
            rejected: false,
        };
        let rejected = Connection {
            granted: true,
            rejected: true,
        };
        let with = Offered { push_to_talk: true };
        let without = Offered {
            push_to_talk: false,
        };
        let table = [
            // The TV offers push-to-talk: `ptt` is preferred.
            (None, with, granted, ptt, none()),
            (Some("ptt"), with, granted, ptt, none()),
            (Some("search"), with, granted, key, none()),
            (
                Some("assistant"),
                with,
                granted,
                ptt,
                note(Some("assistant"), None),
            ),
            (None, with, denied, key, note(None, not_granted)),
            (Some("ptt"), with, denied, key, note(None, not_granted)),
            (Some("search"), with, denied, key, none()),
            (
                Some("assistant"),
                with,
                denied,
                key,
                note(Some("assistant"), not_granted),
            ),
            (None, with, rejected, key, note(None, after_rejection)),
            (
                Some("ptt"),
                with,
                rejected,
                key,
                note(None, after_rejection),
            ),
            (Some("search"), with, rejected, key, none()),
            // The TV is stored without push-to-talk: `search` alone, also for a `ptt` choice
            // that went stale.
            (None, without, granted, key, none()),
            (Some("ptt"), without, granted, key, note(Some("ptt"), None)),
            (Some("search"), without, granted, key, none()),
            (
                Some("assistant"),
                without,
                granted,
                key,
                note(Some("assistant"), None),
            ),
            (Some("search"), without, denied, key, none()),
            (Some("search"), without, rejected, key, none()),
        ];
        for (profile, offered, connection, expected, note) in table {
            assert_eq!(
                trigger(profile, offered, connection),
                (expected, note),
                "{profile:?} {offered:?} {connection:?}"
            );
        }
    }
}
