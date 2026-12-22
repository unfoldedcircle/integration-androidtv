//! The source list of a TV with ADB (design D5 and D6 of the change adb-features): which inputs of
//! the TV are offered and how they are named, one list of inputs and apps in which each name is
//! unique, and what a selected source asks of the TV.
//!
//! [`InputAnswers::offered`] joins what the TV told about its inputs. The result and the installed
//! apps are the [`Lists`] of the TV: what is published and kept, with the TV's own names.
//! [`Lists::after`] says what stays of them when an answer is missing. From them,
//! [`Sources::new`] makes the source list, whose names are unique.
//!
//! Pure: no I/O and no clock. The names of inputs and apps are not for the log (design D14).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::collections::{HashMap, HashSet};

use adb_client::core::launch::{InputMethod, input_command};
use adb_client::{InputKind, helper, query};
use androidtv_remote::keycode::KeyCode;

use crate::apps::{Apps, INPUTS};
use crate::device::commands::AdbCommand;
use crate::installed::list::{self, InstalledApp, InstalledApps, MAX_NAME_CHARS, clean_name};

/// The most inputs of a list; the rest are left out. As many as the TV is asked for.
pub const MAX_INPUTS: usize = adb_client::core::query::inputs::INPUTS_MAX;

/// An input of the TV that is offered as a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// The TV's identifier of the input, by which it is shown.
    pub id: String,
    /// The TV's or the user's name for it, cleaned; not unique, and without the addition a name
    /// that comes twice has in the source list.
    pub name: String,
    /// The number of its HDMI port, from 1; `None` for another connector, or if it is not known.
    pub port: Option<u8>,
}

impl Input {
    /// The input with its name cleaned, at most [`MAX_NAME_CHARS`] characters; without a name it
    /// is `HDMI <port>`. A port of 0 is none.
    ///
    /// `None` for an identifier the TV cannot be asked to show, and without a name and a port.
    #[must_use]
    pub fn new(id: &str, name: &str, port: Option<u8>) -> Option<Self> {
        input_command(id, InputMethod::default()).ok()?;
        let port = port.filter(|&port| port > 0);
        let name = Some(clean_name(name, ""))
            .filter(|name| !name.is_empty())
            .or_else(|| port.map(port_name))?;
        Some(Self {
            id: id.to_owned(),
            name,
            port,
        })
    }
}

/// The inputs without a further one of an identifier, at most [`MAX_INPUTS`].
pub(crate) fn bounded(inputs: impl IntoIterator<Item = Input>) -> Vec<Input> {
    let mut seen = HashSet::new();
    inputs
        .into_iter()
        .filter(|input| seen.insert(input.id.clone()))
        .take(MAX_INPUTS)
        .collect()
}

/// What the TV told about its inputs. Each answer may be missing (`None`): the helper does not run
/// on every TV, and a TV can print something the queries do not know.
#[derive(Debug, Clone, Copy, Default)]
pub struct InputAnswers<'a> {
    /// The helper's inputs: the TV's labels, and which inputs can be shown directly.
    pub helper: Option<&'a [helper::TvInput]>,
    /// The inputs of the TV's shell: the HDMI ports.
    pub shell: Option<&'a query::Inputs>,
    /// The user's labels and the inputs the user hid.
    pub labels: Option<&'a query::InputLabels>,
}

/// Which of the [`InputAnswers`] tell something, or a list of inputs was joined from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToldBy {
    /// The helper's inputs.
    pub helper: bool,
    /// The inputs of the TV's shell.
    pub shell: bool,
    /// The user's labels and the inputs the user hid.
    pub labels: bool,
}

impl ToldBy {
    /// Whether every answer of `other` is among these.
    #[must_use]
    pub fn covers(self, other: Self) -> bool {
        (self.helper || !other.helper)
            && (self.shell || !other.shell)
            && (self.labels || !other.labels)
    }
}

impl InputAnswers<'_> {
    /// Which answers tell something. One of the helper or the shell that names no connector does
    /// not: a TV that has just started can answer before it knows its inputs. An input the user hid
    /// is named all the same.
    #[must_use]
    pub fn told_by(&self) -> ToldBy {
        let is_connector = |kind| connector(kind).is_some();
        let names = |shell: &query::Inputs| shell.inputs.iter().any(|i| is_connector(i.kind));
        ToldBy {
            helper: self
                .helper
                .is_some_and(|inputs| inputs.iter().any(|input| is_connector(input.kind))),
            shell: self.shell.is_some_and(names),
            labels: self.labels.is_some(),
        }
    }

    /// The offered inputs in their order (`adb-mode` "Which inputs are offered", "The name of an
    /// input"): by HDMI port, then those without a port by the kind of their connector. Inputs of
    /// one port or kind are in the order of their identifiers, so the order does not depend on the
    /// TV's, which can change.
    ///
    /// `None` if neither the helper nor the shell told the inputs: that is not a TV without inputs.
    ///
    /// An input that only one of the two told is offered as well. Labels of an input that neither
    /// told are ignored.
    #[must_use]
    pub fn offered(&self) -> Option<Vec<Input>> {
        if self.helper.is_none() && self.shell.is_none() {
            return None;
        }
        let helper = self.helper.unwrap_or_default();
        let shell = self.shell.map_or(&[][..], |shell| &shell.inputs);
        let ids = shell
            .iter()
            .map(|input| input.id.as_str())
            .chain(helper.iter().map(|input| input.id.as_str()));
        let mut offered: Vec<(u8, Input)> = ids
            .filter_map(|id| {
                self.input(
                    id,
                    helper.iter().find(|input| input.id == id),
                    shell.iter().find(|input| input.id == id),
                )
            })
            .collect();
        offered.sort_by(|(rank, a), (other_rank, b)| {
            let key =
                |rank, input: &Input| (input.port.is_none(), input.port, rank, input.id.len());
            // `HW9` before `HW10`.
            key(*rank, a)
                .cmp(&key(*other_rank, b))
                .then_with(|| a.id.cmp(&b.id))
        });
        Some(bounded(offered.into_iter().map(|(_, input)| input)))
    }

    /// The input `id` with the rank of its connector, if it is offered.
    fn input(
        &self,
        id: &str,
        helper: Option<&helper::TvInput>,
        shell: Option<&query::TvInput>,
    ) -> Option<(u8, Input)> {
        let hidden = helper.is_some_and(|input| input.hidden == Some(true))
            || self.labels.is_some_and(|labels| labels.is_hidden(id));
        if hidden || helper.is_some_and(|input| !input.passthrough) {
            return None;
        }
        let kind = kind(
            helper.map(|input| input.kind),
            shell.map(|input| input.kind),
        )?;
        let (rank, kind_name) = connector(kind)?;
        let label = helper.map(|input| input.label.as_str());
        let port = shell
            .and_then(|input| input.port)
            // Without the shell's answer, the number the TV itself gives the port.
            .or_else(|| label.filter(|_| kind == InputKind::Hdmi).and_then(port_in))
            .filter(|&port| port > 0);
        let user = self.labels.and_then(|labels| labels.label(id));
        let custom = helper.and_then(|input| input.custom_label.as_deref());
        let name = [user, custom, label]
            .into_iter()
            .flatten()
            .map(|name| clean_name(name, ""))
            .find(|name| !name.is_empty())
            .or_else(|| port.map(port_name))
            .unwrap_or_else(|| kind_name.to_owned());
        Some((rank, Input::new(id, &name, port)?))
    }
}

/// What an input is by both answers. The helper knows Android's type of the input; the shell's
/// answer tells more only where that is "another one", or for the extra input of a device
/// connected by HDMI-CEC.
fn kind(helper: Option<InputKind>, shell: Option<InputKind>) -> Option<InputKind> {
    match (helper, shell) {
        (Some(_), Some(InputKind::HdmiDevice)) => Some(InputKind::HdmiDevice),
        (Some(InputKind::OtherHardware), Some(shell)) if shell != InputKind::App => Some(shell),
        (helper, shell) => helper.or(shell),
    }
}

