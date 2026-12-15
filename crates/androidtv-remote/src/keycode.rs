//! Key codes and key press directions.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use crate::Error;
use crate::proto::remote::RemoteKeyCode;

pub use crate::proto::remote::RemoteDirection as Direction;

const PREFIX: &str = "KEYCODE_";

/// An Android key code as sent to the TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCode(i32);

impl KeyCode {
    /// The numeric value sent on the wire.
    #[must_use]
    pub fn value(self) -> i32 {
        self.0
    }

    /// The name of the key code, if the protocol definition has one for it.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        RemoteKeyCode::try_from(self.0)
            .ok()
            .map(|code| code.as_str_name())
    }
}

impl From<RemoteKeyCode> for KeyCode {
    fn from(code: RemoteKeyCode) -> Self {
        Self(code as i32)
    }
}

impl std::str::FromStr for KeyCode {
    type Err = Error;

    /// Parses a key code name, with or without the `KEYCODE_` prefix and in any case, or a key
    /// code number that the protocol definition knows.
    fn from_str(s: &str) -> Result<Self, Error> {
        let unknown = || Error::UnknownKeyCode(s.to_owned());
        if let Ok(number) = s.parse::<i32>() {
            return RemoteKeyCode::try_from(number)
                .map(Self::from)
                .map_err(|_| unknown());
        }
        let upper = s.to_ascii_uppercase();
        let name = if upper.starts_with(PREFIX) {
            upper
        } else {
            format!("{PREFIX}{upper}")
        };
        RemoteKeyCode::from_str_name(&name)
            .map(Self::from)
            .ok_or_else(unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_with_and_without_prefix_and_number_are_the_same_key() {
        let home: KeyCode = "HOME".parse().expect("parses");
        assert_eq!(home.value(), 3);
        assert_eq!("KEYCODE_HOME".parse::<KeyCode>().expect("parses"), home);
        assert_eq!("keycode_home".parse::<KeyCode>().expect("parses"), home);
        assert_eq!("3".parse::<KeyCode>().expect("parses"), home);
        assert_eq!(home.name(), Some("KEYCODE_HOME"));
    }

    #[test]
    fn digits_are_key_code_numbers_not_digit_keys() {
        // "0" is the key code number 0 (KEYCODE_UNKNOWN); the digit key is KEYCODE_0, number 7.
        assert_eq!("0".parse::<KeyCode>().expect("parses").value(), 0);
        assert_eq!("KEYCODE_0".parse::<KeyCode>().expect("parses").value(), 7);
    }

    #[test]
    fn unknown_names_and_numbers_are_errors() {
        assert!(matches!(
            "NOPE".parse::<KeyCode>(),
            Err(Error::UnknownKeyCode(_))
        ));
        assert!(matches!(
            "99999".parse::<KeyCode>(),
            Err(Error::UnknownKeyCode(_))
        ));
    }
}
