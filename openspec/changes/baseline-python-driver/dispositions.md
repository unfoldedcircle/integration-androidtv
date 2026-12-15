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