/// The rank of a connector in the order of the inputs without a port, and its name; `None` for an
/// input that is no connector: a tuner, the input of an app, or of a device behind a connector.
fn connector(kind: InputKind) -> Option<(u8, &'static str)> {
    match kind {
        InputKind::Hdmi => Some((0, "HDMI")),
        InputKind::DisplayPort => Some((1, "DisplayPort")),
        InputKind::Dvi => Some((2, "DVI")),
        InputKind::Vga => Some((3, "VGA")),
        InputKind::Component => Some((4, "Component")),
        InputKind::Composite => Some((5, "Composite")),
        InputKind::SVideo => Some((6, "S-Video")),
        InputKind::Scart => Some((7, "SCART")),
        InputKind::OtherHardware => Some((8, "Input")),
        _ => None,
    }
}

/// The name of an HDMI port, as in the table of [`INPUTS`].
fn port_name(port: u8) -> String {
    format!("HDMI {port}")
}

/// The port a text names, if it is only that: `HDMI 1`, `HDMI1`.
fn port_in(label: &str) -> Option<u8> {
    let label = label.trim().to_ascii_lowercase();
    let number = label.strip_prefix("hdmi")?.trim_start();
    let digits = number.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| number.parse().ok()).flatten()
}

/// The key of an input while ADB is not connected (`adb-mode` "An input is shown through ADB"): of
/// the HDMI ports 1 to 4, and of an input without a port the key the selected source has without
/// ADB, for example `Composite 1`. ADB must not take that away.
fn input_key(source: &str, port: Option<u8>) -> Option<KeyCode> {
    let wanted = port.map_or_else(|| source.to_owned(), port_name);
    let (_, key) = INPUTS
        .iter()
        .find(|(name, _)| name.to_lowercase() == wanted.to_lowercase())?;
    key.parse().ok()
}

/// The apps the helper told: of an app with several activities the first, which is the one the TV
/// prefers.
impl From<&[helper::App]> for InstalledApps {
    fn from(apps: &[helper::App]) -> Self {
        Self::new(apps.iter().map(|app| InstalledApp {
            package: app.component.package().to_owned(),
            name: app.label.clone(),
            activity: Some(app.component.activity().to_owned()),
        }))
    }
}

/// What ADB told of a TV: published by the keeper of the TV and kept across restarts
/// ([`installed::file`](crate::installed::file)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lists {
    /// The offered inputs in their order ([`InputAnswers::offered`]); none on a streaming box, and
    /// before they were read.
    pub inputs: Vec<Input>,
    /// The answers `inputs` was joined from; none before they were read. Only [`Lists::after`]
    /// needs it.
    pub inputs_told_by: ToldBy,
    /// The installed apps; empty before they were read, on a TV that cannot run the helper, and on
    /// a SHIELD paired for its apps.
    pub apps: InstalledApps,
}

impl Lists {
    /// Whether both hold the same inputs and apps, whatever the apps whose image is kept: what is
    /// written, and what a user sees in the source list.
    #[must_use]
    pub fn same_kept(&self, other: &Self) -> bool {
        self.inputs == other.inputs
            && self.inputs_told_by == other.inputs_told_by
            && self.apps.same_apps(&other.apps)
    }

    /// The lists after the TV was asked again. `inputs` and `apps` are what it answered; an answer
    /// that is missing never takes away what an earlier one told (design D3):
    /// - **The apps** are replaced by the helper's answer. Without one they stay, and so with one
    ///   that names no app: a TV has at least its settings, and no app means "not read" here.
    /// - **The inputs** are joined again only if every answer the current ones were joined from
    ///   [tells something](InputAnswers::told_by) again, and if the helper or the shell does. Else
    ///   all of them stay as they are. So they lose neither the TV's names (the helper's) nor the
    ///   ports (the shell's) nor the user's names (the labels'), and no input the user hid comes
    ///   back. Inputs that never had an answer do not wait for it: a TV without the helper has those
    ///   of its shell. The list gets empty only when the user hid every input.
    #[must_use]
    pub fn after(&self, inputs: &InputAnswers<'_>, apps: Option<&[helper::App]>) -> Self {
        let mut lists = self.clone();
        let told_by = inputs.told_by();
        if told_by.covers(self.inputs_told_by)
            && (told_by.helper || told_by.shell)
            && let Some(offered) = inputs.offered()
        {
            lists.inputs = offered;
            lists.inputs_told_by = told_by;
        }
        if let Some(apps) = apps
            .map(InstalledApps::from)
            .filter(|apps| !apps.is_empty())
        {
            lists.apps = apps;
        }
        lists
    }
}

/// The source list of a TV with ADB: its inputs, then its apps, each name once regardless of case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// In the order of the source list.
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// The name in the source list.
    name: String,
    /// The TV's name, which it has in the source list while no other entry has the same.
    own: String,
    /// The TV's name with its addition, which it has while another one does.
    with_addition: Option<String>,
    what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Input {
        id: String,
        port: Option<u8>,
    },
    /// An app of ADB's list.
    App {
        package: String,
        activity: Option<String>,
    },
    /// An app of the SHIELD's or the built-in list, which ADB does not start.
    Other,
}

impl Sources {
    /// The source list for what ADB told. `shield` is the list of a SHIELD paired for its apps,
    /// also while it is still empty; `None` for every other TV.
    ///
    /// The apps after the inputs are (design D5):
    ///
    /// | TV | Apps |
    /// |---|---|
    /// | a SHIELD paired for its apps, its list read | the SHIELD's |
    /// | another TV, ADB's list read | ADB's |
    /// | any other | the built-in ones |
    ///
    /// **Names** (`adb-mode` "Each name of the source list with ADB is unique") are at most
    /// [`MAX_NAME_CHARS`] characters long. Entries with one name each get an addition: an app its
    /// package, an input `(HDMI <port>)`. These keep theirs:
    /// - an app of the SHIELD's or the built-in list, whose name is that list's: only the input
    ///   gets the addition;
    /// - an input already named as its own port, `HDMI 2` at port 2;
    /// - an input without a port, which has nothing to add.
    ///
    /// Where that does not tell two entries apart, the later one gets a number, `(2)`.
    #[must_use]
    pub fn new(lists: &Lists, shield: Option<&InstalledApps>, built_in: &Apps) -> Self {
        let (own, others) = match shield {
            Some(shield) if !shield.is_empty() => (None, shield.source_list()),
            None if !lists.apps.is_empty() => (Some(&lists.apps), Vec::new()),
            _ => (None, built_in.source_list()),
        };
        let mut wanted: Vec<Wanted> = lists.inputs.iter().map(Wanted::input).collect();
        if let Some(apps) = own {
            wanted.extend(apps.apps().iter().map(|app| Wanted::app(app, apps)));
        }
        let names = unique_names(&wanted, &others);
        let own = wanted.into_iter().zip(names).map(|(wanted, name)| Entry {
            name,
            with_addition: wanted.with_addition(),
            own: wanted.name,
            what: wanted.what,
        });
        let others = others.into_iter().map(|name| Entry {
            own: name.clone(),
            name,
            with_addition: None,
            what: What::Other,
        });
        Self {
            entries: own.chain(others).collect(),
        }
    }

