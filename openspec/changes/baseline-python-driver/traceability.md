# Traceability

Where each baseline requirement comes from. Source locations refer to the Python driver at
commit `bb230c3` (0.10.1 plus dependency updates). `#n` is an issue and `PR n` a pull request of
this repository; `T#n` is an issue of `unfoldedcircle/feature-and-bug-tracker`.

A requirement with a disposition differs from what the Python driver does; see
[dispositions.md](dispositions.md).

## command-mapping

| Requirement | Evidence | Disposition |
|---|---|---|
| A device profile is selected by manufacturer and model | `src/profiles.py:204`, `:227-263`; `docs/command_mapping.md` "Device Profile Matching"; #29, #38, PR 34 | D-CM-1, D-CM-2 |
| The default profile is used when no profile matches | `src/profiles.py:162-195`, `:220-221`, `:255-257`; `tests/test_profiles.py` | D-CM-3 |
| Profiles are read from files a user can change | `src/profiles.py:197-225`; `src/driver.py:418`; PR 66 | — |
| Profile file format | `src/profiles.py:209-219`, `:266-290`; `config/profiles/*.json` | — |
| A key code is a name or a number | `src/profiles.py:98-104`; `src/tv.py:931-945`; PR 43 (numbers, not text) | — |
| Faulty profile data does not stop the driver | `src/profiles.py:223-224`, `:266-290`; `tests/test_profiles.py` | — |
| The profile defines the features and simple commands of the entity | `src/media_player.py:33-40` | — |
| A command is resolved in a fixed order | `src/profiles.py:119-143`; `tests/test_profiles.py`; #27, #42, PR 34 | D-CM-4 |
| An unknown command is rejected | `src/tv.py:873-881`, `:169-171` | — |
| Built-in mapping of playback commands | `src/profiles.py:25-74`; `docs/command_mapping.md` | — |
| Built-in mapping of navigation commands | `src/profiles.py:25-74`; `docs/command_mapping.md`; T#91, T#92 | — |
| Built-in mapping of TV commands | `src/profiles.py:25-74`; #33 (digits) | — |
| Built-in mapping of power and volume keys | `src/profiles.py:26-37`; T#218 | — |
| Key press actions | `src/profiles.py:87-104`; `src/tv.py:74`, `:938-953`; #41, #165, T#90 | D-CM-5 |
| The result of a command tells whether it was sent | `src/tv.py:129-173`; #7, #28, PR 15, PR 36, PR 73 | D-CM-6 |
| Profiles are shipped for known device families | `config/profiles/*.json`; PR 34, 43, 88, 125, 168 | — |
