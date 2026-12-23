//! `adb input`: shows an input the way the TV needs, or the way the tester chooses, and asks the
//! TV 2 seconds later what it shows (design D7 and D19 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! The command lines, the order of the methods and the rule for the next one are those of
//! `launch::show_input_by`. The probe runs the commands itself, because the TV's own answer to
//! each is what a report needs and that function does not return it.

use std::io::Write;

use adb_client::core::input_method::tries_next;
use adb_client::core::launch::{input_command, read_answer};
use adb_client::launch::{InputKey, InputMethod, Launched, TvApp, input_methods};
use adb_client::query::{self, Inputs, Product, TvInput};
use adb_client::{Client, InputKind, Requests};
use clap::ValueEnum;

use super::launch::{SETTLE, not_started, run, unknown};
use super::query::{connection_ended, kind, query_failed, shown, timed};
use super::{Files, Tv, connect, failed, header, one_line};
use crate::Error;

/// How an input is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Method {
    /// What the driver would do on this TV: the methods known for it, one after the other until
    /// the TV takes one.
    Auto,
    /// View the input's address in Android's TV input framework.
    #[value(alias = "passthrough")]
    Address,
    /// The same with the TV's own TV app named (Philips and Sony).
    TvApp,
    /// Press the key of the HDMI port, 1 to 4.
    Key,
}

/// The name of a method for `--method`.
fn name(method: InputMethod) -> &'static str {
    match method {
        InputMethod::Passthrough => "address",
        InputMethod::TvApp(_) => "tv-app",
        InputMethod::Key(_) => "key",
        _ => "another method",
    }
}

/// What a method does, in words.
fn what(method: InputMethod) -> String {
    match method {
        InputMethod::Passthrough => "the address of the input".to_owned(),
        InputMethod::TvApp(app) => format!(
            "the address of the input, with the TV's own TV app {}",
            app.component()
        ),
        InputMethod::Key(key) => format!("the key of HDMI {}", key.port()),
        _ => "not known to the probe".to_owned(),
    }
}