    /// The names of the source list, in its order.
    #[must_use]
    pub fn source_list(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// What a selected source asks of the TV over ADB, with the way while ADB is not connected
    /// (design D6, `adb-mode` "A selected source is found in the lists of ADB"). Looked for in
    /// this order:
    /// 1. a name of the source list, regardless of case;
    /// 2. the package of an app of ADB's list;
    /// 3. `HDMI <n>`, regardless of case, as the first input at that port, whatever its name is;
    /// 4. the TV's name of an entry that has an addition now, regardless of case: the first input
    ///    or else the first app of that name, but the app first if it is a name of the built-in
    ///    apps;
    /// 5. the name with the addition of an entry that has none now, regardless of case.
    ///
    /// So an input at port 1 the user named `HDMI 2` is what the source `HDMI 2` selects: it is what
    /// the user sees under that name. The input at port 2 has its own name in the list.
    ///
    /// The last two are for a source a button or an activity stored before another entry got or
    /// lost the same name. `Console` was the input before an app of that name was installed.
    /// `Kodi` is on buttons from before ADB, which opened the app. A number, as in `AV (2)`, is not
    /// looked for: it does not say which entry had it.
    ///
    /// `None` if it is none of them, or an app of the SHIELD's or the built-in list: it is then
    /// resolved as for a TV without ADB. `tables` has the links of the built-in apps.
    #[must_use]
    pub fn select(&self, source: &str, tables: &Apps) -> Option<AdbCommand> {
        let wanted = source.to_lowercase();
        let is_wanted = |name: &str| name.to_lowercase() == wanted;
        let by_name = |entry: &&Entry| is_wanted(&entry.name);
        let by_package =
            |entry: &&Entry| matches!(&entry.what, What::App { package, .. } if package == source);
        let by_port = |entry: &&Entry| {
            matches!(entry.what, What::Input { port: Some(port), .. }
                if is_wanted(&port_name(port)))
        };
        let by_own_name = |entry: &&Entry| is_wanted(&entry.own);
        let app_first = tables.source_link(source).is_some();
        let is_app = |entry: &&Entry| matches!(entry.what, What::App { .. });
        let by_addition = |entry: &&Entry| entry.with_addition.as_deref().is_some_and(is_wanted);
        let entries = || self.entries.iter();
        let entry = entries()
            .find(by_name)
            .or_else(|| entries().find(by_package))
            .or_else(|| entries().find(by_port))
            .or_else(|| entries().find(|entry| app_first && is_app(entry) && by_own_name(entry)))
            .or_else(|| entries().find(by_own_name))
            .or_else(|| entries().find(by_addition))?;
        match &entry.what {
            What::Input { id, port } => Some(AdbCommand::ShowInput {
                id: id.clone(),
                port: *port,
                fallback: input_key(source, *port),
            }),
            What::App { package, activity } => Some(AdbCommand::OpenApp {
                package: package.clone(),
                activity: activity.clone(),
                // The store is always a way here: ADB has no option for it (design D6).
                fallback: list::fallback(package, tables, true).unwrap_or_else(|| package.clone()),
            }),
            What::Other => None,
        }
    }

    /// The name in the source list of the input with the identifier `id`; `None` for one that is
    /// not offered.
    #[must_use]
    pub fn input_name(&self, id: &str) -> Option<&str> {
        self.name_of(|what| matches!(what, What::Input { id: own, .. } if own == id))
    }

    /// The name in the source list of the app `package` of ADB's list; `None` for an app that is
    /// not in it, and always while the apps are the SHIELD's or the built-in ones.
    #[must_use]
    pub fn app_name(&self, package: &str) -> Option<&str> {
        self.name_of(|what| matches!(what, What::App { package: own, .. } if own == package))
    }

    fn name_of(&self, is: impl Fn(&What) -> bool) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| is(&entry.what))?;
        Some(&entry.name)
    }
}

/// An entry before its name is unique.
struct Wanted {
    /// The TV's name, within the bound.
    name: String,
    /// What is added to a name that comes twice.
    addition: Option<String>,
    /// Whether the entry keeps its name when it comes twice.
    keeps: bool,
    what: What,
}

impl Wanted {
    fn input(input: &Input) -> Self {
        let port = input.port.map(port_name);
        let is_port = port
            .as_ref()
            .is_some_and(|port| port.to_lowercase() == input.name.to_lowercase());
        Self {
            name: cut(&input.name, MAX_NAME_CHARS),
            addition: port.filter(|_| !is_port),
            keeps: is_port,
            what: What::Input {
                id: input.id.clone(),
                port: input.port,
            },
        }
    }

    fn app(app: &InstalledApp, apps: &InstalledApps) -> Self {
        // The TV's name, without what makes it unique among the apps only.
        let name = apps.names().get(&app.package).unwrap_or(&app.name);
        Self {
            name: cut(name, MAX_NAME_CHARS),
            addition: Some(app.package.clone()),
            keeps: false,
            what: What::App {
                package: app.package.clone(),
                activity: app.activity.clone(),
            },
        }
    }

    /// The name with the addition; `None` without one, or if it leaves no room for the name.
    fn with_addition(&self) -> Option<String> {
        added(&self.name, self.addition.as_deref()?)
    }
}

/// The unique names of `wanted`, none of them one of `others`, regardless of case
/// ([`Sources::new`] has the rule). A name that comes once is never changed for one with an
/// addition that happens to equal it.
fn unique_names(wanted: &[Wanted], others: &[String]) -> Vec<String> {
    let mut taken: HashSet<String> = others.iter().map(|name| name.to_lowercase()).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for name in wanted.iter().map(|entry| entry.name.to_lowercase()) {
        *count.entry(name).or_default() += 1;
    }
    let kept: Vec<bool> = wanted
        .iter()
        .map(|entry| {
            let name = entry.name.to_lowercase();
            (entry.keeps || count.get(&name) == Some(&1)) && taken.insert(name)
        })
        .collect();
    wanted
        .iter()
        .zip(kept)
        .map(|(entry, kept)| {
            if kept {
                entry.name.clone()
            } else {
                told_apart(entry, &mut taken)
            }
        })
        .collect()
}

/// The name of `entry` with its addition, else with the first number that makes it unique.
fn told_apart(entry: &Wanted, taken: &mut HashSet<String>) -> String {
    let first = match &entry.addition {
        Some(_) => entry.with_addition(),
        None => Some(entry.name.clone()),
    };
    if let Some(name) = first
        && taken.insert(name.to_lowercase())
    {
        return name;
    }
    let mut number = 2_usize;
    loop {
        // A number is far shorter than a name can be.
        if let Some(name) = added(&entry.name, &number.to_string())
            && taken.insert(name.to_lowercase())
        {
            return name;
        }
        number += 1;
    }
}

/// `<name> (<addition>)`, with the name cut so that it is within the bound; `None` for an addition
/// that leaves no room for a name.
fn added(name: &str, addition: &str) -> Option<String> {
    let addition = format!(" ({addition})");
    let room = MAX_NAME_CHARS.checked_sub(addition.chars().count())?;
    (room > 0).then(|| cut(name, room) + &addition)
}

