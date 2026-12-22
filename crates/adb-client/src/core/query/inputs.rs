//! The TV's inputs, and the input being shown (design D5 of the change adb-helper).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.
//!
//! `dumpsys tv_input` prints sections; the parser joins these:
//!
//! ```text
//!   inputMap: inputId -> TvInputState
//!     com.example.1/.HdmiService/HW4: info: TvInputInfo{id=com.example.1/.HdmiService/HW4, pkg=com.example.1, service=com.example.1.HdmiService}; state: 0
//!   sessionStateMap: ITvInputSession -> SessionState
//!     android.os.Binder@a00003: com.android.server.tv.TvInputManagerService$SessionState@a00007
//!       inputId: com.example.1/.HdmiService/HW4
//!   mainSessionToken: android.os.Binder@a00003
//! TvInputHardwareManager Info:
//!   mHardwareList:
//!     TvInputHardwareInfo {id=4, type=9, audio_type=0, audio_addr=, hdmi_port=3, cable_connection_status=1}
//!   mHdmiDeviceList:
//!     CEC: logical_address: 0x04 device_type: 4 vendor_id: 0 display_name: A box power_status: 0 physical_address: 0x3000 port_id: 3
//!   mHardwareInputIdMap: deviceId -> inputId
//!     4: com.example.1/.HdmiService/HW4
//!   mHdmiInputIdMap: id -> inputId
//!     4: com.example.1/.HdmiService/HDMI300004
//! ```
//!
//! The labels of the inputs are not in this output.

use std::fmt;

use super::{QUERY_OUTPUT_LIMIT, Query, identifier, text};
use crate::core::model::{Hidden, InputKind, InputState};

/// Asks for the TV's inputs.
pub const QUERY: Query = Query {
    name: "inputs",
    command: "dumpsys tv_input",
    output: QUERY_OUTPUT_LIMIT,
};

/// The most inputs kept.
pub const INPUTS_MAX: usize = 64;

/// The inputs of the TV.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Inputs {
    /// The inputs in the TV's order, which is not that of its input menu; at most
    /// [`INPUTS_MAX`].
    pub inputs: Vec<TvInput>,
    /// The identifier of the input the TV shows; `None` while an app or the home screen is in
    /// front.
    pub shown: Option<String>,
    /// Whether an input was dropped or a text was cut.
    pub truncated: bool,
}

impl Inputs {
    /// Whether the TV shows the input `id`; `None` while it shows none, or does not tell it.
    ///
    /// With a device connected by HDMI-CEC, a TV names the input of that device
    /// (`…/HDMI200004`) as the one shown when the input of its port (`…/HW3`) was asked for
    /// (seen on Sony and Hisense TVs). So either counts as the other. Two devices at one port,
    /// as behind a receiver, are two inputs.
    #[must_use]
    pub fn shows(&self, id: &str) -> Option<bool> {
        let shown = self.shown.as_deref()?;
        let is_port_of = |port: &str, device: &str| {
            self.port_input(device)
                .is_some_and(|input| input.id == port)
        };
        Some(shown == id || is_port_of(id, shown) || is_port_of(shown, id))
    }

    /// The input of the HDMI port that the input `id` of a device connected by HDMI-CEC belongs
    /// to: the one of the same input service if several have the port. `None` for an input that
    /// is not one of such a device, and if the TV does not tell its port.
    #[must_use]
    pub fn port_input(&self, id: &str) -> Option<&TvInput> {
        // An input that is shown can be missing in the list, but its identifier tells the port.
        let port = match self.inputs.iter().find(|input| input.id == id) {
            Some(input) if input.kind != InputKind::HdmiDevice => return None,
            Some(input) => input.port,
            None => hdmi_address(id).and_then(|(physical, _)| port_of(physical)),
        }?;
        let at_port = || {
            self.inputs
                .iter()
                .filter(|input| input.kind == InputKind::Hdmi && input.port == Some(port))
        };
        at_port()
            .find(|input| service(&input.id) == service(id))
            .or_else(|| at_port().next())
    }
}

/// One input of the TV.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TvInput {
    /// Its identifier, by which it is shown ([`launch`](crate::launch)).
    pub id: String,
    /// The package of its input service.
    pub package: String,
    /// What it is.
    pub kind: InputKind,
    /// The number of the HDMI port, from 1: of an HDMI input its own, of an HDMI-CEC device the
    /// one it is connected to.
    pub port: Option<u8>,
    /// Its connection state; `None` if the TV did not tell it.
    pub state: Option<InputState>,
    /// The name of the device connected by HDMI-CEC: at the port of an HDMI input, or the device
    /// an input stands for.
    pub device: Option<String>,
}

