# Traceability

Evidence for the requirements this change modifies or adds. The Python driver is `main` at
`7a498bb`; older versions are named by commit. The SDK is `b4295f0`.

## device-configuration

| Requirement | Evidence | Disposition |
|---|---|---|
| The configuration of the Python driver is imported once (MODIFIED: the trigger) | maintainer, 2026-12-15 (D-DC-3, Q15); PLAN, decisions of the baseline review (the import does not depend on the identifier); SDK `config/devices.rs:293-295` (a cleared list is stored as `[]`, so "no TV" and "never stored" differ) | D-DC-3, D-DC-8 |
| A TV of the Python driver without a usable identity is imported as needing pairing | `src/config.py:298-346` (the Python driver keeps such a TV; `src/tv.py:265` generates a new identity, the TV rejects it, and `auth_error` is set: `src/driver.py:184-190`); `src/config.py:304-306`, `:348-390` (the shared files are renamed to the first TV without its own, `842bf46` and later); #37 | D-DC-3, D-DC-4 |
| An entry of the Python device list that cannot be used is left out | `src/config.py:260-276` (each member read with a default, no type check); `src/config.py:168` (a volume step of 0 becomes 10); `7f15814` (volume step stored as a float before `44d7096`); `src/setup_flow.py:659-667` (volume step 1 to 50) | D-DC-3, D-DC-6 |
| A backup of another version of the driver can be restored | PLAN Q5, Q6 (backup and restore of the standard setup carry the pairing); SDK `setup/devices/runner.rs:746-777` (a restore is the stored form read back), `openspec/specs/device-setup` "A backup can be restored" | D-DC-1 |