/// The first `chars` characters of `name`, without white space at the end.
fn cut(name: &str, chars: usize) -> String {
    let cut: String = name.chars().take(chars).collect();
    cut.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use adb_client::Component;
    use adb_client::core::query::{apps, input_labels, inputs};
    use proptest::prelude::*;

    use super::*;
    use crate::device::commands::Command;

    /// What a TV printed for a query: `crates/adb-client/tests/data/query/README.md` names the
    /// device and the state each comes from.
    macro_rules! output {
        ($name:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../adb-client/tests/data/query/",
                $name,
                ".txt"
            ))
        };
    }

    const SONY: &str = "com.sony.dtv.tvinput.external/.ExternalTvInputService/";
    const HISENSE: &str = "com.vt.source.external/.hdmi.HdmiTvInputService/";

    fn shell(output: &str) -> query::Inputs {
        inputs::parse(output).expect("recognised")
    }

    fn sony_labels() -> query::InputLabels {
        input_labels::parse(output!("input-labels")).expect("recognised")
    }

    /// The helper's answer about an input that can be shown, with the TV's label.
    fn told(id: &str, kind: InputKind, label: &str) -> helper::TvInput {
        helper::TvInput {
            id: id.to_owned(),
            kind,
            type_number: 0,
            state: None,
            label: label.to_owned(),
            custom_label: None,
            parent: None,
            passthrough: true,
            hidden: None,
        }
    }

    /// The helper's answer on the TV of `shell`: `label` tells the TV's label of an input.
    fn helper_of(
        shell: &query::Inputs,
        label: impl Fn(&query::TvInput) -> String,
    ) -> Vec<helper::TvInput> {
        shell
            .inputs
            .iter()
            .map(|input| {
                let mut told = told(&input.id, input.kind, &label(input));
                told.passthrough = !matches!(input.kind, InputKind::Tuner | InputKind::App);
                told
            })
            .collect()
    }

    fn of_shell(shell: &query::Inputs) -> Vec<Input> {
        let answers = InputAnswers {
            shell: Some(shell),
            ..InputAnswers::default()
        };
        answers.offered().expect("answered")
    }

    fn of_helper(helper: &[helper::TvInput]) -> Vec<Input> {
        let answers = InputAnswers {
            helper: Some(helper),
            ..InputAnswers::default()
        };
        answers.offered().expect("answered")
    }

    fn names(inputs: &[Input]) -> Vec<&str> {
        inputs.iter().map(|input| input.name.as_str()).collect()
    }

    fn input(id: &str, name: &str, port: Option<u8>) -> Input {
        Input::new(id, name, port).expect("an input")
    }

    fn app(package: &str, name: &str) -> InstalledApp {
        InstalledApp {
            package: package.to_owned(),
            name: name.to_owned(),
            activity: Some(format!("{package}.Main")),
        }
    }

    fn lists(inputs: Vec<Input>, apps: Vec<InstalledApp>) -> Lists {
        Lists {
            inputs,
            apps: InstalledApps::new(apps),
            ..Lists::default()
        }
    }

    /// The sources of a TV that is no SHIELD paired for its apps.
    fn sources(inputs: Vec<Input>, apps: Vec<InstalledApp>) -> Sources {
        Sources::new(&lists(inputs, apps), None, &Apps::built_in())
    }

    fn select(sources: &Sources, source: &str) -> Option<AdbCommand> {
        sources.select(source, &Apps::built_in())
    }

    /// The identifier of the input or the package of the app a source selects.
    fn selected(sources: &Sources, source: &str) -> Option<String> {
        match select(sources, source)? {
            AdbCommand::ShowInput { id, .. } => Some(id),
            AdbCommand::OpenApp { package, .. } => Some(package),
            AdbCommand::Shell(_) => None,
        }
    }

    // Which inputs are offered, their names and order.

    /// Spec "Which inputs are offered": no tuner, no input of an app, not the extra input of the
    /// device at HDMI 2; an input with nothing connected is offered.
    #[test]
    fn the_inputs_of_a_hisense_without_the_helper() {
        for output in [
            output!("inputs-hisense-app"),
            output!("inputs-hisense-input"),
            output!("inputs-hisense-playing"),
        ] {
            let offered = of_shell(&shell(output));
            assert_eq!(
                offered,
                [
                    input(&format!("{HISENSE}HW2"), "HDMI 1", Some(1)),
                    input(&format!("{HISENSE}HW3"), "HDMI 2", Some(2)),
                    input(&format!("{HISENSE}HW4"), "HDMI 3", Some(3)),
                    input(
                        "com.vt.source.external/.dp.DpTvInputService/HW7",
                        "DisplayPort",
                        None
                    ),
                    input(
                        "com.vt.source.external/.composite.CompositeTvInputService/HW5",
                        "Composite",
                        None
                    ),
                ],
                "whatever is connected or shown"
            );
        }
    }

    #[test]
    fn the_inputs_of_a_philips_are_ordered_by_port_then_by_connector() {
        let offered = of_shell(&shell(output!("inputs-philips-app")));
        assert_eq!(
            names(&offered),
            [
                "HDMI 1",
                "HDMI 2",
                "HDMI 3",
                "HDMI 4",
                "VGA",
                "Component",
                "Composite",
                "SCART"
            ]
        );
        assert_eq!(
            offered[3].id,
            "com.mediatek.tvinput/.hdmi.HDMIInputService/HW8"
        );
    }

    /// Spec "Named by the user" and "An input the user hid", with the label of a tuner's and a
    /// hidden input next to them.
    #[test]
    fn the_inputs_of_a_sony_have_the_names_of_the_user_and_not_the_hidden_one() {
        let shell = shell(output!("inputs-sony-input"));
        assert_eq!(
            names(&of_shell(&shell)),
            ["HDMI 1", "HDMI 2", "HDMI 3", "HDMI 4", "Composite"]
        );
        let labels = sony_labels();
        assert!(labels.is_hidden(&format!("{SONY}HW6")));
        let helper = helper_of(&shell, |input| {
            input
                .port
                .map_or("Video".to_owned(), |port| format!("HDMI {port} (4K)"))
        });
        let answers = InputAnswers {
            helper: Some(&helper),
            shell: Some(&shell),
            labels: Some(&labels),
        };
        let offered = answers.offered().expect("answered");
        assert_eq!(
            names(&offered),
            [
                "Küche: Radio, 映画 & 100 %",
                "Bob's_box-(old)!~*.",
                "Games console",
                "HDMI 4 (4K)"
            ]
        );
        assert_eq!(
            offered.iter().map(|input| input.port).collect::<Vec<_>>(),
            [Some(1), Some(2), Some(3), Some(4)]
        );
    }

    #[test]
    fn a_box_has_no_inputs_and_a_missing_answer_is_not_a_box() {
        for output in [output!("inputs-shield-home"), output!("inputs-onn-home")] {
            assert_eq!(of_shell(&shell(output)), []);
        }
        let labels = sony_labels();
        let answers = InputAnswers {
            labels: Some(&labels),
            ..InputAnswers::default()
        };
        assert_eq!(answers.offered(), None);
        assert_eq!(InputAnswers::default().offered(), None);
        assert_eq!(of_helper(&[]), []);
    }

    /// Design D3: every combination of the answers the kept inputs were joined from and the ones that
    /// are there now. They change only if none of the first is missing.
    #[test]
    fn inputs_are_joined_again_only_with_every_answer_they_came_from() {
        let combinations = || {
            (0..8_u8).map(|bits| ToldBy {
                helper: bits & 1 != 0,
                shell: bits & 2 != 0,
                labels: bits & 4 != 0,
            })
        };
        let shell = shell(output!("inputs-sony-input"));
        let labels = sony_labels();
        let helper = helper_of(&shell, |_| "Of the TV".to_owned());
        for (before, now) in combinations().flat_map(|a| combinations().map(move |b| (a, b))) {
            let kept = Lists {
                inputs: vec![input("a/.S/HW3", "Kept", Some(1))],
                inputs_told_by: before,
                ..Lists::default()
            };
            let answers = InputAnswers {
                helper: now.helper.then_some(&helper[..]),
                shell: now.shell.then_some(&shell),
                labels: now.labels.then_some(&labels),
            };
            assert_eq!(answers.told_by(), now);
            let after = kept.after(&answers, None);
            let missing = (before.helper && !now.helper)
                || (before.shell && !now.shell)
                || (before.labels && !now.labels);
            // The labels alone do not tell which inputs there are.
            if missing || !(now.helper || now.shell) {
                assert_eq!(after, kept, "{before:?}, {now:?}");
            } else {
                assert_eq!(Some(after.inputs), answers.offered(), "{before:?}, {now:?}");
                assert_eq!(after.inputs_told_by, now);
            }
        }
    }

    /// The names of the user and the TV, and what the user hid, survive the answers that fail.
    #[test]
    fn a_failed_answer_costs_no_name_and_shows_no_hidden_input() {
        let shell = shell(output!("inputs-sony-input"));
        let labels = sony_labels();
        let helper = helper_of(&shell, |_| "Of the TV".to_owned());
        let all = InputAnswers {
            helper: Some(&helper),
            shell: Some(&shell),
            labels: Some(&labels),
        };
        let read = Lists::default().after(&all, None);
        assert_eq!(
            names(&read.inputs),
            [
                "Küche: Radio, 映画 & 100 %",
                "Bob's_box-(old)!~*.",
                "Games console",
                "Of the TV"
            ]
        );
        for answers in [
            InputAnswers {
                helper: None,
                ..all
            },
            InputAnswers { shell: None, ..all },
            InputAnswers {
                labels: None,
                ..all
            },
            InputAnswers::default(),
        ] {
            assert_eq!(read.after(&answers, None), read, "{:?}", answers.told_by());
        }
        // A TV without the helper gets what its shell tells, the user's names included.
        let without = InputAnswers {
            helper: None,
            ..all
        };
        assert_eq!(
            names(&Lists::default().after(&without, None).inputs),
            [
                "Küche: Radio, 映画 & 100 %",
                "Bob's_box-(old)!~*.",
                "Games console",
                "HDMI 4"
            ]
        );
    }

    /// Spec "A TV that names no input": a TV that has just started may not know its inputs yet, or
    /// only those of its tuner and its apps. Only the user's own choice empties the list.
    #[test]
    fn an_answer_that_names_no_connector_takes_no_input_away() {
        let shell = shell(output!("inputs-sony-input"));
        let labels = sony_labels();
        let helper = helper_of(&shell, |_| "Of the TV".to_owned());
        let all = InputAnswers {
            helper: Some(&helper),
            shell: Some(&shell),
            labels: Some(&labels),
        };
        let read = Lists::default().after(&all, None);
        assert_eq!(read.inputs.len(), 4);
        let mut tuners = shell.clone();
        tuners
            .inputs
            .retain(|input| matches!(input.kind, InputKind::Tuner | InputKind::App));
        assert!(!tuners.inputs.is_empty(), "a tuner or an app's input");
        for none in [&shell_of_a_box(), &tuners] {
            let nothing = InputAnswers {
                helper: Some(&[]),
                shell: Some(none),
                ..all
            };
            assert_eq!(read.after(&nothing, None), read);
            // A box had none before, and has none after it.
            assert_eq!(Lists::default().after(&nothing, None), Lists::default());
            // The helper names them, and the shell not yet: the ports would go.
            let of_one = InputAnswers {
                shell: Some(none),
                ..all
            };
            assert_eq!(read.after(&of_one, None), read);
            let first = Lists::default().after(&of_one, None);
            assert_eq!(first.inputs.len(), 4);
            assert_eq!(first.after(&all, None), read, "once the shell names them");
        }

        // All of them hidden by the user, at the TV or by its setting.
        let mut all_hidden = labels.clone();
        all_hidden.hidden = shell.inputs.iter().map(|input| input.id.clone()).collect();
        let hidden = InputAnswers {
            labels: Some(&all_hidden),
            ..all
        };
        let after = read.after(&hidden, None);
        assert_eq!(after.inputs, []);
        assert_eq!(after.inputs_told_by, hidden.told_by());
        let mut helper = helper.clone();
        for input in &mut helper {
            input.hidden = Some(true);
        }
        let hidden = InputAnswers {
            helper: Some(&helper),
            ..all
        };
        assert_eq!(read.after(&hidden, None).inputs, []);
    }

    fn shell_of_a_box() -> query::Inputs {
        shell(output!("inputs-onn-home"))
    }

    /// The apps stay without an answer, and with one that names none.
    #[test]
    fn the_apps_are_replaced_only_by_apps() {
        let lists = lists(Vec::new(), vec![app("org.xbmc.kodi", "Kodi")]);
        let none = InputAnswers::default();
        assert_eq!(lists.after(&none, None), lists);
        assert_eq!(lists.after(&none, Some(&[])), lists);
        let plex = helper::App {
            component: Component::new("com.plexapp.android", "com.plexapp.android.Main")
                .expect("a component"),
            label: "Plex".to_owned(),
            banner: true,
        };
        let after = lists.after(&none, Some(&[plex]));
        assert_eq!(after.apps.source_list(), ["Plex"]);
    }

    /// Spec "The name of an input": each name in turn, and the next one for an empty one.
    #[test]
    fn the_name_of_an_input_is_the_first_that_is_not_empty() {
        let id = format!("{SONY}HW2");
        let shell = shell(output!("inputs-sony-app"));
        let mut labels = sony_labels();
        let mut helper = [told(&id, InputKind::Hdmi, " eARC\u{7} ")];
        helper[0].custom_label = Some("Console".to_owned());
        let name = |helper: &[helper::TvInput], labels: &query::InputLabels| {
            let answers = InputAnswers {
                helper: Some(helper),
                shell: Some(&shell),
                labels: Some(labels),
            };
            answers.offered().expect("answered")[0].name.clone()
        };
        assert_eq!(name(&helper, &labels), "Küche: Radio, 映画 & 100 %");
        for entry in &mut labels.labels {
            entry.label = " \u{1}".to_owned();
        }
        assert_eq!(name(&helper, &labels), "Console");
        helper[0].custom_label = Some("  ".to_owned());
        assert_eq!(name(&helper, &labels), "eARC");
        helper[0].label = "\t".to_owned();
        assert_eq!(name(&helper, &labels), "HDMI 1");
        helper[0].label = "x".repeat(150);
        assert_eq!(name(&helper, &labels), "x".repeat(100));
        // The kind, where the port is not known.
        assert_eq!(
            names(&of_helper(&[
                told("a/.S/HW1", InputKind::Hdmi, ""),
                told("a/.S/HW2", InputKind::SVideo, ""),
                told("a/.S/HW3", InputKind::OtherHardware, ""),
            ])),
            ["HDMI", "S-Video", "Input"]
        );
    }

    #[test]
    fn labels_of_unknown_inputs_change_nothing() {
        let shell = shell(output!("inputs-hisense-app"));
        let labels = sony_labels();
        let answers = InputAnswers {
            helper: None,
            shell: Some(&shell),
            labels: Some(&labels),
        };
        assert_eq!(answers.offered(), Some(of_shell(&shell)));
    }

    #[test]
    fn what_the_helper_tells_leaves_an_input_out() {
        let shown = || told("a/.S/HW1", InputKind::Hdmi, "One");
        let mut channels = shown();
        channels.passthrough = false;
        let mut hidden = shown();
        hidden.hidden = Some(true);
        let mut not_hidden = shown();
        not_hidden.hidden = Some(false);
        assert_eq!(of_helper(&[channels]), []);
        assert_eq!(of_helper(&[hidden]), []);
        assert_eq!(names(&of_helper(&[not_hidden])), ["One"]);
        for kind in [InputKind::Tuner, InputKind::App, InputKind::HdmiDevice] {
            assert_eq!(of_helper(&[told("a/.S/HW1", kind, "One")]), [], "{kind:?}");
        }
        // One the TV cannot be asked for.
        assert_eq!(
            of_helper(&[told("a/.Größe/HW1", InputKind::Hdmi, "One")]),
            []
        );
    }

    #[test]
    fn an_input_only_one_answer_has_is_offered_and_the_kinds_are_joined() {
        let shell = shell(output!("inputs-hisense-input"));
        let device = format!("{HISENSE}HDMI200004");
        let helper = [
            // The helper cannot tell that it is a device, the shell can.
            told(&device, InputKind::Hdmi, "Stick"),
            told("com.example.1/.S/HW9", InputKind::Component, "Extra"),
        ];
        let answers = InputAnswers {
            helper: Some(&helper),
            shell: Some(&shell),
            labels: None,
        };
        let offered = answers.offered().expect("answered");
        assert_eq!(
            names(&offered),
            [
                "HDMI 1",
                "HDMI 2",
                "HDMI 3",
                "DisplayPort",
                "Extra",
                "Composite"
            ]
        );
        use InputKind::{App, Hdmi, HdmiDevice, OtherHardware, Tuner};
        for (helper, shell, joined) in [
            (Some(Hdmi), Some(App), Some(Hdmi)),
            (Some(Hdmi), Some(OtherHardware), Some(Hdmi)),
            (Some(Hdmi), Some(HdmiDevice), Some(HdmiDevice)),
            (Some(OtherHardware), Some(Hdmi), Some(Hdmi)),
            (Some(OtherHardware), Some(Tuner), Some(Tuner)),
            (Some(OtherHardware), Some(App), Some(OtherHardware)),
            (Some(OtherHardware), None, Some(OtherHardware)),
            (None, Some(Tuner), Some(Tuner)),
        ] {
            assert_eq!(kind(helper, shell), joined, "{helper:?} {shell:?}");
        }
    }

    /// Without the shell's answer the number in the TV's own label is the port, so that its key
    /// is still the way while ADB is not connected.
    #[test]
    fn without_the_shell_the_label_of_the_tv_names_the_port() {
        let mut named = told("a/.S/HW9", InputKind::Hdmi, "hdmi1");
        named.custom_label = Some("Console".to_owned());
        let offered = of_helper(&[
            told("a/.S/HW10", InputKind::Hdmi, "HDMI 2"),
            named,
            told("a/.S/HW3", InputKind::Hdmi, "HDMI 0"),
            told("a/.S/HW4", InputKind::Hdmi, "HDMI 3 (ARC)"),
            told("a/.S/HW5", InputKind::Hdmi, "HDMI 300"),
            told("a/.S/HW6", InputKind::Composite, "HDMI 4"),
        ]);
        assert_eq!(
            offered,
            [
                input("a/.S/HW9", "Console", Some(1)),
                input("a/.S/HW10", "HDMI 2", Some(2)),
                input("a/.S/HW3", "HDMI 0", None),
                input("a/.S/HW4", "HDMI 3 (ARC)", None),
                input("a/.S/HW5", "HDMI 300", None),
                input("a/.S/HW6", "HDMI 4", None),
            ]
        );
        // The user's label does not: it is what the user calls it.
        let mut renamed = told("a/.S/HW1", InputKind::Hdmi, "");
        renamed.custom_label = Some("HDMI 2".to_owned());
        assert_eq!(of_helper(&[renamed]), [input("a/.S/HW1", "HDMI 2", None)]);
    }

    #[test]
    fn a_port_of_0_is_none_and_inputs_at_one_port_are_ordered_by_their_identifier() {
        let mut shell = shell(output!("inputs-hisense-app"));
        for input in &mut shell.inputs {
            if input.port.is_some() {
                input.port = Some(if input.id.ends_with("HW2") { 0 } else { 2 });
            }
        }
        shell.inputs.reverse();
        let offered = of_shell(&shell);
        assert_eq!(
            offered[..3],
            [
                input(&format!("{HISENSE}HW3"), "HDMI 2", Some(2)),
                input(&format!("{HISENSE}HW4"), "HDMI 2", Some(2)),
                input(&format!("{HISENSE}HW2"), "HDMI", None),
            ]
        );
        let sources = sources(offered, vec![app("com.example.a", "A")]);
        assert_eq!(sources.source_list()[..3], ["HDMI 2", "HDMI 2 (2)", "HDMI"]);
        assert_eq!(selected(&sources, "HDMI 2"), Some(format!("{HISENSE}HW3")));
        assert_eq!(
            selected(&sources, "HDMI 2 (2)"),
            Some(format!("{HISENSE}HW4"))
        );
        assert_eq!(selected(&sources, "HDMI 0"), None);
    }

    #[test]
    fn at_most_64_inputs_are_offered_and_each_identifier_once() {
        let many: Vec<helper::TvInput> = (0..80)
            .chain(0..80)
            .map(|n| told(&format!("a/.S/HW{n}"), InputKind::Hdmi, ""))
            .collect();
        let offered = of_helper(&many);
        assert_eq!(offered.len(), MAX_INPUTS);
        assert_eq!(offered[63].id, "a/.S/HW63");
    }

    // The source list.

    /// Spec "A TV set" and "A streaming box".
    #[test]
    fn the_inputs_come_before_the_apps() {
        let apps = || {
            vec![
                app("com.netflix.ninja", "Netflix"),
                app("de.swr.avp.ard.tv", "ARD Mediathek"),
            ]
        };
        let inputs = vec![
            input("a/.S/HW2", "Console", Some(1)),
            input("a/.S/HW3", "", Some(2)),
        ];
        assert_eq!(
            sources(inputs, apps()).source_list(),
            ["Console", "HDMI 2", "ARD Mediathek", "Netflix"]
        );
        assert_eq!(
            sources(Vec::new(), apps()).source_list(),
            ["ARD Mediathek", "Netflix"]
        );
    }

    /// The apps of an onn, two activities of one app of a Sony, and an archived app, which has a
    /// launcher entry that installs it again.
    #[test]
    fn the_apps_of_the_helper_have_their_activity() {
        let of = |output: &str| -> InstalledApps {
            let activities = apps::parse(output).expect("recognised").activities;
            let apps: Vec<helper::App> = activities
                .into_iter()
                .map(|component: Component| helper::App {
                    label: format!("Name of {}", component.package()),
                    component,
                    banner: true,
                })
                .collect();
            InstalledApps::from(&apps[..])
        };
        let lists = Lists {
            apps: of(output!("apps-onn")),
            ..Lists::default()
        };
        assert_eq!(lists.apps.len(), 6);
        let sources = Sources::new(&lists, None, &Apps::built_in());
        assert_eq!(
            select(&sources, "name of com.example.16"),
            Some(AdbCommand::OpenApp {
                package: "com.example.16".to_owned(),
                activity: Some("com.example.16.app.ReactivateActivity".to_owned()),
                fallback: "com.example.16".to_owned(),
            }),
            "an archived app is an app like any other"
        );
        let sony = of(output!("apps-sony"));
        let timers = sony.by_package("com.sony.dtv.timers").expect("listed");
        assert_eq!(
            timers.activity.as_deref(),
            Some("com.sony.dtv.activity.TimersMainActivity"),
            "the first one"
        );
    }

    /// Spec "Two apps with one name": both get their package.
    #[test]
    fn two_apps_with_one_name_both_have_their_package() {
        let sources = sources(
            Vec::new(),
            vec![app("com.example.b", "TV"), app("com.example.a", "tv")],
        );
        assert_eq!(
            sources.source_list(),
            ["TV (com.example.b)", "tv (com.example.a)"]
        );
        assert_eq!(
            sources.app_name("com.example.a"),
            Some("tv (com.example.a)")
        );
        assert_eq!(
            selected(&sources, "TV").as_deref(),
            Some("com.example.b"),
            "a name from before the other one was there: the first of them"
        );
    }

    /// Spec "A stored name whose entry got an addition" and "A stored name whose entry lost its
    /// addition": what a button or an activity stored goes on working when another entry gets or
    /// loses the same name.
    #[test]
    fn a_stored_name_works_when_another_entry_gets_or_loses_it() {
        let console = || input("a/.S/HW1", "Console", Some(1));
        let of = |inputs, apps| {
            let mut all = vec![app("com.example.z", "Z")];
            all.extend(apps);
            sources(inputs, all)
        };
        // An app with the name of the input is installed: the input is what the button showed.
        let alone = of(vec![console()], Vec::new());
        let with_app = of(vec![console()], vec![app("com.example.console", "console")]);
        assert_eq!(alone.source_list()[0], "Console");
        assert_eq!(with_app.source_list()[0], "Console (HDMI 1)");
        // And back: every name of the longer list, once the other entry is gone.
        for (sources, source, id) in [
            (&alone, "Console", "a/.S/HW1"),
            (&with_app, "Console", "a/.S/HW1"),
            (&with_app, "CONSOLE", "a/.S/HW1"),
            (&alone, "Console (HDMI 1)", "a/.S/HW1"),
            (&alone, "console (hdmi 1)", "a/.S/HW1"),
            (
                &of(Vec::new(), vec![app("com.example.console", "Console")]),
                "console (com.example.console)",
                "com.example.console",
            ),
        ] {
            assert_eq!(selected(sources, source).as_deref(), Some(id), "{source}");
        }
        // An addition that is not the entry's names nothing.
        for source in ["Console (HDMI 2)", "Console (com.example.z)", "Console (2)"] {
            assert_eq!(selected(&alone, source), None, "{source}");
        }
        // The name as it is in the list comes before a name without its addition.
        let named = of(
            vec![console(), input("a/.S/HW2", "Console (HDMI 1)", Some(2))],
            vec![app("com.example.console", "Console")],
        );
        assert_eq!(
            selected(&named, "Console (HDMI 1)").as_deref(),
            Some("a/.S/HW2")
        );
        // And so does the port: an input at port 1 the user named as another port.
        let swapped = of(
            vec![
                input("a/.S/HW1", "HDMI 3", Some(1)),
                input("a/.S/HW3", "TV", Some(3)),
            ],
            vec![app("com.example.a", "HDMI 3")],
        );
        assert_eq!(selected(&swapped, "HDMI 3").as_deref(), Some("a/.S/HW3"));
    }

    /// Spec "A button of a built-in app from before ADB": it opens the app, as it always did.
    #[test]
    fn the_name_of_a_built_in_app_is_the_app_before_an_input() {
        let both = sources(
            vec![
                input("a/.S/HW1", "Kodi", Some(1)),
                input("a/.S/HW2", "Netflix", Some(2)),
                input("a/.S/HW3", "netflix", Some(3)),
            ],
            vec![app("org.xbmc.kodi", "Kodi")],
        );
        assert_eq!(selected(&both, "Kodi").as_deref(), Some("org.xbmc.kodi"));
        assert_eq!(
            selected(&both, "Kodi (HDMI 1)").as_deref(),
            Some("a/.S/HW1")
        );
        // Without such an app on the TV, it is what the list shows under the name.
        assert_eq!(selected(&both, "Netflix").as_deref(), Some("a/.S/HW2"));
    }

    #[test]
    fn two_inputs_or_an_input_and_an_app_with_one_name() {
        let sources = sources(
            vec![
                input("a/.S/HW1", "Console", Some(1)),
                input("a/.S/HW2", "console", Some(2)),
                input("a/.S/HW3", "Kodi", Some(3)),
                input("a/.S/HW4", "AV", None),
                input("a/.S/HW5", "AV", None),
                input("a/.S/HW6", "Plex", None),
            ],
            vec![
                app("org.xbmc.kodi", "Kodi"),
                app("com.plexapp.android", "Plex"),
            ],
        );
        assert_eq!(
            sources.source_list(),
            [
                "Console (HDMI 1)",
                "console (HDMI 2)",
                "Kodi (HDMI 3)",
                "AV",
                "AV (2)",
                "Plex",
                "Kodi (org.xbmc.kodi)",
                "Plex (com.plexapp.android)",
            ]
        );
        assert_eq!(sources.input_name("a/.S/HW5"), Some("AV (2)"));
        assert_eq!(sources.input_name("a/.S/HW7"), None);
        assert_eq!(
            sources.app_name("org.xbmc.kodi"),
            Some("Kodi (org.xbmc.kodi)")
        );
        assert_eq!(sources.app_name("a/.S/HW5"), None);
    }

    /// A name of the list is what the user sees: it comes before the port.
    #[test]
    fn an_input_named_as_another_port_is_selected_by_that_name() {
        let swapped = sources(
            vec![
                input("a/.S/HW1", "HDMI 2", Some(1)),
                input("a/.S/HW2", "Console", Some(2)),
            ],
            vec![app("com.example.a", "A")],
        );
        assert_eq!(swapped.source_list(), ["HDMI 2", "Console", "A"]);
        assert_eq!(selected(&swapped, "HDMI 2").as_deref(), Some("a/.S/HW1"));
        assert_eq!(selected(&swapped, "HDMI 1").as_deref(), Some("a/.S/HW1"));
        assert_eq!(selected(&swapped, "Console").as_deref(), Some("a/.S/HW2"));

        // Where the input at port 2 has that name as well, the name is the port's.
        let both = sources(
            vec![
                input("a/.S/HW1", "HDMI 2", Some(1)),
                input("a/.S/HW2", "hdmi 2", Some(2)),
            ],
            vec![app("com.example.a", "HDMI 2")],
        );
        assert_eq!(
            both.source_list(),
            ["HDMI 2 (HDMI 1)", "hdmi 2", "HDMI 2 (com.example.a)"]
        );
        assert_eq!(selected(&both, "HDMI 2").as_deref(), Some("a/.S/HW2"));
    }

    #[test]
    fn a_name_that_looks_like_one_with_an_addition_stays() {
        let sources = sources(
            Vec::new(),
            vec![
                app("com.example.a", "TV"),
                app("com.example.b", "TV"),
                app("com.example.c", "TV (com.example.a)"),
                app("com.example.d", "TV (2)"),
            ],
        );
        assert_eq!(sources.app_name("com.example.a"), Some("TV (3)"));
        assert_eq!(
            sources.app_name("com.example.b"),
            Some("TV (com.example.b)")
        );
        assert_eq!(
            sources.app_name("com.example.c"),
            Some("TV (com.example.a)")
        );
        assert_eq!(sources.app_name("com.example.d"), Some("TV (2)"));
    }

    #[test]
    fn a_name_is_at_most_100_characters_with_its_addition() {
        let long = "é".repeat(120);
        let package = format!("com.example.{}", "p".repeat(120));
        let sources = sources(
            vec![input("a/.S/HW1", &long, Some(1))],
            vec![app("com.example.a", &long), app(&package, &long)],
        );
        let list = sources.source_list();
        assert_eq!(list[0], format!("{} (HDMI 1)", "é".repeat(91)));
        assert_eq!(list[1], format!("{} (com.example.a)", "é".repeat(84)));
        // No room for this package.
        assert_eq!(list[2], format!("{} (2)", "é".repeat(96)));
        // An app without a name has its package for one.
        let unnamed = self::sources(Vec::new(), vec![app(&package, "")]);
        assert_eq!(unnamed.source_list(), [package[..100].to_owned()]);
        assert_eq!(selected(&unnamed, &package), Some(package));
    }

    // The three cases of the apps.

    /// Spec "The helper cannot run", and before the first list. The built-in names stay: they are
    /// what their links are found by.
    #[test]
    fn before_adbs_list_the_built_in_apps_follow_the_inputs() {
        let built_in = Apps::built_in();
        let sources = sources(
            vec![
                input("a/.S/HW1", "Apple TV", Some(1)),
                input("a/.S/HW2", "netflix", None),
            ],
            Vec::new(),
        );
        let list = sources.source_list();
        assert_eq!(list[..2], ["Apple TV (HDMI 1)", "netflix (2)"]);
        assert_eq!(list[2..], built_in.source_list());
        assert_eq!(select(&sources, "Apple TV"), None, "the built-in app");
        assert_eq!(select(&sources, "Kodi"), None);
        assert_eq!(selected(&sources, "HDMI 1").as_deref(), Some("a/.S/HW1"));
        assert_eq!(sources.app_name("com.netflix.ninja"), None);
        // Nothing was read yet.
        assert_eq!(
            Sources::new(&Lists::default(), None, &built_in).source_list(),
            built_in.source_list()
        );
    }

    /// Spec "A SHIELD paired for its apps keeps the SHIELD's list".
    #[test]
    fn a_shield_paired_for_its_apps_has_only_its_inputs_from_adb() {
        let built_in = Apps::built_in();
        // Apps kept from before the pairing are not used.
        let lists = lists(
            vec![input("a/.S/HW1", "Kodi", Some(1))],
            vec![app("com.example.old", "Old")],
        );
        let shield = InstalledApps::of_names([
            ("org.xbmc.kodi".to_owned(), "Kodi".to_owned()),
            ("org.xbmc.kodi.beta".to_owned(), "Kodi".to_owned()),
        ]);
        let sources = Sources::new(&lists, Some(&shield), &built_in);
        assert_eq!(
            sources.source_list(),
            ["Kodi (HDMI 1)", "Kodi", "Kodi (org.xbmc.kodi.beta)"]
        );
        for source in ["Kodi", "org.xbmc.kodi", "Old", "com.example.old"] {
            assert_eq!(select(&sources, source), None, "{source}");
        }
        assert_eq!(sources.app_name("org.xbmc.kodi"), None);
        assert_eq!(selected(&sources, "hdmi 1").as_deref(), Some("a/.S/HW1"));
        // Before the SHIELD's list was read.
        let sources = Sources::new(&lists, Some(&InstalledApps::default()), &built_in);
        assert_eq!(sources.source_list()[1..], built_in.source_list()[..]);
        assert_eq!(selected(&sources, "com.example.old"), None);
    }

    // The selection.

    /// Design D6, and the specs "A button from before ADB", "Another connector with a key",
    /// "An input without a key".
    #[test]
    fn an_input_is_shown_or_its_key_is_pressed() {
        let sources = sources(
            vec![
                input("a/.S/HW1", "Console", Some(1)),
                input("a/.S/HW4", "Receiver", Some(4)),
                input("a/.S/HW5", "Box", Some(5)),
                input("a/.S/HW6", "Component", None),
                input("a/.S/HW7", "Composite 1", None),
                input("a/.S/HW8", "VGA 1", Some(6)),
            ],
            vec![app("com.example.a", "A")],
        );
        for (source, id, port, key) in [
            (
                "Console",
                "a/.S/HW1",
                Some(1),
                Some("KEYCODE_TV_INPUT_HDMI_1"),
            ),
            (
                "CONSOLE",
                "a/.S/HW1",
                Some(1),
                Some("KEYCODE_TV_INPUT_HDMI_1"),
            ),
            (
                "HDMI 1",
                "a/.S/HW1",
                Some(1),
                Some("KEYCODE_TV_INPUT_HDMI_1"),
            ),
            (
                "hdmi 4",
                "a/.S/HW4",
                Some(4),
                Some("KEYCODE_TV_INPUT_HDMI_4"),
            ),
            ("HDMI 5", "a/.S/HW5", Some(5), None),
            ("Component", "a/.S/HW6", None, None),
            // Without an HDMI port: the key the name has without ADB. At a port only that of it.
            (
                "composite 1",
                "a/.S/HW7",
                None,
                Some("KEYCODE_TV_INPUT_COMPOSITE_1"),
            ),
            ("VGA 1", "a/.S/HW8", Some(6), None),
        ] {
            let command = select(&sources, source).expect("found");
            assert_eq!(
                command,
                AdbCommand::ShowInput {
                    id: id.to_owned(),
                    port,
                    fallback: key.map(|key| key.parse().expect("a key")),
                },
                "{source}"
            );
            assert_eq!(command.fallback().is_some(), key.is_some(), "{source}");
        }
        // As without ADB: a port without an input, other inputs, other forms, links.
        for source in [
            "HDMI 2",
            "HDMI 01",
            "HDMI +1",
            "HDMI1",
            "HDMI",
            "HDMI 256",
            "Component 1",
            "Satellite",
            "a/.S/HW1",
            "https://www.youtube.com",
            "",
        ] {
            assert_eq!(select(&sources, source), None, "{source}");
        }
    }

    /// Design D6, and the specs "ADB not connected", "A built-in app that is not installed".
    #[test]
    fn an_app_is_opened_by_its_activity_or_as_without_adb() {
        let sources = sources(
            Vec::new(),
            vec![
                app("org.xbmc.kodi", "Kodi"),
                app("com.netflix.ninja", "Netflix"),
                // A name that is another app's package.
                app("com.example.tricky", "com.netflix.ninja"),
            ],
        );
        for (source, package, fallback) in [
            ("kodi", "org.xbmc.kodi", "org.xbmc.kodi"),
            ("org.xbmc.kodi", "org.xbmc.kodi", "org.xbmc.kodi"),
            ("Netflix", "com.netflix.ninja", "netflix://"),
            (
                "com.netflix.ninja",
                "com.example.tricky",
                "com.example.tricky",
            ),
        ] {
            let command = select(&sources, source).expect("found");
            assert_eq!(
                command.fallback(),
                Some(Command::LaunchApp(fallback.to_owned())),
                "{source}"
            );
            assert_eq!(
                command,
                AdbCommand::OpenApp {
                    package: package.to_owned(),
                    activity: Some(format!("{package}.Main")),
                    fallback: fallback.to_owned(),
                },
                "{source}"
            );
        }
        assert_eq!(select(&sources, "HBO Max"), None);
        assert_eq!(
            select(&sources, "ORG.XBMC.KODI"),
            None,
            "a package as it is"
        );
    }

    /// Names that are alike with and without an addition, and any others.
    fn any_name() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => prop::sample::select(vec![
                "", " ", "TV", "tv", "TV (2)", "TV (3)", "TV (HDMI 1)", "TV (com.example.a)",
                "HDMI 1", "hdmi 1", "HDMI 2", "HDMI 2 (2)", "HDMI 1 (HDMI 2)", "Kodi",
            ])
            .prop_map(str::to_owned),
            1 => (prop::sample::select(vec!["x", "É", "İ", "ΑΣ "]), 1_usize..160)
                .prop_map(|(text, times)| text.repeat(times)),
            1 => ".{0,20}",
        ]
    }

    proptest! {
        /// Spec "Each name of the source list with ADB is unique", and each name selects its own
        /// entry, whatever the TV and the user call things.
        #[test]
        fn every_name_is_unique_within_its_bound_and_selects_its_own_entry(
            inputs in prop::collection::vec((any_name(), prop::option::of(0_u8..4)), 0..8),
            apps in prop::collection::vec(any_name(), 0..8),
            long_packages in any::<bool>(),
            shield in prop::option::of(prop::collection::vec("(Kodi|TV|HDMI 1|TV \\(2\\))", 0..4)),
        ) {
            let inputs: Vec<Input> = inputs
                .iter()
                .enumerate()
                .filter_map(|(n, (name, port))| Input::new(&format!("a/.S/HW{n}"), name, *port))
                .collect();
            let tail = if long_packages { "p".repeat(100) } else { String::new() };
            let apps = apps
                .iter()
                .zip('a'..)
                .map(|(name, n)| app(&format!("com.example.{n}{tail}"), name))
                .collect();
            let shield = shield.map(|names| {
                InstalledApps::of_names(
                    names.into_iter().enumerate().map(|(n, name)| (format!("s{n}"), name)),
                )
            });
            let lists = lists(inputs, apps);
            let sources = Sources::new(&lists, shield.as_ref(), &Apps::built_in());
            let list = sources.source_list();
            let unique: HashSet<String> = list.iter().map(|name| name.to_lowercase()).collect();
            prop_assert_eq!(unique.len(), list.len(), "{:?}", list);
            for name in &list {
                prop_assert!(name.chars().count() <= MAX_NAME_CHARS, "{}", name);
                prop_assert!(!name.trim().is_empty());
            }
            for input in &lists.inputs {
                let name = sources.input_name(&input.id).expect("in the list");
                prop_assert_eq!(selected(&sources, name), Some(input.id.clone()));
            }
            if shield.is_none() {
                for app in lists.apps.apps() {
                    let name = sources.app_name(&app.package).expect("in the list");
                    prop_assert_eq!(selected(&sources, name), Some(app.package.clone()));
                }
            }
        }
    }
}
