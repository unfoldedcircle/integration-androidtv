# Traceability

Evidence for the requirement this change modifies. `androidtvremote2` 0.3.3 is tag `v0.3.3`
(commit `f95bfb4`, Apache-2.0); the Python driver is `main` at `7a498bb`.

## androidtv-remote-protocol

| Requirement | Evidence | Disposition |
|---|---|---|
| Apps are opened by a link | `androidtv_remote.py` `send_launch_app_command` (the prefix for an identifier without a scheme); `remote.py` `send_launch_app_command` (the request); parent tests `test_androidtv_remote.py::test_send_launch_app_command_prefixes_only_app_ids`, `test_remote.py::test_send_launch_app_command`; Python driver `src/tv.py:958` (calls the facade) | — (parity; design D9 corrects the baseline, which traced only `remote.py`) |
