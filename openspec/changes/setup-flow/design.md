# Design

## Context

See `proposal.md` for the motivation. The behaviour is in the spec deltas of this change and in
the living specs `driver-setup`, `device-pairing`, `device-discovery`, `device-configuration`,
`driver-runtime` and `connection-lifecycle`; this document says how the driver builds it.

Inputs:

- The migration plan (`docs/specs/rust-migration/PLAN.md`): M4's row; §8a Q5 (the SDK's standard
  flow, extra screens only where required), Q6 (the pairing may be part of the backup), Q14 (a
  distinct client name for the preview); the review decision that every text for a user comes
  from catalogs in ICU MessageFormat in every language of the Remote, with the SDK's catalog
  support (SDK ADR 0009); D-DS-15 unblocked, its delta carried here.
- The baseline's dispositions D-DS-1 … D-DS-16, D-DP-1 … D-DP-7, D-DD-1 … D-DD-4 and its
  traceability (`openspec/changes/archive/2026-12-16-baseline-python-driver/`).
- The open changes this one builds on: `device-store` (M3b, implemented), `device-connection`
  (M3a, implemented), `sdk-update` (implemented), `remote-entity` (M3d, planned: the long-press
  duration as an expert option per TV, D15 there, whose field and texts are M4's) and
  `media-player` (M3c, planned in parallel: its per-device options, if any).
- The SDK at `3dea021` (integration-rust-sdk `main`, 2026-12-17). Everything M4 uses is already in
  `54b7799`, the pin of `rust` at `9570f06`; the commit between them (#177) touches only the
  remote entity. M4 does not move the pin.

### Current State Analysis

**The Python driver** (`main` at `7a498bb`) that M4 replaces:

| What | Where | What it does |
|---|---|---|
| Setup steps as module globals | `src/setup_flow.py:33-53` | `SetupSteps` and nine globals carry one setup at a time |
| Setup texts | `src/setup_flow.py:55-82`, `:170-252`, `:408-436`, `:494-509`, `:635-692` | Literals in English, German and partly French, `TODO #9` at each (D-DS-6) |
| Waits of one second | `src/setup_flow.py:150`, `:283`, `:575`, `:610` | Workaround for the web configurator (D-DS-7) |
| Reconfiguration menu | `src/setup_flow.py:152-252` | Dropdown of configured TVs labelled `! name (id) manufacturer model` for `auth_error` (`:161`); actions add, configure, remove, reset; no "pair again", no backup |
| First setup deletes everything | `src/setup_flow.py:259`, reset `:330`; `src/config.py:218-236` | `config.devices.clear()` removes every TV and every `*.pem` before anything is asked (D-DS-2, D-DP-5) |
| Address or search on one page | `src/setup_flow.py:56-82`, `:339-405` | An empty address searches; a set one is probed with `init(20)` (`:368`) |
| Search | `src/discover.py:17-73` | zeroconf for 10 s (`:17`), `_androidtvremote2._tcp.local.` (`:63`), the first address (`:52-53`), an `OSError` is an empty result (`:71`); duplicates not removed (D-DD-2) |
| Configured TV in the result | `src/setup_flow.py:373`, `:393-394`; `src/config.py:144` | Matched by name or address (D-DS-3); a TV with `auth_error` is offered again (D-DS-14) |
| Nothing found | `src/setup_flow.py:403-405` | The setup ends with `NOT_FOUND` (D-DS-13) |
| Choice page with all options | `src/setup_flow.py:407-436` | The options in every setup, labelled "Preview feature" (D-DS-12) |
| Pairing | `src/setup_flow.py:439-510`, `:513-577` | `init(20)` (`:485`), `start_pairing` (`:491`), a code field prefilled `000000` (`:503`, D-DP-6), `finish_pairing` (`:530`); the shared default PEM files, renamed after the pairing (`src/config.py:173-187`, `:348-380`, D-DP-1); a failed connection after pairing loses the pairing (D-DP-7) |
| Error mapping | `src/setup_flow.py:623-632` | `AUTH_ERROR` → authorization, `TIMEOUT` → timeout, else connection refused; a wrong code shows as "connection refused" (D-DP-3) |
| Reconfigure | `src/setup_flow.py:290-327`, `:580-620` | Options of one TV, stored without pairing |
| Client name | `src/tv.py:206` | `UC_CLIENT_NAME`, else the host name without domain |
| Introduction | `driver.json:17-43` | Title and a note in English, German, French; no checkbox of the advanced setup |

**The Rust driver** (`rust` at `9570f06`):

| What | Where | State |
|---|---|---|
| Start | `crates/intg-androidtv/src/main.rs:29-46` | Opens the store, binds the integration **without a setup flow** (`:39`), starts the device tasks |
| Store for the flow | `src/store/mod.rs:157` `TvStore::devices()` | The SDK's `DeviceStore<Tv>` for `DeviceSetupFlow::new` |
| Merge | `src/store/record.rs:325` `Tv::merge` | M3b D10: address and device info from the store unless the setup changed them; the mark the setup's after a new pairing; name, options, identity the setup's |
| Identifier matching | `src/store/record.rs:367-386` | `DeviceConfig::matches` ignores case and `:`/`-` |
| Options | `src/store/record.rs:76-117` | Google Cast media info, Google Cast volume, volume step 1–50 (default 10), internet metadata, voice; all off |
| Identity in the record | `src/store/record.rs:34-74`, `:289` | `StoredIdentity::new(cert_pem, key_pem)`; `set_identity` |
| Reason a TV needs the user | `src/store/checks.rs:26` `Tv::attention` | `NotPaired` (no identity) before `PairingRejected` (the mark) |
| Check of a backup | `src/store/checks.rs:105` `check_backup` | Every stored identity loads; names TV and identifier, never a value |
| Device task | `src/device/registry.rs:51`, `src/device/machine.rs:728`, `:851` | Follows the store's changes; a changed identity makes the next attempt at once (M3a D3); the mark is set only while the stored identity is the one used (`src/store/mod.rs:203`) |
| Identify and search | `src/device/network.rs:193`, `:208` | TLS to the pairing port within 10 s (`IDENTIFY_LIMIT`, `:30`); mDNS for 10 s (`SEARCH_TIME`, `:33`), addresses only, no names |
| Pairing | `crates/androidtv-remote/src/pairing.rs:79`, `:125`, `:138` | `Pairing::start(host, port, identity, client_name, timeout)`; `check_code`; `finish(code)` again after `InvalidCode`; dropping it closes the connection |
| Identity | `crates/androidtv-remote/src/identity.rs:76` | `Identity::generate(client_name)`, RSA 2048, seconds on a small CPU; the name must be ASCII (a DNS name in the SAN) |
| Session | `crates/androidtv-remote/src/session.rs:162` | `Session::connect` with `Options { timeout: 10 s }` (`core/session.rs:32`); manufacturer, model and the supported features (voice) in `SessionInfo` |
| Simulated TV | `crates/fake-tv/src/simulated.rs:115-122` | Serves the remote service; its pairing port presents the certificate and closes on a pairing request: it **never pairs** |
| Catalogs | — | None; `driver.json` has three languages |

**The SDK** (`3dea021`), what M4 uses: `DeviceSetup` and `DeviceSetupFlow`
(`crates/ucr-integration/src/setup/devices/mod.rs`): `discover`, `pair` with `SetupUi` (`ask`,
`ask_again`, `confirm`, `wait_for`, `text`, `format`), `settings_form` and `apply_settings` with
`SettingsContext::expert`, `menu_actions` and `action` (`MenuAction::for_device`), `attention`,
`check_restore`, `merge`; `with_texts`, `with_log_level`, `advanced_field`. The library's catalog
(`locales/`, 15 languages, keys `setup.devices.…`, SDK ADR 0009). Discovery (`discovery/mod.rs`:
`Discovery::find`, `browse`, `MdnsService::ip_address` preferring IPv4, a test provider).
`SetupScript` (`setup/script.rs`) and the `RemoteSimulator` (`ucr-integration-testing`).

## Goals / Non-Goals

**Goals:**

- The setup of the driver on the SDK's standard flow, with the pairing as the only conversation,
  and nothing a page of the SDK already does done again by the driver.
- One identity per pairing in progress, never shared files; nothing configured deleted before a
  new TV is paired.
- Every text the driver adds from its catalogs, in every language the SDK's standard setup
  offers; `driver.json` in the same languages.
- Testable without a TV: a simulated TV that pairs, the SDK's `SetupScript` and simulator.

**Non-Goals:**

- New options. The options are M3b's, M3d's long-press duration and those M3c may add; M4 only
  shows them.
- A change of M3a's device task or of the store's API: M4 uses the seams they offer.
- `enable_ime` (D-DS-9, deferred), ADB, an app list editor.
- The cutover's client name and driver identifier (M8).

### Decisions taken before this change

| Decision | Source | Consequence here |
|---|---|---|
| The SDK's standard flow, extra screens only where required | Q5, D-DS-1 | D1 |
| The pairing may be in the backup; the backup text says it holds secrets | Q6; SDK #168 | D11 |
| A distinct client name while the driver identifier is distinct | Q14 | D4 |
| Texts in every language, catalogs in ICU MessageFormat, the SDK's catalog support | review of the baseline; D-DS-6 | D10 |
| Address entry, options and configure only in the advanced setup; options marked preview | D-DS-11, D-DS-12 | D3, D7 |
| A search that finds nothing searches again | D-DS-13 | D2 |
| Pair again as an own action | D-DS-14 | D8 |
| The mark of a TV that needs the user | D-DS-15 (unblocked by SDK #166) | D9 |
| A mistyped code is asked again; a refused code is an authorization error | D-DP-3 | D5 |
| A TV is stored after pairing even when its information cannot be read | D-DP-7 | D6 |
| The long-press duration is an expert option per TV, 500–3000 ms, default 800 | M3d D15 | D7 |

## Decisions

### D1 The flow: the SDK's standard flow, configured

`main.rs` builds `DeviceSetupFlow::new(TvSetup, tvs.devices().clone())` and gives it to
`IntegrationBuilder::setup`:

- **Several TVs, one per setup.** Not `single_device`; not `select_many`: each TV needs its own
  code on its own screen, and with `select_many` a failure of the second pairing discards the
  first (the SDK stores all or none). The Python driver also set up one TV per setup.
- **Address entry on** (the default): the advanced setup offers search, address and restore.
- **No `choice_field`, no pre-search page** (`search_form` returns `None`): the search needs no
  input, and the options are on the settings page (D7), which the SDK shows after the pairing.
- **`with_log_level`** with the driver's targets (`LogHandle::with_driver_targets`), as
  `driver-runtime` "The log level can be changed in the advanced setup" requires.
- **`with_texts`** with the driver's catalog (D10).
- **One own menu action**, `pair_again`, for a device (D8). No advanced action.
- **No setup timeout** of the driver: the Remote's UI ends a page after 3 minutes and a setup after
  5 (D-DS-8), and the SDK's `UC_SETUP_TIMEOUT` stays available.
- The **introduction** in `driver.json` gets the checkbox `uc.expert` (the SDK's
  `advanced_field`); without it there is no advanced setup at all.

**Pages and who builds them.** Every page is the SDK's except the three of the pairing
conversation, which the SDK leaves to the driver (a "conversation", `SetupUi`):

| Page | Built by | Why the driver has it |
|---|---|---|
| "Connecting to the TV" (`wait_for`) | driver | Starting a pairing takes up to 20 s plus 10 s per step; the user needs to see that the TV is being asked, and can abort |
| "Enter the code shown on the TV" (`ask`, `ask_again`) | driver | The code the TV shows; only the driver can ask for it |
| "Reading the TV" (`wait_for`) | driver | The one connection after pairing that learns manufacturer, model and voice support (D6), up to 10 s |
| The settings page `settings` | driver form, SDK page | The options (D7), only in the advanced setup |

*Alternatives:* an own setup flow, as the Python driver had. Rejected by Q5. A pre-search page
with the options (as the Python choice page). Rejected: the options are per TV and the SDK shows
the settings page after the pairing, also for "configure".

### D2 The search: mDNS, then the certificate of each TV

`TvSetup::discover` on the normal path:

1. **Generate the identity of this setup** in `spawn_blocking` (D4), at the same time as the
   search, so the seconds of an RSA key on the Remote are hidden behind it.
2. **Search** with the SDK's `Discovery::find` for `_androidtvremote2._tcp` for 10 s
   (`device-discovery`; D-DD-1: the SDK's `find` has no early end, and with `browse` the driver
   cannot know that every TV has answered). One entry per instance name; the address is
   `MdnsService::ip_address`, IPv4 first (D-DD-3 confirmed); an entry without an address is left
   out. A failed search is an empty result, logged (`device-discovery`).
3. **Identify** every TV found: TLS to the pairing port with the setup's identity, read the
   certificate, close (the same as M3a's `identify`, which presents a client certificate and
   starts no pairing). At most 8 at a time, 10 s each. The candidate's id is the certificate's
   identifier (`DeviceCertificate::device_id`, the MAC without separators), its label
   `{name} [{address}]` from the catalog with the mDNS instance name, and what `pair` gets is
   the address, the certificate's name and identifier and the identity.
4. Return the candidates. The SDK leaves out configured TVs when a TV is added (by
   `DeviceConfig::matches`, so case and separators do not matter), shows "No new device found"
   when only configured TVs are left, and the choice page otherwise, also for one TV.
5. When TVs were announced but **none could be identified**, return `InvalidInput` with a message
   that names them ("`Living room` was found but did not answer. Close an open pairing dialog on
   the TV or restart it, and select Next to search again."): the SDK shows it on its "No device
   found" page and searches again on Next. When nothing was announced, return no candidate: the
   SDK's page with the driver's wording of `setup.devices.not_found.note` (D10).

Why the certificate: D-DS-3 asks how a found TV's identifier is learned before pairing. Name and
address are what #109 showed unreliable; whether a value of the announcement's TXT record equals
the address in the certificate is not verified on any device, and the certificate is what
`device-pairing` defines the identifier by. The read is the one M3a already makes.

*Alternatives:* offer TVs by address and learn the identifier only in `pair`. Rejected: the SDK
could not hide configured TVs, and a configured TV would be refused only after the user picked
it. Identify only the chosen TV. Rejected for the same reason.

### D3 The address path (advanced setup)

`discover` with `Search::address()`: the identity as in D2, then identify at the address within
**20 s** (`device-discovery` "A TV can be added by its address", parity with the Python
`init(20)`). No TV answering, or an address that cannot be resolved, is `InvalidInput` with a
message: the SDK shows the address page again with it, and nothing changes (spec delta). One
candidate; the SDK pairs it without a choice page. A configured TV at the address is named by
the SDK ("This device is configured already as …").

### D4 The identity and the client name (Q14)

- **One identity per pairing in progress** (D-DP-1): generated in memory for the setup
  (`Identity::generate`), used to identify and to pair, and stored only as part of the TV the
  setup returns (`StoredIdentity::new(certificate_pem, key_pem)`). Nothing is written to a file
  by the setup; an aborted setup drops it. "Pair again" generates a new one (D8).
- **The client name** is `UC_CLIENT_NAME` when it is set and not empty, else the host name read
  from `/proc/sys/kernel/hostname` without its domain, else `Unfolded Circle Remote` where the
  file does not exist (development on another system). No dependency is needed for it.
- **The preview suffix** (Q14): while the driver is a preview, the host name is followed by
  ` (Preview)` (spec delta), so a TV keeps the pairing of the Python driver (#39: a second
  pairing under the same name invalidates the first). A constant of the setup module; M8 removes
  it with the switch of the driver identifier, so that the identities imported from the Python
  driver, made under the plain host name, stay valid. `UC_CLIENT_NAME` is used unchanged: it is
  set by a developer, who chooses the name.
- A client name that is not ASCII cannot be a DNS name in the certificate: the identity cannot
  be generated, the setup ends with "other" and a message that names `UC_CLIENT_NAME`, and the
  log says why. The host name of a Remote is ASCII.

*Alternatives for the suffix:* derive it from the driver identifier (`androidtv_rs`). Rejected:
`driver-runtime` forbids depending on the identifier. A build-time variable of the packaging.
Rejected: every build of `rust` is a preview until M8, and a variable that a local build misses
would pair a developer's TV under the Python driver's name.

### D5 The pairing conversation

`TvSetup::pair(ui, found)`:

1. `ui.wait_for(connecting, Pairing::start(address, PAIRING_PORT, identity, client_name, 20 s))`.
   The TV shows the code. Errors: `Timeout` → `SetupError::timeout` ("The TV did not answer. Make
   sure it is on and no old pairing dialog is open."); a connection error or `ConnectionClosed` →
   `connection_refused`; `PairingRejected` → `authorization`; anything else → `other`.
2. **The code page**: a note "Enter the code shown on {name}." and a text field `pin`, empty
   (D-DP-6), with the pattern `^[0-9A-Fa-f]{6}$`, so the Remote refuses what is not a code. A
   text field, not a number: the code is hexadecimal.
3. `pairing.finish(code)`:
   - `InvalidCode` (form or check characters; nothing was sent, the TV still shows the code) →
     `ui.ask_again("This is not the code shown on {name}. Check it and enter it again.")`; at
     most 10 codes, then `authorization` ("Too many wrong codes."). The Remote keeps what the
     user typed.
   - `PairingRejected` → `authorization` ("The TV refused the code."), nothing stored (D-DP-3).
   - `ConnectionClosed` → `connection_refused` ("The pairing was cancelled on the TV.").
   - `Timeout` → `timeout`.
   - Ok → the TV's certificate; its identifier must be the candidate's: another one (a different
     TV took the address meanwhile) → `other` ("Another TV answered at this address. Search
     again."), nothing stored.
4. Dropping `pair` at an abort drops the `Pairing`, which closes the connection
   (`device-pairing` "An aborted setup leaves nothing behind"); the SDK drops the call.

The code is never logged; the log has the TV's name and identifier and the step.

*Alternative:* start a new pairing after a refused code instead of ending the setup. Rejected for
now: the check characters catch a mistyped code before it is sent (1 in 256 passes), D-DP-3
decided the error, and a new pairing needs a new dialog on the TV.

### D6 After the pairing: the TV that is stored

1. `ui.wait_for(reading, Session::connect(address, REMOTE_PORT, new identity, Options { ime:
   false, voice: true, timeout: 10 s }))`, then the session is dropped. It gives manufacturer,
   model and whether the TV supports voice (`device-pairing` "What the TV supports is determined
   after pairing"). A failure is logged and the TV is stored without them (D-DP-7); M3b's
   `complete_device_info` fills them in at the next connection.
2. **The TV**: a TV with this identifier that is configured already (a reset, a first setup that
   finds it again, the address path of a reset) starts from its stored record, so its name and
   options are kept unless the settings page changes them (`driver-setup` "Options a setup does
   not show keep their value"); otherwise `Tv::new(id)` with the certificate's name and the
   default options. Then the address, the new identity, manufacturer and model, the mark removed,
   and voice off if the TV reported that it does not support it.
3. The SDK shows the settings page in the advanced setup (D7) and stores the TV; a stored one
   through `merge` = M3b's `Tv::merge`.

### D7 The settings page

`SETTINGS_PAGES` is the default, one page `settings`. `settings_form` returns a form only when
`SettingsContext::expert()` (D-DS-12), for a new TV after the pairing and for "configure"; so
`configure` is offered only in the advanced setup, as the spec states. The fields, in this order,
each label from the catalog:

| Field id | Kind | Default for a new TV | Range / note |
|---|---|---|---|
| `cast_media_info` | checkbox | off | "Preview:" before the label |
| `cast_volume` | checkbox | off | "Preview:" |
| `volume_step` | number | 10 | 1–50, whole; label says it applies to Google Cast volume |
| `internet_metadata` | checkbox | off | "Preview:" |
| `voice` | checkbox | off | "Preview:"; left out for a TV that reported no voice support |
| `long_press_ms` | number | 800 | 500–3000, whole; not a preview (M3d D15); only when M3d's record member exists |
| M3c's options | — | M3c's | if M3c adds any: M3c names each with its default and whether it is expert |

`apply_settings` parses the values with `InputValues::parse`; a value outside its range is
`InvalidInput` naming the field ("The volume step is a whole number from 1 to 50."), so the SDK
shows the page again and stores nothing (`driver-setup` "Options are off unless the user enables
them"). The Remote's own `min`/`max` on the number field refuse most of it before.

**As implemented (part 1).** M3b's record has no member `long_press_ms` yet (M3d is not
implemented): M3d's implementation adds the field to this page, after `voice`, with the keys
`settings.long_press` and `settings.long_press_range` that the catalogs already have (task 4.2).
The page opens with a note, `settings.preview`, that says what the "Preview:" before a label
means; each label of a preview option carries the word in its own text, so that every language
places it as it needs. Whether a TV supports voice is not stored: the setup keeps what the
reading after a pairing reported while the driver runs, so the page leaves `voice` out for a TV
paired or paired again since the start; after a restart the option is offered again, and M3b's
`complete_device_info` turns it off at the next connection of a TV without voice.

*Alternatives:* a second page for the long-press duration. Rejected: one page per TV is what the
user expects, and the SDK shows each page as its own step.

### D8 Pair again

`menu_actions` returns `MenuAction::for_device("pair_again", text)`; the SDK asks for the TV on
its device page (skipped with one TV) and preselects the first marked TV (D9). `action`:

1. Generate a new identity (`wait_for`, "Preparing the pairing").
2. Pairing at the stored address as in D5. When that address does not answer (connect error or
   timeout), search the network as in D2 for 10 s and identify the TVs found until one has the
   TV's identifier; pair at its address. Not found → `timeout` ("The TV was not found. Make sure
   it is on and in the same network."). Spec delta "Pairing again finds a TV at a new address".
3. D6's reading; then the stored TV with the new identity, the address where it was paired, the
   mark removed, everything else kept. No settings page (an action has none); the SDK stores it
   through `merge`.

The device task sees a changed identity and connects at once (M3a D3); the identifier and the
entities are unchanged (`device-pairing` "A TV that rejects the pairing can be paired again").

### D9 The mark of a TV that needs the user (D-DS-15)

`attention(tv)` maps `Tv::attention()`: `PairingRejected` → the catalog's
`attention.pair_again` ("pair again: the TV rejected the pairing"), `NotPaired` →
`attention.not_paired` ("not paired"). The SDK lists the TV as `! <name> (<id>): <reason>` on the
device page of every action, in each language of the reason, and preselects the first marked TV
for "pair again". It reads the stored record and is called while the page is built (no I/O).

The Python label also had manufacturer and model (`src/setup_flow.py:162`); the SDK's label is
name and identifier, which tell TVs apart (`driver-setup` "Configured TVs are listed so that they
can be told apart"). Manufacturer and model are not added: the SDK has no place for them, and they
are not needed to choose.

### D10 Texts and catalogs

- **Where.** `crates/intg-androidtv/locales/<language>.json`, one document per language named by
  the Remote's code, ICU MessageFormat values, nested keys; English (`en_US`) is the source
  (SDK ADR 0009). The form SimpleLocalize exchanges.
- **Built in.** `build.rs` writes the list of every document of the directory into the build, as
  the SDK does for its own (`include!` of a generated `locales.rs`), so a language is added with
  a file and no code change (`driver-runtime` "Texts are kept in catalogs for a translation
  service"). Read once at the start with `Catalog::builder()`; a unit test reads every document,
  so a broken one fails CI, not a Remote.
- **Languages: every language of the SDK's standard setup, from M4 on.** At `3dea021` these are
  the 15 of `crates/ucr-integration/locales/`: `da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`,
  `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`. M4
  ships a catalog for each, with every key (`driver-runtime`, `driver-setup`, MODIFIED in this
  change). The English texts start from the Python texts, reworded where the flow changes; the
  German and French Python texts are the starting point of those two (the wrong French label,
  `src/setup_flow.py:251`, corrected). Every text of every other language is translated as part
  of M4's implementation: an initial translation, marked for review in the translation service
  once the catalogs are registered there (maintainer point 2). English is the fallback only for
  a text of a language the Remote or the SDK adds after a release, until the next release.
- **The SDK's texts** are kept, except two notes the driver words for Android TVs, in all 15
  languages (`with_texts` replaces a library text only in the languages of the driver's
  catalog, so a language without it would show the library's generic note):
  `setup.devices.not_found.note` (turn the TV on, same network, the Android TV Remote Service)
  and `setup.devices.address.note` (the IP address or host name of the TV).
- **Keys of the driver** (English shown in the catalog, not here): `search.label` (`{name} [{address}]`), `search.no_answer`
  (plural over the TVs that did not answer, with their names); `address.no_answer`,
  `address.invalid`; `pair.connecting.title`, `pair.connecting.message`, `pair.code.title`,
  `pair.code.note`, `pair.code.label`, `pair.code.wrong`, `pair.code.too_many`,
  `pair.reading.title`, `pair.reading.message`, `pair.preparing.title`; `error.timeout`,
  `error.unreachable`, `error.refused`, `error.cancelled`, `error.other_tv`, `error.not_found`,
  `error.client_name`; `menu.pair_again`; `attention.pair_again`, `attention.not_paired`;
  `restore.identity`; `settings.title`, `settings.preview`, `settings.cast_media_info`,
  `settings.cast_volume`, `settings.volume_step`, `settings.volume_step_range`,
  `settings.internet_metadata`, `settings.voice`, `settings.long_press`,
  `settings.long_press_range`. Entity names the driver adds get their keys from the change that
  adds the entity (`entity.remote` M3d, `entity.voice` M5); the catalog is theirs to extend.
- **`driver.json`** is the driver's own file (decided by the maintainers, 2026-12-17). M4 writes
  its texts there directly: the description, the title and note of the introduction and the
  label of `uc.expert`, in the languages M4 ships. `DriverMetadata` keeps reading `driver.json`
  as today. Nothing checks how many languages a text has.

### D11 Backup and restore

- **Backup** is the SDK's page: the `DeviceStore`'s list as JSON, which is M3b's stored form with
  the identities (Q6), with the SDK's note that it holds credentials (#168). Nothing of it is
  logged by the driver.
- **Restore** is the SDK's page and checks (a list, identifiers not empty and not twice); then
  `check_restore(tvs)` calls M3b's `check_backup`; `BackupRefused` → `InvalidInput` with
  `restore.identity` ("The pairing of {name} ({id}) in the backup cannot be read. Nothing was
  restored."), never a value of the backup; the SDK shows the page again with the text. The
  record reads a value out of range as its default and keeps unknown members (M3b D3), so a
  backup of another version restores.
- After a restore the store's changes reach the device tasks: removed TVs end, new TVs start, a
  TV without an identity is not connected and is marked "not paired" by `attention`.
- Restoring a backup on another Remote gives that Remote the same identities; both Remotes then
  present the same client to the TV. This is the user's choice; the docs say a backup is for the
  same household's Remote, and the backup note says to keep it private.

### D12 A setup while the device tasks run

The setup never talks to a device task; it changes the store, and the registry follows the
store's changes (M3a D12):

- **During the setup** the configured TVs stay connected: the SDK replaces them only in its last
  step. A search and an identification use their own connections to the pairing port; the
  device tasks use the remote service.
- **Pairing a configured TV** (pair again, or a reset that pairs it again) makes a new pairing
  under the same client name, which the TV may take as replacing the old one (#39). The running
  connection can then end and the old identity be rejected: M3a marks the TV, its entities become
  unavailable. When the setup stores the new identity, `Tv::merge` takes the setup's mark (none),
  the task gets `Updated` with another identity and connects at once; a late rejection of the old
  identity does not mark it again (`mark_needs_pairing` applies only while the stored identity is
  the one used).
- **An added TV** is an `Added` change: the registry starts its task; it connects when a Remote
  uses its entities (`connection-lifecycle`).
- **Configure** stores changed options: `Changed::entities` reaches the task's hooks without a
  restart (M3b D11; `driver-setup` "Configuring a TV changes its options without pairing again").
- **Remove** is a `Removed` change: the task ends, its connection closes, the device and the
  entities are removed, and M3b deletes Python files no TV uses any more.
- **Reset and first setup** are one `replace` at the end: TVs not set up again are removed as
  above.

No hold-off of a device task while a TV is paired: M3a's task touches the pairing port only to
verify a rejected identity (M3a D5), which for a TV that is being paired again happens only if a
Remote wakes up meanwhile. Whether a second connection to the pairing port closes the TV's
pairing dialog is a device check; if it does, a follow-up gives the registry a hold.

### D13 Where the code goes

- `crates/intg-androidtv/src/setup/mod.rs`: `TvSetup` (the `DeviceSetup`), `flow(tvs, log, texts)`.
- `setup/search.rs`: the search and the identification (D2, D3), on a trait `PairingNetwork`
  (search with names and addresses, identify, start a pairing, read the device information), so
  that tests run against the simulated TV and the SDK's test discovery provider.
- `setup/pairing.rs`: the conversation (D5, D6, D8).
- `setup/settings.rs`: the form and its values (D7); pure.
- `setup/client_name.rs`: D4; pure but for the file read.
- `setup/texts.rs` and `build.rs`: the catalog (D10).
- `crates/fake-tv`: `SimulatedTv` learns to pair (a pairing mode that shows a code the test reads,
  accepts the right secret, refuses one on request, or closes as a dismissed dialog).

### D14 Logging

Each step names the TV by name and identifier; the SDK logs the steps with their page ids at
debug. Never logged: the code, the PEM text, a backup, the values of a page. The client name is logged once at info when a
pairing starts; an address only at debug.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Search time | 10 s (`device-discovery`) | The search ends; what was found is identified |
| Identification per TV | 10 s, at most 8 at a time | The TV is not offered; logged; D2 item 5 |
| TVs identified per search | 20 | Further ones are left out and logged (a household has far fewer) |
| Identify at an entered address | 20 s | The address page again with a message |
| Start of a pairing | 20 s to connect, 10 s per protocol step (`STEP_TIMEOUT`) | `timeout` |
| The code page | No own deadline; the Remote ends a page after 3 min (D-DS-8) | Abort: the pairing is dropped and closed |
| Codes per pairing | 10 | `authorization` ("Too many wrong codes") |
| `finish` | 10 s (`STEP_TIMEOUT`) | `timeout` |
| Reading the TV after pairing | 10 s (`CONNECT_TIMEOUT`) | Stored without the information (D-DP-7) |
| Pair again: search for a new address | 10 s + identification as above | `timeout` |
| Closing a pairing connection | the protocol crate's `CLOSE_TIMEOUT` | Dropped |
| Identity generation | No limit (CPU, a few seconds) in `spawn_blocking`; one per search (a search again after "No device found" makes another), one per address lookup and one per pair again | An abort drops the result; the thread finishes the key and exits |
| Backup and restore text | The SDK's message limit; `check_backup` loads each identity once | The SDK refuses a message over its limit |

### What the SDK does not provide

| Gap | Resolution |
|---|---|
| A place for more than name and identifier in the device page's label | Not needed (D9); no issue |
| An early end of a search when all devices answered | Not possible to know with mDNS; the full 10 s stay (D-DD-1); no issue |

Everything else M4 needs is in the SDK at `54b7799`: `attention` (#166), `check_restore` (#167),
the backup note (#168), `with_texts`, `with_log_level`, `MenuAction::for_device`,
`SetupUi::wait_for`.

### Decisions for the maintainers

1. **Decided 2026-12-17: the preview's client name** (D4) is the host name followed by
   ` (Preview)`. A user does not know what Rust is, and the preview driver is listed as
   "Android TV (Preview)" as well.
2. **Registering the driver's catalogs with the translation service** (D10), where the initial
   translations of M4 are reviewed. Not blocking: M4 ships all 15 languages either way.

### As implemented (part 1)

Part 1 implements every phase but 7 (the media-player entity of M3c) and the device checks
(8). Where the implementation differs from the decisions above, or makes a choice they leave
open:

- **D2, the identity of a search.** It is made in parallel with every search, also with a search
  again after "No device found"; a search that finds nothing drops it unused (bounds above).
- **D5, errors.** At the start of a pairing, `Unauthorized`, a TLS or I/O error and
  `ConnectionClosed` are `connection_refused` with `error.unreachable`; while the code is
  checked, a stalled write or an I/O error is `connection_refused` with `error.unreachable` as
  well. Anything the design does not name is `other` with the SDK's `setup.error.unexpected`. The
  whole start of a pairing, connection and exchange, is bounded by 20 s (`START_LIMIT`).
- **D8, pair again.** The certificate at the stored address is read first (10 s); the pairing
  starts there only if it is the TV's. An address where another TV answers leads to the search
  as an address that does not answer does, so the other TV shows no code. The search and the
  start of the pairing share the page "Connecting to the TV"; the page "Preparing the pairing"
  is shown while the identity is made (a page of `wait_for` whose work is done at once is not
  shown by the SDK).
- **D10, catalogs.** `settings.preview` is the note at the top of the settings page; each label
  of a preview option carries the word "Preview:" in its own text (D7). Besides the tests of
  task 1.4, a test makes every text of every document with values for its parameters, so that a
  parameter renamed by a translation fails CI instead of falling back to English. Nothing counts
  languages or keys. The conversation's pages have the ids `pairing`, `code`, `reading` and
  `preparing`; the code page's fields are `info` and `pin`.
- **D10, `driver.json`.** Its texts are keyed by the codes of the catalogs (`de_DE`, `pl_PL`, …),
  English by `en`; the introduction says what the advanced setup offers. The French "Action"
  label of the Python driver is gone: the menu and its label are the SDK's.
- **D13, seams.** `PairingNetwork` also makes the identity of a pairing, so that tests take
  identities generated once per test program. `search::find` returns the driver's `Identified`
  (id, label, `Found`), which `discover` turns into the SDK's `Candidate`: a `Candidate` has no
  accessors, and the tests check what the search found. `Found` has a public constructor for the
  tests of the pairing.
- **D13, tests.** The SDK exports no test discovery provider; the tests implement its
  `MdnsProvider` with a fixed list for the production search, and route documentation addresses
  to simulated TVs on the loopback interface for the setup and the device tasks. The simulated TV
  of `fake-tv` also predicts the code it will show (`next_code`, for a `SetupScript`, whose
  answers are given before the pairing), dismisses a code at once (`dismiss_next_code`), forgets
  its pairings, and accepts a paired certificate on the remote service also while it rejects
  others. The test that no code is logged runs alone in its test program: the log is captured per
  thread, and the interest of a log line is cached by the first test that meets it.
- **D4, the fallback name.** `Unfolded Circle Remote` (no host name) has no preview suffix, as
  task 2.1 says; it only occurs where `/proc/sys/kernel/hostname` does not exist.

### As implemented (part 2)

Part 2 implements phase 7 after M3c (`media-player`) was merged. No code of the driver changes:
the flow of part 1 and the hooks of M3c already meet in the registry (D12).

- **D7, M3c's options.** M3c adds no per-device option and no text (its D12 and D14): the options
  it reads are M3b's Google Cast media information and volume, which the settings page already
  shows. The page and the catalogs are unchanged.
- **D12, the tests.** `tests/setup_flow.rs` runs the driver with the test entities of the device
  tasks, as in part 1, or with M3c's media players, the shipped profiles and app tables. With the
  media players: a first setup offers the TV's media player with the profile of the model read
  after pairing, and a Remote that uses it connects the TV with the setup's pairing; a configure
  that turns on the Google Cast options redefines the entity in the running driver (`volume` and
  `seek` added); a TV that rejects its pairing is marked by its task, its media player is
  unavailable, and pair again makes it available on the same entity. Until M6b the Google Cast
  options reach the entity's definition only; the device task does not open Google Cast yet
  (M3a D8), so no connection to Google Cast is tested here.
- **Task 7.2, the archive.** Built as CI builds it, in `rust:1.99.1-alpine` on arm64 (a static
  aarch64 musl executable), and packed with `tools/package.sh`: the archive holds `bin/driver`,
  `driver.json`, `config/` with the six profiles, `apps.json` and the icon, `LICENSE`,
  `THIRD-PARTY-LICENSES.md` and `version.txt`, and no file of a pairing; its `driver.json` has
  `androidtv_rs`, `Android TV (Preview)`, the build version, and the introduction with the note and
  the checkbox `uc.expert` in every language of the catalogs. The executable of the archive,
  started in a Linux container on its own configuration directory, loads the six profiles and the
  app tables from there, writes no file, and answers a setup with the advanced setup's first page
  or, after a search of 10 s without a TV, the "No device found" page with the driver's note. The
  installation on a Remote next to the Python driver is a device check of the maintainers, with
  phase 8, on the CI archive of the pull request.

## Risks / Trade-offs

Failure Mode Analysis (pairing and identities, the setup flow, files of the configuration):

- [The TV is switched off after the user chose it] → `Pairing::start` ends after 20 s with
  `timeout`; nothing stored; test with a simulated TV that does not answer.
- [An old pairing dialog is still open and the TV does not answer a new request] → the 10 s step
  limit ends it with `timeout` instead of minutes (`device-pairing`); test.
- [The user dismisses the dialog on the TV] → the protocol crate's task sees the close; `finish`
  returns `ConnectionClosed` → "connection refused"; test with the simulated TV's dismiss.
- [A mistyped code] → refused locally, asked again, the TV keeps the code; at most 10; test.
- [The TV refuses a code that passed the check] → "authorization error", nothing stored; the TV's
  dialog is closed by the TV; test.
- [The TV disappears between the search and the choice] → the start of the pairing times out or
  is refused: `timeout`/`connection refused`, nothing stored.
- [The TV disappears after the code was accepted] → the reading fails; the TV is stored with its
  pairing, the information follows at the next connection (D-DP-7); test.
- [Another TV answers at the chosen address] → the identifiers differ; `other`, nothing stored;
  test.
- [The user aborts on any page] → the SDK drops `discover`, `pair` or `action`: the pairing is
  dropped and its connection closed, identifications and the search end, an identity being
  generated is discarded; nothing stored; test per page.
- [The setup is aborted after the TV accepted a new code for a configured TV, before the store]
  → the TV may have invalidated the old pairing (#39): the device task is rejected and marks the
  TV, which the user pairs again; device check of whether a TV invalidates the old pairing.
- [A second connection to the pairing port closes the dialog of a running pairing] → only when a
  device task verifies a rejection during that time (D12); device check; a hold in the registry
  if it does.
- [A TV announced but not identifiable (TLS failure, an old pairing screen)] → not offered; the
  setup names it and searches again on Next; logged with the reason.
- [The search cannot start (network not ready)] → empty result, the "No device found" page; the
  driver keeps running (`device-discovery`).
- [Many TVs or announcements] → 20 identified, 8 at a time, 10 s each: at most 10 s + 30 s.
- [A configured TV found under another name or address] → recognised by the certificate's
  identifier (D2): not offered when adding, refused by the SDK when paired (spec).
- [A restore of a broken backup] → not JSON or not a list, an empty or repeated identifier: the
  SDK refuses; a pairing that does not load: `check_restore` refuses with the TV named; nothing
  changes; tests for each.
- [A backup with values out of range or members of another version] → read as defaults, unknown
  members kept (M3b D3); test.
- [A backup leaks keys] → the SDK's note warns; the driver logs no backup; the docs say so.
- [The store cannot be written at the end] → the SDK ends the setup with its "not stored" text;
  the configured TVs are as before; the SDK's test.
- [A client name that cannot be in a certificate] → identity generation fails; `other` with a
  message naming `UC_CLIENT_NAME`; test.
- [A catalog document is broken] → a unit test reads every document; the release cannot carry
  one.
- [A text missing in a language] → the SDK gives the English text for it and logs a warning
  (SDK ADR 0009); nothing checks the number of languages.
- [An initial translation is wrong] → marked for review in the translation service; a
  correction is a change of a catalog only.
- [A panic in the setup] → the SDK catches it as an error of the flow (unwinding; the workspace
  does not set `panic = "abort"`); the driver keeps running (`driver-runtime`).
- [Pairing a connected TV drops its connection] → entities unavailable until the setup ends;
  then the task reconnects at once with the new identity (D12).
- [Two setups at once] → the SDK runs one setup at a time.

Trade-offs: the identification adds up to 10 s to a search, in exchange for recognising
configured TVs by identifier (#109). The preview's suffix means a user of both drivers sees two
entries on the TV's list of paired remotes.

## Migration Plan

- **Order.** Planned now; implemented after M3c's implementation, so that a completed setup
  offers the media-player entity (`driver-setup` "A completed setup makes the TV available"),
  and the setup part can be built earlier against the device tasks without entities. If M3d's
  `long_press_ms` exists when M4 is implemented, M4 adds its field; otherwise M3d's
  implementation adds the field to M4's page with its texts. The first alpha needs M3c and M4.
- **Spec deltas and archiving.** M3d's delta modifies "A TV has options in the advanced setup"
  (its scenario); M4 does not touch that requirement, so the two archive in either order. M4's
  "A reconfiguration offers the available actions" is not touched by another open change.
- **Verification target.**
  - Unit tests: client name (env, host name, suffix, ASCII), settings form and values (ranges,
    expert only, voice left out), the attention texts, every catalog document of the driver
    parses (valid JSON and ICU MessageFormat), every key the code uses is in `en_US`.
  - The SDK's test client runs a setup in `pl_PL` and `it_IT` and finds the driver's pages in that
    language, with no English text of the driver.
  - Setup tests with the SDK's `SetupScript` against a `SimulatedTv` that pairs and the SDK's
    test discovery provider: search, identification, nothing found, a TV that does not answer,
    the address path, pairing, a mistyped code, a refused code, a dismissed dialog, a timeout,
    pair again at a new address, the reading after pairing failing, abort on each page.
  - The whole flow in the `RemoteSimulator`: first setup, add, configure, remove, reset, backup,
    restore (accepted and refused), the mark on the device page, the log level, a TV that
    connects after the setup and after pair again.
  - The existing gates: `cargo fmt`, `cargo clippy -D warnings`, `cargo test`, `cargo deny`.
- **Device checks** (none of this is verified on a device by this change), on NVIDIA SHIELD, onn
  4K streamer and Chromecast with Google TV, with the preview archive on a Remote 3:
  pairing with the code; a mistyped code; dismissing the dialog; the name `<host> (Preview)`
  on the TV and both drivers staying paired (Q14); pair again after removing the pairings on the
  TV; whether a second connection to the pairing port closes the dialog (D12); whether a new
  pairing invalidates the old one; three TVs set up one after the other (D-DP-2); the setup in
  the web configurator without the Python driver's one-second waits (D-DS-7); the texts in a
  non-English language on the Remote (Polish and German); backup on one Remote and restore after
  a reset.
- **Rollback.** Revert the change: the driver binds without a setup again; stored TVs are
  untouched.

## Open Questions

None that change the specs, the approach or the tasks beyond "Decisions for the maintainers"
above. Whether a TV's pairing dialog survives a second connection (D12) and whether a new pairing
invalidates the old one (FMA) are device checks; their result can add a hold to the registry in a
follow-up without changing the spec.