/// Never prints the name of the device (design D17).
impl fmt::Debug for TvInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TvInput")
            .field("id", &self.id)
            .field("package", &self.package)
            .field("kind", &self.kind)
            .field("port", &self.port)
            .field("state", &self.state)
            .field("device", &Hidden(&self.device))
            .finish()
    }
}

/// Reads the output of [`QUERY`]. `None` if it holds no list of inputs, or one with entries of
/// which none can be read: the TV prints them in another form.
///
/// A list without entries is a TV without inputs, whatever follows it: the list ends with the
/// first line that is not indented deeper than its heading, also one of a section the parser
/// does not know.
#[must_use]
pub fn parse(output: &str) -> Option<Inputs> {
    let mut sections = Sections::default();
    let mut section = Section::Other;
    // How far the heading of the list of inputs is indented: its entries are indented deeper.
    let mut heading = 0;
    for raw in output.lines() {
        let line = raw.trim();
        let indent = raw.len() - raw.trim_start().len();
        if let Some(next) = Section::of(line) {
            section = next;
            sections.listed |= next == Section::Inputs;
            heading = indent;
        } else if let Some(token) = line.strip_prefix("mainSessionToken: ") {
            section = Section::Other;
            // One per user of the TV.
            if sections.main.is_none() && token != "null" {
                sections.main = Some(token);
            }
        } else if section == Section::Inputs && !line.is_empty() && indent <= heading {
            // A heading the parser does not know: no entry of the list (review finding M3).
            section = Section::Other;
        } else {
            sections.line(section, line);
        }
    }
    let empty = sections.inputs.is_empty();
    (sections.listed && !(empty && sections.unread)).then(|| sections.join())
}

/// The sections that are read. A heading ends the section before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    /// `inputMap`: the inputs with their packages and states.
    Inputs,
    /// `mHardwareList`: the hardware devices with their types and HDMI ports.
    Hardware,
    /// `mHardwareInputIdMap`: which input belongs to a hardware device.
    HardwareInputs,
    /// `mHdmiDeviceList`: the devices connected by HDMI-CEC.
    HdmiDevices,
    /// `mHdmiInputIdMap`: the inputs that stand for one of them.
    HdmiInputs,
    /// `sessionStateMap`: the inputs in use.
    Sessions,
    /// Everything else.
    Other,
}

impl Section {
    /// The section that begins with `line`, if it is a heading.
    fn of(line: &str) -> Option<Self> {
        let (name, rest) = line.split_once(':')?;
        // A heading ends here or tells what is mapped to what.
        if !rest.is_empty() && !rest.contains("->") {
            return None;
        }
        Some(match name {
            "inputMap" => Self::Inputs,
            "mHardwareList" => Self::Hardware,
            "mHardwareInputIdMap" => Self::HardwareInputs,
            "mHdmiDeviceList" => Self::HdmiDevices,
            "mHdmiInputIdMap" => Self::HdmiInputs,
            "sessionStateMap" => Self::Sessions,
            "packageSet"
            | "clientStateMap"
            | "serviceStateMap"
            | "mCallbacks"
            | "mConnections"
            | "mInputMap"
            | "TvInputHardwareManager Info" => Self::Other,
            _ => return None,
        })
    }
}

/// What the sections hold, before it is joined. The texts are those of the output.
#[derive(Default)]
struct Sections<'a> {
    /// Whether there was a list of inputs.
    listed: bool,
    /// Whether that list had a line that could not be read.
    unread: bool,
    /// At most [`INPUTS_MAX`].
    inputs: Vec<InputLine<'a>>,
    hardware: Vec<Hardware>,
    /// The hardware device and its input.
    hardware_inputs: Vec<(u32, &'a str)>,
    hdmi_devices: Vec<HdmiDevice<'a>>,
    hdmi_inputs: Vec<&'a str>,
    /// The tokens of the sessions with their inputs.
    sessions: Vec<(&'a str, &'a str)>,
    /// The token of the session whose lines are read.
    session: Option<&'a str>,
    /// The token of the session the TV shows.
    main: Option<&'a str>,
    truncated: bool,
}

struct InputLine<'a> {
    id: &'a str,
    package: &'a str,
    state: Option<InputState>,
}

struct Hardware {
    id: u32,
    kind: InputKind,
    port: Option<u8>,
}

struct HdmiDevice<'a> {
    logical_address: Option<u8>,
    physical_address: Option<u16>,
    port: Option<u8>,
    name: &'a str,
}