/// The input as the tester names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted<'a> {
    /// The whole identifier, which has a `/`.
    Id(&'a str),
    /// An HDMI port: `HDMI 2`, `hdmi2`.
    Port(u8),
    /// The last part of an identifier: `HW3`.
    Part(&'a str),
}

impl<'a> Wanted<'a> {
    fn of(text: &'a str) -> Self {
        if text.contains('/') {
            return Self::Id(text);
        }
        let port = text
            .get(..4)
            .filter(|name| name.eq_ignore_ascii_case("hdmi"))
            .map(|_| text[4..].trim_matches([' ', '-', '_']))
            // More digits are the input of a connected device, `HDMI200004`.
            .filter(|number| number.len() <= 2 && number.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|number| number.parse().ok());
        port.map_or(Self::Part(text), Self::Port)
    }

    /// Whether it means `input`. An HDMI port is the input of the port, not that of a device
    /// connected there.
    fn is(self, input: &TvInput) -> bool {
        match self {
            Self::Id(id) => input.id == id,
            Self::Port(port) => input.kind == InputKind::Hdmi && input.port == Some(port),
            Self::Part(part) => input
                .id
                .rsplit('/')
                .next()
                .is_some_and(|last| last.eq_ignore_ascii_case(part)),
        }
    }
}

/// The input that is asked for.
struct Target {
    /// Its identifier; `None` for a port whose input was not looked up.
    id: Option<String>,
    /// Its HDMI port, if it has one and the TV tells it.
    port: Option<u8>,
}

/// The one input of the TV that `wanted` means.
fn find(wanted: Wanted<'_>, text: &str, inputs: &Inputs) -> Result<Target, Error> {
    let found: Vec<&TvInput> = inputs.inputs.iter().filter(|i| wanted.is(i)).collect();
    let (problem, listed) = match found[..] {
        [input] => {
            return Ok(Target {
                id: Some(input.id.clone()),
                port: input.port,
            });
        }
        [] => ("no input", inputs.inputs.iter().collect()),
        _ => ("more than one input", found),
    };
    let mut list = String::new();
    for input in &listed {
        list += &format!(
            "\n  {:<18}{}",
            kind(input.kind, input.port),
            one_line(&input.id)
        );
    }
    if listed.is_empty() {
        list += "\n  no input at all";
    }
    Err(Error::Adb(format!(
        "{problem} of the TV is \"{}\"; nothing was sent. Give `HDMI <port>`, or an identifier or \
         its last part from this list (kind NoSuchInput):{list}",
        one_line(text)
    )))
}

/// Says which input is asked for, from the TV's list where that is needed: always for a name, and
/// for the port of an identifier.
async fn target(
    requests: &Requests,
    wanted: Wanted<'_>,
    text: &str,
    method: Method,
    (tv, files): (&Tv, &Files),
    out: &mut impl Write,
) -> Result<Target, Error> {
    match (wanted, method) {
        // The key needs the port only.
        (Wanted::Port(port), Method::Key) => {
            return Ok(Target {
                id: None,
                port: Some(port),
            });
        }
        (Wanted::Id(id), Method::Address | Method::TvApp) => {
            return Ok(Target {
                id: Some(id.to_owned()),
                port: None,
            });
        }
        _ => {}
    }
    let inputs = match timed("the inputs", query::inputs(requests), out).await {
        Ok(inputs) => inputs,
        Err(error) => {
            let failure = query_failed(tv, files, &error);
            // An identifier can be asked for without the list.
            let Wanted::Id(id) = wanted else {
                return Err(failure);
            };
            if connection_ended(&error) {
                return Err(failure);
            }
            say!(out, "the HDMI port of the input is not known: {failure}");
            return Ok(Target {
                id: Some(id.to_owned()),
                port: None,
            });
        }
    };
    match (find(wanted, text, &inputs), wanted) {
        (Err(_), Wanted::Id(id)) => {
            say!(
                out,
                "the TV does not list this input; asked for as you gave it"
            );
            Ok(Target {
                id: Some(id.to_owned()),
                port: None,
            })
        }
        (found, _) => {
            let found = found?;
            let input = inputs
                .inputs
                .iter()
                .find(|i| Some(&i.id) == found.id.as_ref());
            if let Some(input) = input {
                say!(
                    out,
                    "input: {} ({})",
                    kind(input.kind, input.port),
                    one_line(&input.id)
                );
            }
            Ok(found)
        }
    }
}

/// Who made the TV: asked for, or else the model it told when it opened the connection.
async fn product(
    client: &Client,
    (tv, files): (&Tv, &Files),
    out: &mut impl Write,
) -> Result<Product, Error> {
    let requests = client.requests();
    let query = query::product(&requests);
    match timed("its manufacturer and model", query, out).await {
        Ok(product) => Ok(product),
        Err(error) if connection_ended(&error) => Err(query_failed(tv, files, &error)),
        Err(error) => {
            say!(
                out,
                "only the model of the connection is known: {}",
                query_failed(tv, files, &error)
            );
            let model = client.info().description.model.as_deref();
            Ok(Product::new("", model.unwrap_or_default()))
        }
    }
}

/// The TV in words, for the reason of a choice.
fn tv_in_words(product: &Product) -> String {
    let told = |value: &Option<String>| value.as_deref().unwrap_or("not told").to_owned();
    format!(
        "manufacturer {}, model {}",
        told(&product.manufacturer),
        told(&product.model)
    )
}

/// The methods to try, with the reason printed.
fn methods(
    method: Method,
    product: &Product,
    port: Option<u8>,
    out: &mut impl Write,
) -> Result<Vec<InputMethod>, Error> {
    let tv = tv_in_words(product);
    let app = TvApp::of(product);
    match method {
        Method::Auto => {
            let methods = input_methods(product, port);
            let names: Vec<&str> = methods.iter().map(|&method| name(method)).collect();
            let whose = match app {
                Some(TvApp::Philips) => "a Philips TV",
                Some(TvApp::Sony) => "a Sony TV",
                _ => "a TV without a way of its own that we know",
            };
            say!(out, "this is {whose} ({tv}); methods: {}", names.join(", "));
            let before_the_last = methods.split_last().map_or(&[][..], |(_, before)| before);
            if before_the_last
                .iter()
                .any(|method| matches!(method, InputMethod::Key(_)))
            {
                say!(
                    out,
                    "a TV does not say whether it took a key, so nothing is tried after `key`"
                );
            }
            Ok(methods)
        }
        Method::Address => Ok(vec![InputMethod::Passthrough]),
        Method::TvApp => app.map(|app| vec![InputMethod::TvApp(app)]).ok_or_else(|| {
            Error::Adb(format!(
                "no TV app is known for this TV ({tv}), only for Philips and Sony; nothing was \
                 sent. Try --method address, or --method key for HDMI 1 to 4 (kind NoMethod)"
            ))
        }),
        Method::Key => key_of(port).map(|key| vec![key]),
    }
}

/// The key of an HDMI port, or why there is none.
fn key_of(port: Option<u8>) -> Result<InputMethod, Error> {
    port.and_then(InputKey::hdmi)
        .map(InputMethod::Key)
        .ok_or_else(|| {
            Error::Adb(
                "there are keys for HDMI 1 to 4 only, and this input is none of them, or the TV \
                 does not tell its port; no key was sent. Try --method address (kind NoMethod)"
                    .to_owned(),
            )
        })
}

/// `adb input`.
pub(crate) async fn input(
    tv: &Tv,
    text: &str,
    method: Method,
    files: &Files,
    out: &mut impl Write,
) -> Result<(), Error> {
    header(out, "input", tv);
    // Refused before the TV is connected to.
    let wanted = Wanted::of(text);
    input_command(text, InputMethod::Passthrough).map_err(|e| failed(tv, files, &e))?;
    if let (Wanted::Port(port), Method::Key) = (wanted, method) {
        key_of(Some(port))?;
    }
    let client = connect(tv, files, out).await?;
    let result = show(&client, wanted, text, method, (tv, files), out).await;
    client.close().await;
    result
}

/// Shows the input on an open connection.
async fn show(
    client: &Client,
    wanted: Wanted<'_>,
    text: &str,
    method: Method,
    (tv, files): (&Tv, &Files),
    out: &mut impl Write,
) -> Result<(), Error> {
    let requests = client.requests();
    let product = product(client, (tv, files), out).await?;
    let target = target(&requests, wanted, text, method, (tv, files), out).await?;
    let methods = methods(method, &product, target.port, out)?;
    let id = target.id.as_deref().unwrap_or_default();

    let mut tried = Vec::new();
    for (at, &method) in methods.iter().enumerate() {
        let command = input_command(id, method).map_err(|e| failed(tv, files, &e))?;
        say!(out, "`{}`: {}", name(method), what(method));
        tried.push(method);
        let answer = run(&requests, &command, tv, files, out).await?;
        if read_answer(&answer.output) == Launched::Started {
            if let InputMethod::Key(_) = method {
                say!(out, "the TV was given the key after {answer}");
            } else {
                say!(out, "the TV took the command after {answer}");
            }
            break;
        }
        if at + 1 < methods.len() && tries_next(method, &answer.output) {
            say!(
                out,
                "the TV started nothing, after {answer}: the next method"
            );
            continue;
        }
        let hint = format!(
            "Check the input with `{}`. If it is right, report the TV's model with this output{}",
            tv.command("inputs", files),
            others(&product, target.port, &tried)
                .map(|others| format!(", and try {others}"))
                .unwrap_or_default()
        );
        return Err(not_started(&answer, &hint));
    }

    tokio::time::sleep(SETTLE).await;
    let after = SETTLE.as_secs();
    let is_shown = match query::inputs(&requests).await {
        Ok(inputs) => {
            // The input of a port that was not looked up before.
            let id = target.id.clone().or_else(|| {
                let mut inputs = inputs.inputs.iter();
                inputs.find(|input| wanted.is(input)).map(|i| i.id.clone())
            });
            let is_shown = id.as_deref().and_then(|id| inputs.shows(id));
            let verdict = match is_shown {
                Some(true) if inputs.shown == id => "the input you asked for",
                Some(true) => {
                    "the input you asked for (a port and the device connected to it by HDMI-CEC \
                     count as one)"
                }
                Some(false) => "NOT the input you asked for",
                None => "look at the TV, and report whether it shows the input",
            };
            say!(
                out,
                "after {after} s the TV shows: {}: {verdict}",
                shown(&inputs)
            );
            is_shown
        }
        Err(error) => {
            unknown(&error, tv, files, out)?;
            None
        }
    };
    if let Some(&used) = tried.last() {
        say!(out, "method used: {}", name(used));
    }
    if is_shown != Some(true)
        && let Some(others) = others(&product, target.port, &tried)
    {
        say!(out, "if the TV does not show the input, try {others}");
    }
    Ok(())
}

/// The options of the methods that can be tried on this TV and were not, if any.
fn others(product: &Product, port: Option<u8>, tried: &[InputMethod]) -> Option<String> {
    let app = TvApp::of(product).map(InputMethod::TvApp);
    let key = port.and_then(InputKey::hdmi).map(InputMethod::Key);
    let others: Vec<String> = [Some(InputMethod::Passthrough), app, key]
        .into_iter()
        .flatten()
        .filter(|method| !tried.contains(method))
        .map(|method| format!("--method {}", name(method)))
        .collect();
    (!others.is_empty()).then(|| others.join(" or "))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use adb_client::core::query::{inputs::QUERY as INPUTS, product::QUERY as PRODUCT};
    use fake_tv::adb::{AdbConfig, Script};
    use tokio::time::Instant;

    use super::*;
    use crate::adb::tests::{Setup, assert_lines, fixture, text, within};

    const SONY: &str = "manufacturer Sony\nmodel BRAVIA 4K VH2\n";
    const PHILIPS: &str = "manufacturer TPV\nmodel 2021/22 Philips UHD Android TV\n";
    const HISENSE: &str = "manufacturer Hisense\nmodel Smart TV\n";
    const STARTING: &str = "Starting: Intent { act=android.intent.action.VIEW }\n";
    const NO_ACTIVITY: &str = "Error type 3\nError: Activity class {a/b} does not exist.\n";

    const SONY_SERVICE: &str = "com.sony.dtv.tvinput.external/.ExternalTvInputService";
    const PHILIPS_SERVICE: &str = "com.mediatek.tvinput/.hdmi.HDMIInputService";
    const HISENSE_SERVICE: &str = "com.vt.source.external/.hdmi.HdmiTvInputService";

    fn address(id: &str) -> String {
        input_command(id, InputMethod::Passthrough).expect("a command")
    }

    fn with_app(id: &str, app: TvApp) -> String {
        input_command(id, InputMethod::TvApp(app)).expect("a command")
    }

    /// A TV that tells `product` and `inputs`, and takes each of `commands`.
    async fn tv(product: &str, inputs: &str, commands: &[&str]) -> Setup {
        let mut scripts = vec![
            (PRODUCT.command.to_owned(), Script::output(product)),
            (INPUTS.command.to_owned(), Script::output(inputs)),
        ];
        let started = |command: &&str| ((*command).to_owned(), Script::output(STARTING));
        scripts.extend(commands.iter().map(started));
        Setup::with(AdbConfig {
            commands: scripts,
            ..AdbConfig::default()
        })
        .await
    }

    /// The fixture of a Hisense with the device connected to HDMI 2 as the input shown.
    fn device_shown() -> String {
        fixture!("inputs-hisense-input").replace(
            &format!("inputId: {HISENSE_SERVICE}/HW3"),
            &format!("inputId: {HISENSE_SERVICE}/HDMI200004"),
        )
    }

    async fn input_of(setup: &Setup, wanted: &str, method: Method) -> (Result<(), String>, String) {
        let mut out = Vec::new();
        let run = input(&setup.tv, wanted, method, &setup.files, &mut out);
        let result = within(run).await.map_err(|e| e.to_string());
        (result, text(out))
    }

    /// The commands the TV was given that are no queries.
    fn sent(setup: &Setup) -> Vec<String> {
        let streams = setup.adb.record().streams.into_iter();
        streams
            .map(|stream| stream.command)
            .filter(|command| command.starts_with("am ") || command.starts_with("input "))
            .collect()
    }

    #[tokio::test]
    async fn a_tv_that_is_not_recognised_gets_the_address() {
        let id = format!("{HISENSE_SERVICE}/HW3");
        let command = address(&id);
        let setup = tv(HISENSE, &device_shown(), &[&command]).await;
        let started = Instant::now();
        let (result, printed) = input_of(&setup, &id, Method::Auto).await;
        result.expect("shown");
        assert!(started.elapsed() >= SETTLE);
        assert_lines(
            &printed,
            &[
                "— ADB input for 127.0.0.1",
                &format!("input: HDMI 2 ({id})\n"),
                "this is a TV without a way of its own that we know (manufacturer Hisense, model \
                 Smart TV); methods: address\n",
                &format!("`address`: the address of the input\n$ {command}\n{STARTING}---\n"),
                "the TV took the command after ",
                " ms (exit code 0)",
                // The device's own input is that of its port.
                &format!(
                    "after 2 s the TV shows: device on HDMI 2 ({HISENSE_SERVICE}/HDMI200004): the \
                     input you asked for (a port and the device connected to it"
                ),
                "method used: address\n",
            ],
        );
        assert!(!printed.contains("if the TV does not"), "{printed}");
        assert_eq!(sent(&setup), [command]);
    }

    #[tokio::test]
    async fn another_input_or_none_shown_names_the_other_methods() {
        let command = address(&format!("{HISENSE_SERVICE}/HW2"));
        let setup = tv(HISENSE, &device_shown(), &[&command]).await;
        for (inputs, verdict) in [
            (device_shown(), ": NOT the input you asked for\n"),
            (
                fixture!("inputs-hisense-app").to_owned(),
                "look at the TV, and report whether it shows the input\n",
            ),
        ] {
            setup
                .adb
                .set_command(INPUTS.command, Script::output(inputs));
            let (result, printed) = input_of(&setup, "HDMI 1", Method::Auto).await;
            result.expect("the TV took the command");
            assert_lines(
                &printed,
                &[
                    verdict,
                    "method used: address\nif the TV does not show the input, try --method key\n",
                ],
            );
        }
    }

    #[tokio::test]
    async fn a_philips_tv_gets_its_tv_app() {
        let id = format!("{PHILIPS_SERVICE}/HW6");
        let command = with_app(&id, TvApp::Philips);
        let setup = tv(PHILIPS, fixture!("inputs-philips-app"), &[&command]).await;
        let (result, printed) = input_of(&setup, "hdmi2", Method::Auto).await;
        result.expect("the TV took the command");
        assert_lines(
            &printed,
            &[
                &format!("input: HDMI 2 ({id})\n"),
                "this is a Philips TV (manufacturer TPV, model 2021/22 Philips UHD Android TV); \
                 methods: tv-app, address\n",
                "`tv-app`: the address of the input, with the TV's own TV app \
                 org.droidtv.playtv/.PlayTvActivity\n",
                "method used: tv-app\n",
                "try --method address or --method key\n",
            ],
        );
        assert_eq!(sent(&setup), [command]);
    }

    #[tokio::test]
    async fn the_next_method_follows_an_answer_that_nothing_was_started() {
        let id = format!("{PHILIPS_SERVICE}/HW6");
        let (first, second) = (with_app(&id, TvApp::Philips), address(&id));
        let setup = tv(PHILIPS, fixture!("inputs-philips-app"), &[&second]).await;
        setup
            .adb
            .set_command(&first, Script::answer(STARTING, NO_ACTIVITY, 1));
        let (result, printed) = input_of(&setup, "HW6", Method::Auto).await;
        result.expect("the TV took the second");
        assert_lines(
            &printed,
            &[
                NO_ACTIVITY,
                "the TV started nothing, after ",
                " ms (exit code 1): the next method\n`address`: ",
                "method used: address\n",
                "try --method key\n",
            ],
        );
        assert_eq!(sent(&setup), [first, second]);
    }

    #[tokio::test]
    async fn a_sony_tv_gets_its_tv_app_then_the_key_and_nothing_after_it() {
        let key = "input keyevent KEYCODE_TV_INPUT_HDMI_3";
        let app = with_app(&format!("{SONY_SERVICE}/HW4"), TvApp::Sony);
        let setup = tv(SONY, fixture!("inputs-sony-input"), &[]).await;
        setup.adb.set_command(&app, Script::output(STARTING));
        setup.adb.set_command(key, Script::output(""));
        let (result, printed) = input_of(&setup, "HDMI 3", Method::Auto).await;
        result.expect("the TV took the command");
        assert_lines(&printed, &["`tv-app`: ", "method used: tv-app\n"]);
        assert_eq!(sent(&setup), [app.as_str()]);
        // A TV without the app.
        setup
            .adb
            .set_command(&app, Script::answer(STARTING, NO_ACTIVITY, 1));
        let (result, printed) = input_of(&setup, "HDMI 3", Method::Auto).await;
        result.expect("the key was given");
        assert_lines(
            &printed,
            &[
                "this is a Sony TV (manufacturer Sony, model BRAVIA 4K VH2); methods: \
                 tv-app, key, address\n",
                "nothing is tried after `key`",
                "the TV started nothing, after ",
                &format!("`key`: the key of HDMI 3\n$ {key}\n---\n"),
                "the TV was given the key after ",
                &format!("the TV shows: HDMI 3 ({SONY_SERVICE}/HW4): the input you asked for\n"),
                "method used: key\n",
            ],
        );
        assert_eq!(sent(&setup), [&app, &app, key]);
        // An input without a key.
        let command = with_app(&format!("{SONY_SERVICE}/HW6"), TvApp::Sony);
        setup.adb.set_command(&command, Script::output(STARTING));
        let (result, printed) = input_of(&setup, "HW6", Method::Auto).await;
        result.expect("the TV took the command");
        assert_lines(
            &printed,
            &["input: composite (", "methods: tv-app, address\n"],
        );
        assert_eq!(sent(&setup)[3..], [command]);
    }

    #[tokio::test]
    async fn a_chosen_method_is_the_only_one() {
        let id = format!("{SONY_SERVICE}/HW4");
        let (plain, app) = (address(&id), with_app(&id, TvApp::Sony));
        let key = "input keyevent KEYCODE_TV_INPUT_HDMI_3";
        let setup = tv(SONY, fixture!("inputs-sony-input"), &[&plain, &app, key]).await;
        for (method, command) in [
            (Method::Address, plain.as_str()),
            (Method::TvApp, &app),
            (Method::Key, key),
        ] {
            let before = sent(&setup).len();
            let (result, printed) = input_of(&setup, &id, method).await;
            result.expect("the TV took the command");
            assert_eq!(sent(&setup)[before..], [command]);
            assert!(!printed.contains("methods:"), "{printed}");
        }
        // Not taken: an error, and no other method.
        let refused = Script::answer(STARTING, NO_ACTIVITY, 1);
        setup.adb.set_command(&app, refused);
        let before = sent(&setup).len();
        let (result, printed) = input_of(&setup, &id, Method::TvApp).await;
        let error = result.expect_err("not started");
        assert_lines(&printed, &[NO_ACTIVITY]);
        assert!(!printed.contains("the TV shows"), "{printed}");
        assert_lines(
            &error,
            &[
                "the TV started nothing, after ",
                "Check the input with `atv-probe adb inputs 127.0.0.1 --port ",
                "try --method address (kind NotStarted)",
            ],
        );
        assert_eq!(sent(&setup).len(), before + 1);
    }

    /// The key of a given port needs no list, and a TV without one is still asked what it shows.
    #[tokio::test]
    async fn a_key_of_a_port_needs_no_list() {
        let key = "input keyevent KEYCODE_TV_INPUT_HDMI_2";
        let setup = tv(HISENSE, &device_shown(), &[key]).await;
        let (result, printed) = input_of(&setup, "HDMI 2", Method::Key).await;
        result.expect("the key was given");
        assert!(!printed.contains("asked the TV's shell for the inputs"));
        assert_lines(&printed, &["HDMI200004): the input you asked for"]);

        setup
            .adb
            .set_command(INPUTS.command, Script::output("another form\n"));
        let (result, printed) = input_of(&setup, "HDMI 2", Method::Key).await;
        result.expect("the key was given");
        assert_lines(&printed, &["what the TV shows now is not known"]);
    }

    #[tokio::test]
    async fn a_method_the_tv_or_the_input_does_not_have() {
        let setup = tv(HISENSE, fixture!("inputs-hisense-app"), &[]).await;
        for (wanted, method, problem) in [
            ("HDMI 2", Method::TvApp, "no TV app is known for this TV"),
            ("HW5", Method::Key, "there are keys for HDMI 1 to 4 only"),
        ] {
            let (result, _) = input_of(&setup, wanted, method).await;
            let error = result.expect_err(problem);
            assert!(error.starts_with(problem), "{error}");
            assert!(error.ends_with("(kind NoMethod)"), "{error}");
        }
        assert_eq!(sent(&setup), [""; 0]);
    }

    #[tokio::test]
    async fn a_name_that_is_no_input_or_more_than_one_lists_what_there_is() {
        let setup = tv(SONY, fixture!("inputs-sony-input"), &[]).await;
        for wanted in ["HDMI 5", "HW9", "Games console"] {
            let (result, _) = input_of(&setup, wanted, Method::Auto).await;
            let error = result.expect_err("none");
            assert_lines(
                &error,
                &[
                    &format!("no input of the TV is \"{wanted}\"; nothing was sent."),
                    &format!("\n  HDMI 1            {SONY_SERVICE}/HW2"),
                    &format!("\n  HDMI 4            {SONY_SERVICE}/HW5"),
                ],
            );
        }
        // Four tuners.
        let (result, _) = input_of(&setup, "hw0", Method::Auto).await;
        let error = result.expect_err("more than one");
        assert_lines(&error, &["more than one input of the TV is \"hw0\""]);
        assert_eq!(error.matches("\n  tuner ").count(), 4, "{error}");
        assert!(!error.contains("HDMI 1  "), "{error}");
        assert_eq!(sent(&setup), [""; 0]);
    }

    /// As in version 0.10.0: an identifier is asked for whatever the list says.
    #[tokio::test]
    async fn an_identifier_does_not_need_the_list() {
        let id = "com.example.1/.Hdmi/HW9";
        let command = address(id);
        for (inputs, line) in [
            (
                fixture!("inputs-hisense-app"),
                "the TV does not list this input",
            ),
            ("another form\n", "the HDMI port of the input is not known"),
        ] {
            let setup = tv(HISENSE, inputs, &[&command]).await;
            let (result, printed) = input_of(&setup, id, Method::Auto).await;
            result.expect("the TV took the command");
            assert_lines(&printed, &[line]);
            assert_eq!(sent(&setup), [command.as_str()]);
        }
    }

    /// Without the answer to the query, the model of the connection tells the TV.
    #[tokio::test]
    async fn the_model_of_the_connection_is_enough() {
        let setup = tv("another form\n", fixture!("inputs-hisense-app"), &[]).await;
        let id = format!("{HISENSE_SERVICE}/HW3");
        let command = address(&id);
        setup.adb.set_command(&command, Script::output(STARTING));
        let (result, printed) = input_of(&setup, "HDMI 2", Method::Auto).await;
        result.expect("the TV took the command");
        assert_lines(
            &printed,
            &[
                "only the model of the connection is known: ",
                "attach 01-properties.txt",
                "(manufacturer not told, model ",
            ],
        );
    }

    #[tokio::test]
    async fn no_answer_is_not_followed_by_the_next_method() {
        let id = format!("{PHILIPS_SERVICE}/HW6");
        let first = with_app(&id, TvApp::Philips);
        let second = address(&id);
        let setup = tv(PHILIPS, fixture!("inputs-philips-app"), &[&second]).await;
        setup.adb.set_command(&first, Script::Endless);
        let mut out = Vec::new();
        let (result, ()) = within(async {
            tokio::join!(
                input(&setup.tv, &id, Method::Auto, &setup.files, &mut out),
                async {
                    let asked =
                        |record: &fake_tv::adb::AdbRecord| record.stream_of(&first).is_some();
                    setup.adb.wait_for(asked).await;
                    tokio::time::pause();
                    tokio::time::advance(Duration::from_secs(10)).await;
                    tokio::time::resume();
                }
            )
        })
        .await;
        let error = result.expect_err("no answer").to_string();
        assert!(error.ends_with("(kind NoAnswer)"), "{error}");
        assert_eq!(sent(&setup), [first]);
    }

    #[tokio::test]
    async fn what_cannot_be_an_input_is_refused_before_the_connection() {
        let setup = Setup::new().await;
        for (wanted, method, end) in [
            (
                "a\nb",
                Method::Auto,
                "nothing was sent (kind RefusedLocally)",
            ),
            ("", Method::Address, "(kind RefusedLocally)"),
            ("HDMI 5", Method::Key, "(kind NoMethod)"),
        ] {
            let (result, _) = input_of(&setup, wanted, method).await;
            let error = result.expect_err("refused");
            assert!(error.ends_with(end), "{error}");
        }
        assert_eq!(setup.adb.record().connections, 0);
    }

    #[test]
    fn how_an_input_can_be_named() {
        for text in ["HDMI 2", "hdmi2", "Hdmi-2", "HDMI_2", "HDMI 02"] {
            assert_eq!(Wanted::of(text), Wanted::Port(2), "{text}");
        }
        for text in ["HW3", "HDMI200004", "HDMI", "HDMI x", "2", "ÄÖÜ 2", ""] {
            assert_eq!(Wanted::of(text), Wanted::Part(text));
        }
        assert_eq!(Wanted::of("a/.B/HDMI2"), Wanted::Id("a/.B/HDMI2"));
    }
}
