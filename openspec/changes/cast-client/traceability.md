# Traceability

Evidence for the requirements this change adds. `pychromecast` 14.1.1 is tag `14.1.1` (commit
`ef0ac3f`, MIT); paths without a prefix are in its `pychromecast/` directory. The Python driver
is `main` at `7a498bb`. A requirement with a disposition differs from what the parent does; the
deliberate differences are listed in design.md.

## google-cast-protocol

| Requirement | Evidence | Disposition |
|---|---|---|
| Google Cast is reached over TLS | `socket_client.py:363-370` (no certificate or host name check, no client certificate, no server name); port 8009 by default (`get_chromecast_from_host` with port `None`, Python driver `src/tv.py:601-606`) | — (parity; the handshake signature is checked, ADR 0004 item 4) |
| Messages carry a four-byte length | `socket_client.py:779-797` (read), `:868-893` (write); `chromecast_protobuf/cast_channel.proto`; parent tests `test_socket_client.py::test_read_partial_message`, `::test_read_several_messages` | — |
| A length the client does not accept ends the connection | the parent has no limit (`socket_client.py:788-794`) | ADR 0004 item 6 |
| A message the client cannot read is ignored | `socket_client.py:657-689`; parent tests `test_receiver.py::test_response_without_type_is_not_handled`, `::test_response_without_type_is_routed` | — |
| The client only observes | Python driver `src/tv.py:592-621` (registers listeners, never launches or loads); `controllers/receiver.py`, `controllers/media.py` (the commands that exist and are not used) | ADR 0004 item 2 |
| The client connects to the receiver first | `socket_client.py:376-388`; `socket_client.py:961-991` (CONNECT before the first message); `__init__.py:491-509` (`wait` until the first status) | — |
| The client follows the running app | `socket_client.py:465-499`; parent tests `test_new_cast_status.py::test_new_app_on_same_transport`, `::test_same_app`; `controllers/receiver.py:271-304` (`applications[0]`) | — |
| Media status counts only from the followed transport | the parent routes by namespace only (`socket_client.py:657-689`); Python driver issues #76, #149 | D-CI-3 |
| An app that plays is asked for its media status | the parent asks only when the media channel is joined (`controllers/media.py:576-578`); #149 | new, after the change (design, Deviations) |
| A connection the receiver closes is acknowledged | `socket_client.py:1028-1055`; `controllers/media.py:580-583` | — |
| Pings are answered and a silent receiver ends the connection | `controllers/heartbeat.py:21-22`, `:34-67`, `:85-91` | — (parity; the parent reconnects afterwards, here the owner does, D-CI-1) |
| A receiver that does not take a message ends the connection | the parent blocks in `sendall` with the socket timeout (`socket_client.py:893`) | this change (design D11) |
| A request is answered by its number | `socket_client.py:501-506`, `:611-615`; `response_handler.py:33-57`; `const.py` `REQUEST_TIMEOUT` | the parent counts any answer as success; `cast-media-info` "Seeking uses Google Cast", `power-and-volume` "A failed Google Cast command is an error" |
| Seeking needs a media session | `controllers/media.py:608-624` | — |
| The volume is set on the receiver as a fraction | `controllers/receiver.py:246-269`; `__init__.py:469-489`; Python driver `src/tv.py:1112-1173` | D-PV-5 (no level when none is reported) |
| Payloads are not written to the log | the parent logs every message at debug (`socket_client.py:660-666`, `:875-880`) | ADR 0004 item 6 |
