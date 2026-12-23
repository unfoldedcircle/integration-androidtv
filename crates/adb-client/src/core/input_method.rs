//! The ways to show an input, and which of them a TV gets in which order, without I/O (design D7
//! of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! | TV | Input | Methods, in their order |
//! |---|---|---|
//! | Philips | every | [`TvApp::Philips`], the plain address |
//! | Sony | HDMI 1 to 4 | [`TvApp::Sony`], [the key](InputKey), the plain address |
//! | Sony | every other | [`TvApp::Sony`], the plain address |
//! | every other | every | the plain address |
//!
//! The next method is tried only after an answer that says that nothing was started
//! ([`tries_next`]). A key has no such answer, so nothing follows it by itself: the methods after
//! it are what a person can try.

use super::command::CommandOutput;
use super::launch::has_error_line;
use super::query::product::Product;

/// How an input is shown. TVs of different vendors need different ways; [`input_methods`] gives
/// those of a TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum InputMethod {
    /// Views the address of the input in Android's TV input framework, the one Android's own
    /// `TvContract.buildChannelUriForPassthroughInput` builds, and leaves it to the TV which app
    /// shows it. Works on two Hisense TVs with Android 14; does not switch a Philips 48OLED806.
    #[default]
    Passthrough,
    /// Views the same address with the TV's own TV app.
    TvApp(TvApp),
    /// Presses the key of an HDMI port. It needs the port, not the identifier of the input. The
    /// TV does not say whether it took the key.
    Key(InputKey),
}

/// The TV app of a vendor that shows an input when it is named. A TV without it answers that the
/// activity does not exist, and starts nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TvApp {
    /// The one of Philips TVs (TP Vision). In use on a 48OLED806 (Android 11).
    Philips,
    /// The one of Sony TVs. Works on an XR-77A80J (Android 12), also from another app.
    Sony,
}

impl TvApp {
    /// The activity that is started, as `<package>/<activity>`.
    #[must_use]
    pub fn component(self) -> &'static str {
        match self {
            Self::Philips => "org.droidtv.playtv/.PlayTvActivity",
            Self::Sony => "com.sony.dtv.tvx/.MainActivity",
        }
    }

    /// The TV app of the TV `product`, if the crate knows one. The manufacturer decides before
    /// the model.
    ///
    /// Only what the TV says about itself counts:
    /// - A Philips TV names its maker as the manufacturer: `TPV`, for TP Vision, also `TP
    ///   Vision`. The brand is in its model ("2021/22 Philips UHD Android TV"), so either will
    ///   do. TPV builds TVs of other brands too: such a TV does not have the activity, says so,
    ///   and gets the plain address after it.
    /// - A Sony TV has the manufacturer `Sony` and a model that begins with `BRAVIA`.
    ///
    /// The identifiers of the inputs do not count. A Philips TV has those of the chip's maker
    /// (`com.mediatek.tvinput`, `com.mediatek.tis`), and TVs of other vendors with the same ones
    /// do not have the activity of Philips, or need the plain address.
    #[must_use]
    pub fn of(product: &Product) -> Option<Self> {
        let manufacturer = product.manufacturer.as_deref().unwrap_or_default();
        let model = product.model.as_deref().unwrap_or_default();
        if has_word(manufacturer, "Sony") {
            Some(Self::Sony)
        } else if ["TPV", "Philips"].iter().any(|w| has_word(manufacturer, w))
            || manufacturer.trim().eq_ignore_ascii_case("TP Vision")
        {
            Some(Self::Philips)
        } else if has_word(model, "BRAVIA") {
            Some(Self::Sony)
        } else if has_word(model, "Philips") {
            Some(Self::Philips)
        } else {
            None
        }
    }
}

/// The key of an HDMI port, 1 to 4. These are the only keys the crate sends: there is no general
/// key command (ADR 0011).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputKey(u8);

impl InputKey {
    /// The key of the HDMI port `port`; `None` for a port Android has no key for.
    #[must_use]
    pub fn hdmi(port: u8) -> Option<Self> {
        (1..=4).contains(&port).then_some(Self(port))
    }

    /// The HDMI port.
    #[must_use]
    pub fn port(self) -> u8 {
        self.0
    }
}

/// The methods to show an input on the TV `product`, in the order they are tried; never empty.
/// `port` is the HDMI port of the input ([`TvInput::port`](super::query::inputs::TvInput::port)),
/// `None` for another kind or if it is not known.
///
/// A TV that is not recognised ([`TvApp::of`]) gets the plain address alone.
///
/// ```
/// use adb_client::core::input_method::{InputKey, InputMethod, TvApp, input_methods};
/// use adb_client::core::query::product::Product;
///
/// let philips = Product::new("TPV", "2021/22 Philips UHD Android TV");
/// assert_eq!(
///     input_methods(&philips, Some(2)),
///     [InputMethod::TvApp(TvApp::Philips), InputMethod::Passthrough]
/// );
/// let other = Product::new("Hisense", "Smart TV");
/// assert_eq!(input_methods(&other, Some(2)), [InputMethod::Passthrough]);
/// ```
#[must_use]
pub fn input_methods(product: &Product, port: Option<u8>) -> Vec<InputMethod> {
    let app = TvApp::of(product);
    let mut methods = Vec::with_capacity(3);
    // Before the key, because the TV says when it does not have the app.
    methods.extend(app.map(InputMethod::TvApp));
    // Over ADB the keys work on a Sony XR-77A80J (Android 12) and do nothing on a Philips
    // 48OLED806 and a Hisense U7. No TV says that it ignored them, so another one does not get them.
    if app == Some(TvApp::Sony) {
        methods.extend(port.and_then(InputKey::hdmi).map(InputMethod::Key));
    }
    methods.push(InputMethod::Passthrough);
    methods
}

