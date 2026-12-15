# Dispositions

Every known defect, quirk and open request that touches a baseline capability, with a decision.

| Decision | Meaning |
|---|---|
| **Keep** | The Rust driver behaves as the Python driver does. The baseline states that behaviour. |
| **Fix** | The baseline states the intended behaviour; the Rust driver implements it. The row says what the Python driver does instead. |
| **Defer** | Not part of the migration. Stays an issue for after the cutover. |
| **Drop** | The behaviour is not carried over. |
| **Open** | Needs a decision by the maintainers before the batch is approved. |

## command-mapping

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-CM-1 | Order in which profiles are tried | File names are sorted with upper and lower case swapped, so `default.json` and `onn_…` sort before `DUNE…`, `Google…`, `NVIDIA…`, `TPV…`. | **Fix** (decided 2026-12-15): plain ascending order of the file name, as the documentation says ("sorted alphabetically"). | Only matters when two profiles match the same TV. The baseline says "ascending order of their file names" without naming a collation. |
| D-CM-2 | A profile for a whole manufacturer can hide a profile for one model | The first match wins. A profile without a model that sorts before a profile of the same manufacturer with a model is always used. | **Keep** (decided 2026-12-15); a "most specific profile wins" rule would be a change of its own. | No shipped profile is affected. |
| D-CM-3 | Built-in and shipped default profile differ | The built-in default has the `volume` feature and no `context_menu`, `settings`, `search`; the shipped `default.json`, which replaces it, is the other way round and adds simple commands. | **Keep** | The built-in one is only used when the profile files are missing. The baseline does not list the features of either; they are data. |
| D-CM-4 | Case of command names | Profile entries match by exact name; the built-in mapping ignores case (`PLAY_PAUSE` works). | **Keep** | The SDK parses media-player commands itself; whether a differently cased name still reaches the driver is checked in the design of M3. If it does not, this becomes a spec delta there. |
| D-CM-5 | Long press blocks the command | The command is answered only after the 0.8 s hold. | **Keep** | The SDK runs the commands of a device one after the other with a 10 s limit; 0.8 s fits. |
| D-CM-5a | Native press-and-hold | `BEGIN` and `END` exist as actions, but nothing releases a key that was never ended, and on SHIELD the action keeps running after the release (PR 90). | **Defer** (#23, #91, #98, PR 90) | `BEGIN` and `END` are kept as profile actions, as specified. |
| D-CM-6 | Result when the connection state is unknown | Besides "not connected" and "pairing rejected", a few internal states (for example during initial start) also give "service unavailable". | **Keep** | The baseline folds them into "no usable connection". |
| D-CM-7 | Short press dropped after a long-press macro (#48) | Reported; cause unknown, may be in the Remote. | **Defer** | To be re-tested with the Rust driver; no requirement. |
| D-CM-8 | Vendor buttons without a key code (#167, T#827) | Cannot be sent. | **Defer** | Protocol limit. |
| D-CM-9 | Commands for single letters or text (#163, PR 69, PR 164) | Letters are simple commands of the shipped default profile (`KEYCODE_A` …); text input is not offered. | **Keep** letters as profile data; text input **Defer** (T#808). | — |

## connection-lifecycle

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-CL-1 | A command arrives before the Remote reports that it left standby (#108, PR 171) | The command is answered "service unavailable"; the connection starts with the wake-up event. | **Fix, in the SDK** (decided 2026-12-15): no special case in the driver. | The SDK ends standby for a Remote on `exit_standby`, `connect` or any request (its `entity-state` spec), so the request makes the device needed and the driver connects. Still to check in spike S2: the request that ended standby meets a TV that is not connected yet. Whether it is held until the connection is there is SDK behaviour; if it is not, that is an SDK issue, not a workaround here. |
| D-CL-2 | Unsubscribed device stays in memory | Disconnected, listeners removed, object kept. | **Keep** as far as observable: nothing is. | — |
| D-CL-3 | Two retry policies | First connection: 0.75 s × 1.5 up to 30 s, attempt time deducted. After a loss: 0.1 s × 2 up to 30 s (inside `androidtvremote2`). | **Fix** (decided 2026-12-15): one policy, values set in M3. | The baseline states both as they are. |
| D-CL-4 | Entities after setup show "off" until refreshed (`_issues/open_issues.md`) | State of available entities is not refreshed. | **Fix** | Covered by "unknown until the TV reports its state". |
| D-CL-5 | Short interruptions | Every loss makes the entities "unavailable" at once; the Remote UI flickers. | **Fix** (001 INV-5) | 1.5 s is marked provisional in 001 and needs field tuning. |
| D-CL-5a | A separate "reconnecting" indication (001 phase 3) | Not implemented; the Integration API has no such state. | **Defer** | — |
| D-CL-6 | Mark is only cleared when an entity is configured | Clearing happens inside the loop over configured entities. | **Fix** | The baseline: cleared when a connection succeeds. |
| D-CL-7 | Transient TLS errors become "pairing required" (001 F10) | The library maps every TLS error to an authentication error, which ends reconnection. | **Fix** | Possible because the Rust driver has its own protocol client. Which alerts TVs really send is a question of spike S1. |
| D-CL-8 | When the search for a new address runs | First connection: instead of every 10th delay. After a loss: after 30 s, then every 30 s. | **Fix** to the second rule for both. | — |
| D-CL-9 | New address taken from a device of the same name (#109) | Matches by name only; identical boxes swap addresses. | **Fix** | Needs the identifier from the certificate of the device found. |
| D-CL-10 | Reconnection can end silently (001 F11, #40) | An unexpected error in the library's reconnect task ends it. | **Fix** | #40 can be closed with the Rust driver. |
| D-CL-11 | Giving up (001 state `UNREACHABLE`) | Only the setup flow limits the total time (20 s / 10 s); at runtime the driver retries without end. | **Keep** | Setup limits are in `device-pairing`. |
| D-CL-12 | Retry after a failed wake-up (PR 112) | Declined: the Remote guarantees a routable network at wake-up. | **Keep** (no special case) | — |

## device-pairing

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DP-1 | Identity files before the device is known | Pairing uses shared default files that are renamed to the device afterwards; leftovers of an aborted pairing trigger a migration at every start. | **Fix** | The identity belongs to the pairing in progress and is stored with the device on success. Stored formats are in `device-configuration`. |
| D-DP-2 | Setting up a third device fails (T#658) | Reported, cause unknown. | **Defer** (decided 2026-12-15): re-test with the Rust driver before closing. | — |
| D-DP-3 | Error shown for a wrong code | The connection is closed before the error is chosen, which resets the state: a wrong code is reported as "connection refused". | **Fix** | The baseline: "authorization error". |
| D-DP-4 | Connection of the manual-address check is never closed | Stays open until the process ends. | **Fix** | — |
| D-DP-5 | A first setup deletes every identity | A setup that is not a reconfiguration removes all devices and all `*.pem` files. | **Fix** in `driver-setup` (batch 3) | Decided with the SDK's standard setup flow. |
| D-DP-6 | Pairing code field prefilled with `000000` | — | **Drop** | Part of the setup screens, batch 3. |

## device-discovery

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DD-1 | Length of a search | Always the full 10 s. | **Keep** (decided 2026-12-15): 10 s as the limit; whether the SDK's discovery can end earlier is for M4. | — |
| D-DD-2 | Duplicates | A TV that answers twice is listed twice. | **Fix** | — |
| D-DD-3 | Address family | The first address zeroconf returns; IPv4 comes first there. | **Keep**, stated as "IPv4 preferred". | Inferred; confirm in M4. |
| D-DD-4 | Configured TVs in the result | Hidden when adding a device, unless marked as needing pairing. | Specified in `driver-setup` (batch 3). | — |

## driver-setup

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DS-1 | Screens and field identifiers | Own screens: configuration mode (`choice`, `action`), discovery (`address`), device choice, pairing code, reconfigure. | **Fix** in M4: the SDK's standard setup flow, with additional screens only where needed (decided 2026-12-15). | The baseline does not specify screens. M4 adds backup and restore, which do not exist today, as its own requirements. |
| D-DS-2 | A new setup deletes the configuration | A setup that is not a reconfiguration removes every TV and every `*.pem` file before it asks anything. | **Open** — proposed: **Fix** in M4 to what the SDK's standard flow does for a first setup; nothing is deleted before the user chose to. | The baseline only says that a new setup leads to adding a TV. |
| D-DS-3 | How a found TV is matched with a configured one | By name or address. A configured TV with a new address and a changed name is offered as new; two TVs of the same name hide each other. | **Fix**: by identifier, where it is known before pairing (address entered by hand); by name or address otherwise. | Related to #109. |
| D-DS-4 | Voice enabled for a TV that does not support it | When adding, voice is stored only if the TV supports it. When configuring, it is stored as chosen; the entity is still only offered when the TV supports voice. | **Keep** as observable. | The entity is specified in batch 5. |
| D-DS-5 | Changed options take effect | The entities are removed and created again; the TV is not connected again until the next subscription or wake-up (inferred from the code). | **Fix** | — |
| D-DS-6 | Texts | Titles and labels are in the code, partly without French, with one wrong French label; other languages get English. | **Fix** (#9): all texts from catalogs, as the SDK provides. | Further languages are data. |
| D-DS-7 | Waits of one second before answers | Workaround for the web configurator not picking up the first answer. | **Drop** | Re-test with the SDK; an SDK matter if still needed. |
| D-DS-8 | Time limits of the setup (PR 68) | The Remote ends a screen after 3 minutes and a setup after 5. | **Keep** as a constraint; not a requirement of the driver. | — |
| D-DS-9 | Option `enable_ime` (#13) | Not offered; always on. | **Defer** | — |
| D-DS-10 | Entities are not added automatically after setup (#86) | By design of the Remote. | **Drop** (closed as not planned). | — |

## device-configuration

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DC-1 | Where the identity is stored | In two files per TV next to the device list. | **Fix** in M3 (decided 2026-12-15): the identity becomes part of the device record, so a backup carries the pairing. | The baseline only says that it is stored. |
| D-DC-2 | Removing a TV is stored by the setup flow, not by the configuration | `remove()` does not write; the caller has to. | **Fix** | Not observable as long as every caller writes. |
| D-DC-3 | Format after the upgrade | — | **Fix** in M3: the Python files are imported once into the SDK's device store and left untouched, so a downgrade stays possible (decided 2026-12-15). | The two "is read" requirements are the import contract. |
| D-DC-4 | Shared identity files that are leftovers | Files of an aborted pairing look like the files of a single-device version and trigger the completion at every start. | **Fix** | Follows from D-DP-1: a pairing in progress no longer writes shared files. |
| D-DC-5 | Completing device information at start | Runs before the driver accepts connections and waits up to about 20 seconds per unreachable TV; also resets the internet metadata option to off. | **Fix** | The baseline: completed on connection, never delaying the start. |
| D-DC-6 | Local experiments with more members (`backoff_*`) | Not in a released version. | **Keep**: ignored like any unknown member. | — |