impl<'a> Sections<'a> {
    fn line(&mut self, section: Section, line: &'a str) {
        match section {
            Section::Inputs => self.input(line),
            Section::Hardware => self.hardware.extend(hardware(line)),
            Section::HardwareInputs => {
                self.hardware_inputs.extend(
                    line.split_once(": ")
                        .and_then(|(device, input)| Some((device.parse().ok()?, input))),
                );
            }
            Section::HdmiDevices => self.hdmi_devices.extend(hdmi_device(line)),
            Section::HdmiInputs => {
                self.hdmi_inputs
                    .extend(line.split_once(": ").map(|(_, input)| input));
            }
            Section::Sessions => {
                if let Some(input) = line.strip_prefix("inputId: ") {
                    // The first of a session; the token is that of its first line.
                    self.sessions
                        .extend(self.session.take().map(|token| (token, input)));
                } else if let Some((token, _)) = line.split_once(": ")
                    && token.contains('@')
                {
                    self.session = Some(token);
                }
            }
            Section::Other => {}
        }
    }

    /// Reads `<id>: info: TvInputInfo{id=<id>, pkg=<package>, service=<class>}; state: <n>`.
    fn input(&mut self, line: &'a str) {
        let Some((id, info)) = line
            .split_once(": info: TvInputInfo{")
            .filter(|(id, _)| !id.is_empty())
        else {
            self.unread |= !line.is_empty();
            return;
        };
        // An input of more than one user of the TV is one input.
        if self.inputs.iter().any(|input| input.id == id) {
            return;
        }
        if self.inputs.len() == INPUTS_MAX {
            self.truncated = true;
            return;
        }
        let package = info
            .split_once("pkg=")
            .and_then(|(_, rest)| rest.split([',', '}']).next())
            // The identifier begins with the package.
            .or_else(|| id.split('/').next())
            .unwrap_or_default();
        let state = info
            .rsplit_once("state: ")
            .and_then(|(_, state)| InputState::from_number(state.parse().ok()?));
        self.inputs.push(InputLine { id, package, state });
    }

    fn join(self) -> Inputs {
        let mut truncated = self.truncated;
        let mut inputs = Vec::with_capacity(self.inputs.len());
        for input in &self.inputs {
            let (Some(id), Some(package)) = (
                identifier(input.id, &mut truncated),
                identifier(input.package, &mut truncated),
            ) else {
                continue;
            };
            let (kind, port, device) = self.kind(input.id);
            inputs.push(TvInput {
                id,
                package,
                kind,
                port,
                state: input.state,
                device: device.and_then(|device| text(device.name, &mut truncated)),
            });
        }
        let shown = self.main.and_then(|main| {
            let (_, input) = self.sessions.iter().find(|(token, _)| *token == main)?;
            identifier(input, &mut truncated)
        });
        Inputs {
            inputs,
            shown,
            truncated,
        }
    }

    /// The kind of an input, its HDMI port and the device connected there.
    fn kind(&self, id: &str) -> (InputKind, Option<u8>, Option<&HdmiDevice<'a>>) {
        let mapped = self
            .hardware_inputs
            .iter()
            .find(|(_, input)| *input == id)
            .map(|(device, _)| *device);
        let address = hdmi_address(id);
        if mapped.is_none() && (address.is_some() || self.hdmi_inputs.contains(&id)) {
            let device = address.and_then(|(physical, logical)| {
                self.hdmi_devices.iter().find(|device| {
                    device.physical_address == Some(physical)
                        && device.logical_address == Some(logical)
                })
            });
            let port = address.and_then(|(physical, _)| port_of(physical));
            return (InputKind::HdmiDevice, port, device);
        }
        let Some(number) = mapped.or_else(|| hardware_number(id)) else {
            return (InputKind::App, None, None);
        };
        let Some(hardware) = self.hardware.iter().find(|hardware| hardware.id == number) else {
            return (InputKind::OtherHardware, None, None);
        };
        let port = hardware.port.filter(|_| hardware.kind == InputKind::Hdmi);
        (
            hardware.kind,
            port,
            port.and_then(|port| self.device_at(port)),
        )
    }

    /// The device connected at `port`: the one connected directly if there are several, as
    /// behind a receiver.
    fn device_at(&self, port: u8) -> Option<&HdmiDevice<'a>> {
        let at_port = || {
            self.hdmi_devices
                .iter()
                .filter(|device| device.port == Some(port))
        };
        at_port()
            .find(|device| device.physical_address == Some(u16::from(port) << 12))
            .or_else(|| at_port().next())
    }
}