/// Whether the next method is tried after `method` was answered with `output`: only when the TV
/// said that nothing was started, by a line that starts with `Error:` or by the exit code of a
/// command that failed. Without an exit code, or with that of a command that was killed by a
/// signal (128 and more; 255 is the one of an exception, such as an activity ADB may not start),
/// the TV may have shown the input. Never after a key, which has no such answer.
#[must_use]
pub fn tries_next(method: InputMethod, output: &CommandOutput) -> bool {
    !matches!(method, InputMethod::Key(_))
        && (has_error_line(output) || matches!(output.exit_code, Some(1..=127 | 255)))
}

/// Whether `text` holds `word`, in any case, between characters that are no letters or digits.
fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests {
    use InputMethod::{Key, Passthrough, TvApp as App};

    use super::*;

    fn key(port: u8) -> InputMethod {
        Key(InputKey::hdmi(port).expect("a key"))
    }

    #[test]
    fn a_philips_tv_gets_its_tv_app_then_the_address() {
        for (manufacturer, model) in [
            ("TPV", "2021/22 Philips UHD Android TV"),
            ("TPV", "QM16XE"),
            ("tpv", ""),
            ("TP Vision", ""),
            ("Philips", "a model"),
            ("", "2021/22 Philips UHD Android TV"),
        ] {
            let product = Product::new(manufacturer, model);
            for port in [Some(1), Some(4), None] {
                let methods = input_methods(&product, port);
                assert_eq!(methods, [App(TvApp::Philips), Passthrough], "{product:?}");
            }
        }
    }

    #[test]
    fn a_sony_tv_gets_its_tv_app_then_the_key_of_the_port() {
        for (manufacturer, model) in [
            ("Sony", "BRAVIA 4K VH2"),
            ("SONY", ""),
            ("Sony Corporation", "x"),
            ("", "BRAVIA 4K VH2"),
            ("", "BRAVIA_VU1"),
        ] {
            let product = Product::new(manufacturer, model);
            for port in 1..=4 {
                assert_eq!(
                    input_methods(&product, Some(port)),
                    [App(TvApp::Sony), key(port), Passthrough],
                    "{product:?}"
                );
            }
            // No key: another kind of input, or a port without one.
            for port in [None, Some(0), Some(5)] {
                let methods = input_methods(&product, port);
                assert_eq!(methods, [App(TvApp::Sony), Passthrough], "{product:?}");
            }
        }
    }

    #[test]
    fn every_other_tv_gets_the_address_alone() {
        for (manufacturer, model) in [
            ("", ""),
            ("Hisense", "Smart TV"),
            ("NVIDIA", "SHIELD Android TV"),
            ("MediaTek", "mt5895"),
            // Not the words.
            ("TPVision2", "Philipsburg"),
            ("Sonya", "BRAVIAX"),
        ] {
            let product = Product::new(manufacturer, model);
            assert_eq!(input_methods(&product, Some(1)), [Passthrough]);
        }
    }

    #[test]
    fn the_manufacturer_decides_before_the_model() {
        let product = Product::new("Sony", "Philips");
        assert_eq!(TvApp::of(&product), Some(TvApp::Sony));
        let product = Product::new("TPV", "BRAVIA");
        assert_eq!(TvApp::of(&product), Some(TvApp::Philips));
    }

    #[test]
    fn only_hdmi_1_to_4_have_a_key() {
        let ports: Vec<u8> = (0..=255)
            .filter_map(InputKey::hdmi)
            .map(InputKey::port)
            .collect();
        assert_eq!(ports, [1, 2, 3, 4]);
    }

    #[test]
    fn the_next_method_follows_only_an_answer_that_nothing_was_started() {
        let output = |stdout: &str, exit_code: Option<u8>, separated| CommandOutput {
            stdout: stdout.into(),
            stderr: Vec::new(),
            exit_code,
            cut: false,
            separated,
        };
        let error = "Starting: Intent { }\nError type 3\nError: Activity class {a/b} does not \
                     exist.\n";
        for method in [Passthrough, App(TvApp::Philips)] {
            for answer in [
                output(error, Some(1), true),
                output(error, Some(0), true),
                output(error, None, false),
                output("", Some(1), true),
                // An exception: the activity is not for ADB.
                output("", Some(255), true),
                output("", Some(127), true),
            ] {
                assert!(tries_next(method, &answer), "{answer:?}");
            }
            for answer in [
                output("Starting: Intent { }\n", Some(0), true),
                output("Starting: Intent { }\n", None, false),
                // The command ended without its exit code, or was killed.
                output("Starting: Intent { }\n", None, true),
                output("Starting: Intent { }\n", Some(137), true),
            ] {
                assert!(!tries_next(method, &answer), "{answer:?}");
            }
        }
        assert!(!tries_next(key(1), &output(error, Some(1), true)));
    }
}
