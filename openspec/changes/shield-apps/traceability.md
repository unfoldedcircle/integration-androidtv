# Traceability

Evidence for the requirements this change adds and modifies. The Python driver (`main` at
`7a498bb`) has no counterpart: every requirement here is new in the Rust driver. "Decision n" is
a decision of the maintainers of 2026-12-19 (design Context). `shield-protocol` names that change,
its design and its device checks (tasks group 8 there, SHIELD TV 2019, P3430, SHIELD software
9.2.2). The openHAB `androidtv` binding at `c4b5f93e` and the maintainers' analysis of the SHIELD
remote service (2026-12-18) are the sources `shield-protocol` cites.

## shield-apps

| Requirement | Evidence | Disposition |
|---|---|---|
| A SHIELD's source list holds its installed TV apps | decision 2; #59; `shield-protocol` D6 (`enabled`, `tv_app`, names in the SHIELD's language, no home screen), device check 8.3 | new (design D3); device check 8.1 |
| Each name of a SHIELD's source list is unique | `shield-protocol` D6 (duplicates by package removed, not by name) | new (design D3) |
| A SHIELD's list is read at every connection of its service | decision 2; design analysis A | new (design D4); device check 8.9 |
| A SHIELD's reports of apps change the list without flicker | `shield-protocol` D6, device check 8.4 (an update reported as removed, then installed) | new (design D4); device check 8.3 |
| A SHIELD's list is kept across restarts | brief of decision 2 (the source list right at the start) | new (design D4) |
| A selected source is looked up in a SHIELD's list first | decision 3; `app-launching` "A selected source is resolved in a fixed order" | new (design D5) |
| A SHIELD app is started by its package | decision 3; `shield-protocol` D6 (launch result, wake), device check 8.5 | new (design D5); device check 8.5 |
| Without the SHIELD's service an app opens by its link or the Play Store | decisions 3 and 6; `protocol-crate` D9 and its device check 14.5, `crates/atv-probe/README.md:373` (#268: a package as a store link may show the store page) | new; the Play Store last and with an option (design D5, D8); device check 8.7 |
| A sent launch has no fallback | decision 6 | new (design D5) |
| A SHIELD's banners are the image of its apps | decisions 4 and 7; `app-metadata` D8; unfoldedcircle/integration-rust-sdk#193 | new; kept by the SDK, after #193 (design D6, tasks phase 7); device check 8.5 |
| Banners are loaded only from the SHIELD, once | `shield-protocol` D6 (plain HTTP, changing port, 20 s), D13 (the probe's limits) | new (design D6, analysis B) |
| The foreground app of a SHIELD is named by its list | `app-launching` "A foreground app of the source list has the name of the list" | new (design D3) |

## app-launching (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The entity offers a list of apps as sources (MODIFIED) | decision 2 | the SHIELD's list as the one exception |
| A selected source is resolved in a fixed order (MODIFIED) | decision 3 | the SHIELD's list as the first step; buttons with built-in names keep working |
| The result of a selection tells whether it was sent (MODIFIED) | `shield-protocol` D6 (the SHIELD's result) | the SHIELD's result as the exception |
| The foreground app is named in a fixed order (MODIFIED) | as "A foreground app of the source list …" | the SHIELD's name first |

## app-metadata (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The icon of the app is shown while there is no artwork (MODIFIED) | decision 4 | the banner before the icon (design D6) |

## driver-setup (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A SHIELD is paired for its installed apps in the setup | decision 1; the profile `NVIDIA_SHIELD.json` (manufacturer `NVIDIA`) | new (design D7); device check 8.1 |
| The advanced setup can leave a SHIELD's apps out | decision 1 | new (design D7); device check 8.1 |
| A failed SHIELD pairing does not lose the TV | ADR 0010 (optional service) | new (design D7) |
| A configured SHIELD can be paired for its apps | decisions 1 and 8; the SDK's `DeviceSetup::action_applies` (unfoldedcircle/integration-rust-sdk#194, at `c2158c2` since the change `sdk-update-2`) | new; applies to the configured SHIELDs only, offered while one is configured (design D8); device check 8.6 |
| A SHIELD's apps can be turned off | decision 1 | new (design D8) |
| Options are off unless the user enables them (MODIFIED) | decision 6 (the option on by default) | the Play Store option of a SHIELD as the one exception |
| A SHIELD with apps has the option for the Play Store | decision 6 | new (design D8); device check 8.7 |
| A SHIELD that forgot the apps pairing is marked | setup-flow D9 (the mark); `shield-protocol` D9 (not paired) | new (design D8); device check 8.7 |

## device-pairing (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A SHIELD's apps are paired with the code the SHIELD shows | `shield-protocol` D5, device check 8.2 | new (design D7) |
| A wrong or expired SHIELD code is followed by a new one | `shield-protocol` D5 (retryable results, code life 60 s), device check 8.2 | new; 5 codes (design D7); device check 8.2 |
| Each SHIELD pairing has its own client identifier | `shield-protocol` D5 (a pairing under the same identifier replaces the earlier one; the binding's fixed identifier) | new; per TV (design D9); device check 8.4 |

## connection-lifecycle (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A SHIELD's service is connected while the remote connection is up | ADR 0003; device-connection D8 (Google Cast); design analysis A | new (design D2) |
| The SHIELD's service never makes entities unavailable | ADR 0010 item 1; `cast-media-info` "Google Cast never blocks the remote control" | new (design D2); device check 8.7 |
| A lost SHIELD service connection is retried | device-connection D4 (the SDK's policy) | new (design D2) |
| A SHIELD that forgot the apps pairing is not retried | `shield-protocol` D9 (`NotPaired`); `connection-lifecycle` "A rejected identity stops the attempts" | new (design D2); device check 8.7 |

## device-configuration (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| What is stored for a SHIELD's apps | ADR 0010 item 4; device-store D3 (unknown members kept), D12 (secrets); setup-flow D11 (backup) | new (design D9) |
| The Play Store option of a SHIELD is stored with the TV | decision 6 | new (design D8) |
| Removing a SHIELD's apps removes the pairing on the SHIELD | `shield-protocol` D5 (unpair); `driver-setup` "Removing a TV removes everything that belongs to it" | new; best effort, 5 s (design D10); device check 8.8 |