/// Reads `TvInputHardwareInfo {id=<n>, type=<t>, …, hdmi_port=<p>, …}`.
fn hardware(line: &str) -> Option<Hardware> {
    let fields = line
        .strip_prefix("TvInputHardwareInfo {")?
        .trim_end_matches('}');
    let value = |key: &str| {
        fields
            .split(", ")
            .find_map(|field| field.strip_prefix(key)?.strip_prefix('='))
    };
    Some(Hardware {
        id: value("id")?.parse().ok()?,
        kind: InputKind::from_hardware_type(value("type")?.parse().ok()?),
        port: value("hdmi_port").and_then(|port| port.parse().ok()),
    })
}

/// Reads `CEC: logical_address: 0x<ll> … display_name: <name> power_status: <n>
/// physical_address: 0x<pppp> port_id: <p>`. The name is a text of the device, so what follows
/// it is looked for from the end.
fn hdmi_device(line: &str) -> Option<HdmiDevice<'_>> {
    let (before, rest) = line.strip_prefix("CEC: ")?.split_once("display_name: ")?;
    let (name, after) = rest.rsplit_once(" power_status: ")?;
    let hex = |value: &str| u16::from_str_radix(value.strip_prefix("0x")?, 16).ok();
    Some(HdmiDevice {
        logical_address: word(before, "logical_address: ")
            .and_then(hex)
            .and_then(|address| u8::try_from(address).ok()),
        physical_address: word(after, "physical_address: ").and_then(hex),
        port: word(after, "port_id: ").and_then(|port| port.parse().ok()),
        name,
    })
}

/// The word after `key` in `text`.
fn word<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, value) = text.split_once(key)?;
    value.split_ascii_whitespace().next()
}

/// The input service in an identifier: all but its last part.
fn service(id: &str) -> Option<&str> {
    id.rsplit_once('/').map(|(service, _)| service)
}

/// The number of the hardware device at the end of an identifier, `…/HW<n>`.
fn hardware_number(id: &str) -> Option<u32> {
    let (_, number) = id.rsplit_once("/HW")?;
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| number.parse().ok()).flatten()
}

/// The physical and the logical address at the end of the identifier of an HDMI-CEC device,
/// `…/HDMI<pppp><ll>` in hexadecimal.
fn hdmi_address(id: &str) -> Option<(u16, u8)> {
    let (_, address) = id.rsplit_once("/HDMI")?;
    if address.len() != 6 || !address.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let physical = u16::from_str_radix(&address[..4], 16).ok()?;
    let logical = u8::from_str_radix(&address[4..], 16).ok()?;
    Some((physical, logical))
}

/// The port of the TV in a physical address: its first digit; 0 is the TV itself.
fn port_of(physical_address: u16) -> Option<u8> {
    u8::try_from(physical_address >> 12)
        .ok()
        .filter(|&port| port > 0)
}

#[cfg(test)]
mod tests {
    use InputKind::{
        App, Component, Composite, DisplayPort, Hdmi, HdmiDevice as Device, OtherHardware, Scart,
        Tuner, Vga,
    };
    use InputState::{Connected, Disconnected, Standby};

    use super::super::fixture;
    use super::*;

    type Expected = (
        &'static str,
        InputKind,
        Option<u8>,
        InputState,
        Option<&'static str>,
    );

    fn read(output: &str) -> Inputs {
        parse(output).expect("recognised")
    }

    /// Compares the inputs in their order: the end of the identifier after `prefix`, kind, port,
    /// state and device.
    fn assert_inputs(output: &str, shown: Option<&str>, expected: &[Expected]) {
        let inputs = read(output);
        assert_eq!(inputs.shown.as_deref(), shown);
        assert!(!inputs.truncated);
        assert_eq!(inputs.inputs.len(), expected.len());
        for (input, (id, kind, port, state, device)) in inputs.inputs.iter().zip(expected) {
            assert_eq!(input.id, *id);
            assert_eq!(input.kind, *kind, "{id}");
            assert_eq!(input.port, *port, "{id}");
            assert_eq!(input.state, Some(*state), "{id}");
            assert_eq!(input.device.as_deref(), *device, "{id}");
            // The identifier begins with the package.
            assert!(id.starts_with(&format!("{}/", input.package)), "{id}");
        }
    }

