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
| D-CM-1 | Order in which profiles are tried | File names are sorted with upper and lower case swapped, so `default.json` and `onn_…` sort before `DUNE…`, `Google…`, `NVIDIA…`, `TPV…`. | **Open** — proposed: **Fix** to plain ascending order of the file name, as the documentation says ("sorted alphabetically"). | Only matters when two profiles match the same TV. The baseline says "ascending order of their file names" without naming a collation. |
| D-CM-2 | A profile for a whole manufacturer can hide a profile for one model | The first match wins. A profile without a model that sorts before a profile of the same manufacturer with a model is always used. | **Open** — proposed: **Keep** for the migration; a "most specific profile wins" rule would be a change of its own. | No shipped profile is affected. |
| D-CM-3 | Built-in and shipped default profile differ | The built-in default has the `volume` feature and no `context_menu`, `settings`, `search`; the shipped `default.json`, which replaces it, is the other way round and adds simple commands. | **Keep** | The built-in one is only used when the profile files are missing. The baseline does not list the features of either; they are data. |
| D-CM-4 | Case of command names | Profile entries match by exact name; the built-in mapping ignores case (`PLAY_PAUSE` works). | **Keep** | The SDK parses media-player commands itself; whether a differently cased name still reaches the driver is checked in the design of M3. If it does not, this becomes a spec delta there. |
| D-CM-5 | Long press blocks the command | The command is answered only after the 0.8 s hold. | **Keep** | The SDK runs the commands of a device one after the other with a 10 s limit; 0.8 s fits. |
| D-CM-5a | Native press-and-hold | `BEGIN` and `END` exist as actions, but nothing releases a key that was never ended, and on SHIELD the action keeps running after the release (PR 90). | **Defer** (#23, #91, #98, PR 90) | `BEGIN` and `END` are kept as profile actions, as specified. |
| D-CM-6 | Result when the connection state is unknown | Besides "not connected" and "pairing rejected", a few internal states (for example during initial start) also give "service unavailable". | **Keep** | The baseline folds them into "no usable connection". |
| D-CM-7 | Short press dropped after a long-press macro (#48) | Reported; cause unknown, may be in the Remote. | **Defer** | To be re-tested with the Rust driver; no requirement. |
| D-CM-8 | Vendor buttons without a key code (#167, T#827) | Cannot be sent. | **Defer** | Protocol limit. |
| D-CM-9 | Commands for single letters or text (#163, PR 69, PR 164) | Letters are simple commands of the shipped default profile (`KEYCODE_A` …); text input is not offered. | **Keep** letters as profile data; text input **Defer** (T#808). | — |