    const SONY: &[Expected] = &[
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW6",
            Composite,
            None,
            Disconnected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HDMI34000B",
            Device,
            Some(3),
            Standby,
            Some("Example Box"),
        ),
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW4",
            Hdmi,
            Some(3),
            Connected,
            Some("Example Box"),
        ),
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW5",
            Hdmi,
            Some(4),
            Disconnected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.tuner/.DvbOpv1InputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.tuner/.DvbPrefSatInputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW2",
            Hdmi,
            Some(1),
            Disconnected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW3",
            Hdmi,
            Some(2),
            Disconnected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.tuner/.DvbGenSatInputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.tuner/.DvbTerrCableInputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.sony.dtv.tvinput.tuner/.DvbRegionAnalogInputService/HW1",
            Tuner,
            None,
            Connected,
            None,
        ),
    ];

    const PHILIPS: &[Expected] = &[
        (
            "com.mediatek.tvinput/.hdmi.HDMIInputService/HW8",
            Hdmi,
            Some(4),
            Connected,
            None,
        ),
        (
            "org.droidtv.fastip/.playback.FASTIPInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.mediatek.tvinput/.hdmi.HDMIInputService/HW7",
            Hdmi,
            Some(3),
            Standby,
            None,
        ),
        (
            "com.mediatek.tvinput/.hdmi.HDMIInputService/HW6",
            Hdmi,
            Some(2),
            Connected,
            None,
        ),
        (
            "com.mediatek.tvinput/.hdmi.HDMIInputService/HW5",
            Hdmi,
            Some(1),
            Connected,
            None,
        ),
        (
            "com.mediatek.tvinput/.scart.SCARTInputService/HW3",
            Scart,
            None,
            Standby,
            None,
        ),
        (
            "com.mediatek.tvinput/.composite.CompositeInputService/HW1",
            Composite,
            None,
            Standby,
            None,
        ),
        (
            "com.mediatek.tvinput/.vga.VGAInputService/HW4",
            Vga,
            None,
            Standby,
            None,
        ),
        (
            "com.mediatek.tvinput/.tuner.TunerInputService/HW9",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.example.7/.tv.usecase.tvinput.playback.TvInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "org.droidtv.dvbi/.service.DVBIService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.example.9/com.example.9.app.feature.tif.impl.service.TifService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.example.7/com.example.7.app.tv.usecase.tvinput.playback.VideoPreviewInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.example.8/.launcher.utils.LiveTvInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.mediatek.tvinput/.component.ComponentInputService/HW2",
            Component,
            None,
            Standby,
            None,
        ),
        (
            "com.mediatek.tvinput/.tuner.TunerInputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
    ];

    /// The inputs of a Hisense with a device at HDMI 2, which has an input of its own.
    const HISENSE: &[Expected] = &[
        (
            "com.example.10/.tv.usecase.tvinput.playback.TvInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.example.10/com.example.7.app.tv.usecase.tvinput.playback.VideoPreviewInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.vt.source.external/.hdmi.HdmiTvInputService/HDMI200004",
            Device,
            Some(2),
            Connected,
            Some("Demo TV Stick"),
        ),
        (
            "com.mediatek.AirplayAPK/.AirPlayTvInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.vt.source.external/.dp.DpTvInputService/HW7",
            DisplayPort,
            None,
            Disconnected,
            None,
        ),
        (
            "com.vt.source.tuner/.TunerTvInputService/HW0",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.vt.source.external/.composite.CompositeTvInputService/HW5",
            Composite,
            None,
            Disconnected,
            None,
        ),
        (
            "com.vt.source.tuner/.TunerTvInputService/HW1",
            Tuner,
            None,
            Connected,
            None,
        ),
        (
            "com.vt.source.external/.hdmi.HdmiTvInputService/HW4",
            Hdmi,
            Some(3),
            Standby,
            None,
        ),
        (
            "com.vt.source.external/.hdmi.HdmiTvInputService/HW3",
            Hdmi,
            Some(2),
            Connected,
            Some("Demo TV Stick"),
        ),
        (
            "com.vt.source.external/.hdmi.HdmiTvInputService/HW2",
            Hdmi,
            Some(1),
            Standby,
            None,
        ),
    ];

    const BOX: &[Expected] = &[
        (
            "com.example.7/.tv.usecase.tvinput.playback.TvInputService",
            App,
            None,
            Connected,
            None,
        ),
        (
            "com.example.7/com.example.7.app.tv.usecase.tvinput.playback.VideoPreviewInputService",
            App,
            None,
            Connected,
            None,
        ),
    ];

    /// A TV with one input service, the inputs `HW<n>` of `inputs`, and the further sections.
    fn output(inputs: &[&str], sections: &str) -> String {
        let inputs: String = inputs
            .iter()
            .map(|id| {
                format!(
                    "    com.example.tv/.Input/{id}: info: TvInputInfo{{id=com.example.tv/.Input/{id}, \
                     pkg=com.example.tv, service=com.example.tv.Input}}; state: 0\n"
                )
            })
            .collect();
        format!("  inputMap: inputId -> TvInputState\n{inputs}{sections}")
    }

    fn hardware_line(id: u32, kind: u32, port: u32) -> String {
        format!(
            "    TvInputHardwareInfo {{id={id}, type={kind}, audio_type=0, audio_addr=, hdmi_port={port}, cable_connection_status=1}}\n"
        )
    }

    #[test]
    fn the_command_is_that_of_the_design() {
        assert_eq!(QUERY.command, "dumpsys tv_input");
        assert_eq!(QUERY.output, 256 * 1024);
    }

    #[test]
    fn the_inputs_of_a_sony_tv() {
        let shown = "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW4";
        assert_inputs(fixture!("inputs-sony-input"), Some(shown), SONY);
        assert_inputs(fixture!("inputs-sony-app"), None, SONY);
    }

    #[test]
    fn the_inputs_of_a_philips_tv() {
        assert_inputs(fixture!("inputs-philips-app"), None, PHILIPS);
    }

    #[test]
    fn the_inputs_of_a_hisense_tv() {
        let shown = "com.vt.source.external/.hdmi.HdmiTvInputService/HW3";
        assert_inputs(fixture!("inputs-hisense-input"), Some(shown), HISENSE);
        assert_inputs(fixture!("inputs-hisense-playing"), None, HISENSE);
        // Nothing is plugged in at HDMI 2.
        let without: Vec<Expected> = HISENSE
            .iter()
            .filter(|(id, ..)| !id.contains("/HDMI"))
            .map(|&(id, kind, port, state, _)| {
                let state = if id == shown { Standby } else { state };
                (id, kind, port, state, None)
            })
            .collect();
        assert_inputs(fixture!("inputs-hisense-app"), None, &without);
    }

    #[test]
    fn a_streaming_box() {
        assert_inputs(fixture!("inputs-shield-home"), None, BOX);
        assert_inputs(fixture!("inputs-onn-home"), None, BOX);
    }

    #[test]
    fn a_tv_with_four_hdmi_inputs() {
        for output in [fixture!("inputs-sony-app"), fixture!("inputs-philips-app")] {
            let mut ports: Vec<_> = read(output)
                .inputs
                .iter()
                .filter(|input| input.kind == Hdmi)
                .map(|input| input.port)
                .collect();
            ports.sort();
            assert_eq!(ports, [Some(1), Some(2), Some(3), Some(4)]);
        }
    }

    #[test]
    fn several_inputs_of_one_hardware_device() {
        let inputs = read(fixture!("inputs-sony-app")).inputs;
        let tuners = inputs.iter().filter(|input| input.id.ends_with("/HW0"));
        let kinds: Vec<_> = tuners.map(|input| input.kind).collect();
        assert_eq!(kinds, [Tuner; 4]);
    }

    #[test]
    fn the_hardware_list_holds_every_device_twice() {
        let output = output(
            &["HW0", "HW1"],
            &format!(
                "  mHardwareList:\n{}{}{}{}",
                hardware_line(0, 9, 1),
                hardware_line(1, 9, 2),
                hardware_line(2, 9, 1),
                hardware_line(3, 9, 2)
            ),
        );
        let ports: Vec<_> = read(&output)
            .inputs
            .iter()
            .map(|input| (input.kind, input.port))
            .collect();
        assert_eq!(ports, [(Hdmi, Some(1)), (Hdmi, Some(2))]);
    }

    #[test]
    fn the_map_decides_over_the_number_in_the_identifier() {
        let output = output(
            &["HW0", "HW1"],
            &format!(
                "  mHardwareList:\n{}{}  mHardwareInputIdMap: deviceId -> inputId\n    \
                 1: com.example.tv/.Input/HW0\n",
                hardware_line(0, 2, 0),
                hardware_line(1, 9, 1)
            ),
        );
        let kinds: Vec<_> = read(&output)
            .inputs
            .iter()
            .map(|input| (input.kind, input.port))
            .collect();
        assert_eq!(kinds, [(Hdmi, Some(1)), (Hdmi, Some(1))]);
    }

    #[test]
    fn a_device_connected_by_hdmi_cec() {
        let device = |logical: &str, name: &str, physical: &str, port: u8| {
            format!(
                "    CEC: logical_address: {logical} device_type: 4 cec_version: 5 vendor_id: 0 \
                 display_name: {name} power_status: 0 physical_address: {physical} port_id: {port}\n"
            )
        };
        let output = output(
            &["HW3", "HDMI34000B", "HDMI300005", "HDMI99"],
            &format!(
                "  mHardwareList:\n{}  mHdmiDeviceList:\n{}{}{}  mHdmiInputIdMap: id -> inputId\n    \
                 9: com.example.tv/.Input/HDMI99\n",
                hardware_line(3, 9, 3),
                device("0x0B", "Box power_status: 1", "0x3400", 3),
                device("0x05", "Receiver", "0x3000", 3),
                device("0x04", "Other", "0x1000", 1),
            ),
        );
        let inputs = read(&output).inputs;
        let read: Vec<_> = inputs
            .iter()
            .map(|input| (input.kind, input.port, input.device.as_deref()))
            .collect();
        assert_eq!(
            read,
            [
                // Of the two devices on port 3, the one connected directly.
                (Hdmi, Some(3), Some("Receiver")),
                (Device, Some(3), Some("Box power_status: 1")),
                (Device, Some(3), Some("Receiver")),
                // Told by the map alone.
                (Device, None, None),
            ]
        );
    }

    #[test]
    fn hardware_the_list_does_not_tell() {
        let output = output(
            &["HW3", "HW4", "HW", "HWx", "HDMI12", "HW99999999999"],
            &format!("  mHardwareList:\n{}", hardware_line(4, 42, 1)),
        );
        let kinds: Vec<_> = read(&output)
            .inputs
            .iter()
            .map(|input| (input.kind, input.port))
            .collect();
        assert_eq!(
            kinds,
            [
                (OtherHardware, None),
                (OtherHardware, None),
                (App, None),
                (App, None),
                (App, None),
                (App, None)
            ]
        );
    }

    #[test]
    fn an_hdmi_input_is_shown() {
        let sessions = "  sessionStateMap: ITvInputSession -> SessionState\n    \
                        android.os.Binder@a1: Session@b1\n      inputId: com.example.tv/.Input/HW1\n      \
                        client: android.media.tv.ITvInputClient$Stub$Proxy@c1\n    \
                        android.os.Binder@a2: Session@b2\n      inputId: com.example.tv/.Input/HW2\n";
        let shown = |main: &str| {
            read(&output(
                &["HW1", "HW2"],
                &format!("{sessions}  mainSessionToken: {main}\n"),
            ))
            .shown
        };
        let id = |n| Some(format!("com.example.tv/.Input/HW{n}"));
        assert_eq!(shown("android.os.Binder@a2"), id(2));
        assert_eq!(shown("android.os.Binder@a1"), id(1));
        // Sessions, but none that the TV shows; and a token of none of them.
        assert_eq!(shown("null"), None);
        assert_eq!(shown("android.os.Binder@a3"), None);
    }

    /// The TV shows `shown`, whatever its output says.
    fn showing(output: &str, shown: &str) -> Inputs {
        let mut inputs = read(output);
        inputs.shown = Some(shown.to_owned());
        inputs
    }

    /// Reports of a Hisense and a Sony TV: the device's own input is named as the one shown.
    #[test]
    fn the_input_of_a_device_is_that_of_its_port() {
        for (output, port, device, other) in [
            (
                fixture!("inputs-hisense-input"),
                "com.vt.source.external/.hdmi.HdmiTvInputService/HW3",
                "com.vt.source.external/.hdmi.HdmiTvInputService/HDMI200004",
                "com.vt.source.external/.hdmi.HdmiTvInputService/HW2",
            ),
            (
                fixture!("inputs-sony-input"),
                "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW4",
                "com.sony.dtv.tvinput.external/.ExternalTvInputService/HDMI34000B",
                "com.sony.dtv.tvinput.external/.ExternalTvInputService/HW3",
            ),
        ] {
            for shown in [port, device] {
                let inputs = showing(output, shown);
                assert_eq!(inputs.shows(port), Some(true));
                assert_eq!(inputs.shows(device), Some(true));
                assert_eq!(inputs.shows(other), Some(false));
            }
            let inputs = read(output);
            assert_eq!(inputs.port_input(device).map(|i| i.id.as_str()), Some(port));
            assert_eq!(inputs.port_input(port), None);
        }
    }

    #[test]
    fn a_device_that_is_not_in_the_list_tells_its_port_by_its_identifier() {
        let service = "com.vt.source.external/.hdmi.HdmiTvInputService";
        let inputs = showing(
            fixture!("inputs-hisense-app"),
            &format!("{service}/HDMI200008"),
        );
        assert_eq!(inputs.shows(&format!("{service}/HW3")), Some(true));
        assert_eq!(inputs.shows(&format!("{service}/HW2")), Some(false));
        // The TV itself, and a port no input has.
        for shown in ["HDMI000004", "HDMI900004"] {
            let inputs = showing(
                fixture!("inputs-hisense-app"),
                &format!("{service}/{shown}"),
            );
            assert_eq!(inputs.shows(&format!("{service}/HW3")), Some(false));
        }
    }

    #[test]
    fn two_devices_at_one_port_are_two_inputs() {
        let output = output(
            &["HW3", "HDMI310004", "HDMI320008"],
            &format!("  mHardwareList:\n{}", hardware_line(3, 9, 3)),
        );
        let id = |name| format!("com.example.tv/.Input/{name}");
        let inputs = showing(&output, &id("HDMI310004"));
        assert_eq!(inputs.shows(&id("HW3")), Some(true));
        assert_eq!(inputs.shows(&id("HDMI320008")), Some(false));
    }

    #[test]
    fn whether_an_input_is_shown_is_not_known_without_one() {
        let inputs = read(fixture!("inputs-philips-app"));
        assert_eq!(inputs.shows(&inputs.inputs[0].id), None);
    }

    #[test]
    fn an_app_is_in_front() {
        for output in [
            fixture!("inputs-sony-app"),
            fixture!("inputs-hisense-app"),
            fixture!("inputs-hisense-playing"),
        ] {
            assert_eq!(read(output).shown, None);
        }
    }

    #[test]
    fn an_input_of_two_users_is_listed_once() {
        let first = output(&["HW0", "HW1"], "  mainSessionToken: null\n");
        let inputs = read(&format!("UserState (0):\n{first}UserState (10):\n{first}"));
        assert_eq!(inputs.inputs.len(), 2);
    }

    #[test]
    fn a_state_that_is_not_known_is_left_out() {
        let output = output(&["HW0", "HW1"], "").replacen("state: 0", "state: 7", 1);
        let states: Vec<_> = read(&output)
            .inputs
            .iter()
            .map(|input| input.state)
            .collect();
        assert_eq!(states, [None, Some(Connected)]);
    }

    #[test]
    fn no_inputs_is_a_value() {
        assert_eq!(
            read(&output(&[], "  packageSet:\n    com.example.tv\n")),
            Inputs::default()
        );
    }

    /// Review finding M3: a list without entries that was followed by a line the parser does
    /// not know was "not recognised", so a TV without inputs looked like one that cannot be
    /// read.
    #[test]
    fn no_inputs_before_a_section_that_is_not_known_is_a_value() {
        for sections in [
            "  vendorMap: a -> b\n    com.example.tv/.Input/HW0 -> connected\n  packageSet:\n",
            "  Vendor state\n",
            "vendor.flag=1\n",
        ] {
            let output = output(&[], sections);
            assert_eq!(parse(&output), Some(Inputs::default()), "{output:?}");
        }
        // After entries too: the lines of the unknown section are none of the list.
        let inputs = read(&output(&["HW1"], "  vendorMap:\n    x: info: none\n"));
        assert_eq!(inputs.inputs.len(), 1);
    }

    #[test]
    fn another_print_form_is_not_recognised() {
        for output in [
            "",
            "Can't find service: tv_input\n",
            "UserState (0):\n  mHardwareList:\n",
            // A list in which no line has the known form.
            "  inputMap: inputId -> TvInputState\n    com.example.tv/.Input/HW0 -> connected\n",
        ] {
            assert_eq!(parse(output), None, "{output:?}");
        }
    }

    #[test]
    fn an_input_over_a_bound_is_dropped_and_told() {
        let long = "x".repeat(256);
        let inputs = read(&output(&["HW0", &long], ""));
        assert_eq!(inputs.inputs.len(), 1);
        assert!(inputs.truncated);

        let ids: Vec<String> = (0..65).map(|n| format!("HW{n}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let inputs = read(&output(&ids[..64], ""));
        assert_eq!(inputs.inputs.len(), INPUTS_MAX);
        assert!(!inputs.truncated);
        let inputs = read(&output(&ids, ""));
        assert_eq!(inputs.inputs.len(), INPUTS_MAX);
        assert!(inputs.truncated);
    }

    #[test]
    fn the_debug_output_shows_no_name_of_a_device() {
        let text = format!("{:?}", read(fixture!("inputs-sony-input")));
        assert!(!text.contains("Example Box"), "{text}");
        assert!(text.contains("device: Some(11 characters)"), "{text}");
    }
}
