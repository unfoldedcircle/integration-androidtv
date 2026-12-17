# Parent: PyChromecast

This crate rebuilds the part of the Python library PyChromecast that the Python driver uses to
read what a Google Cast receiver plays and to send seek and volume. It tracks that library as its
**parent**
([ADR 0008](../../docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md)).
Why an own client and not a crate: [ADR 0004](../../docs/adr/0004-an-own-passive-google-cast-client.md).

| | |
|---|---|
| Package | [`PyChromecast`](https://pypi.org/project/PyChromecast/) on PyPI |
| Repository | <https://github.com/home-assistant-libs/pychromecast> |
| Licence | MIT |
| Synced to | 14.1.1, tag `14.1.1`, commit `ef0ac3f` |

The machine-readable record is `[package.metadata.parent]` in [`Cargo.toml`](Cargo.toml).
`python3 tools/parent-version.py` checks that record and the ported tests below;
`--latest` also fails when PyPI has a newer release. A new release is checked with the skill
[`.agents/skills/parent-sync/`](../../.agents/skills/parent-sync/SKILL.md).

## What was taken over

- **The protocol definition** `proto/cast_channel.proto`, unchanged; it comes from Chromium
  through the parent, and its origin and licence are in [`proto/NOTICE.md`](proto/NOTICE.md).
- **The start of a connection:** CONNECT to `receiver-0`, receiver GET_STATUS, the heartbeat;
  a CONNECT before the first message to every destination, with the parent's payload (`origin`,
  `senderInfo`) and our own user agent.
- **Following the running app** (`socket_client.py`, the handling of a new receiver status):
  join, change, same app; the first application of the status; the 1 s wait before joining the
  Audible app; a CLOSE of the receiver answered with CLOSE and a receiver GET_STATUS.
- **The merge of a media status** (`controllers/media.py`, `MediaStatus.update`) for the fields
  the driver needs.
- **The heartbeat timing:** a PING 10 s after the last, the connection lost 20 s after the last
  PONG.
- **The request limit** of 10 s.
- **The tests** listed as ported below. Each is written anew in Rust and carries the doc comment
  `Ported from PyChromecast 14.1.1, tests/<file>::<test>`; that comment and this file are the
  parent's attribution. No source code was copied.

The parent has no tests of the merge, the heartbeat, the receiver status or the seek; those tests
are ours, written from the parent's code and named after the behaviour.

## Ported tests

A test is named by its file and name in the parent at tag `14.1.1`. The version check finds the
Rust test of each row by its doc comment.

| Parent test | Note |
|---|---|
| `tests/test_socket_client.py::test_read_partial_message` | Against the frame decoder. |
| `tests/test_socket_client.py::test_read_several_messages` | Against the frame decoder. |
| `tests/test_socket_client.py::test_channel_not_open_when_connecting` | As: the first message to a destination is preceded by CONNECT. |
| `tests/test_socket_client.py::test_cleanup_closes_all_channels` | Against the core's close: CLOSE to every open virtual connection, in the order opened. |
| `tests/test_socket_client.py::test_read_message_before_connection_closed` | Against the Tokio layer. |
| `tests/test_socket_client.py::test_read_connection_closed` | Against the Tokio layer. |
| `tests/test_receiver.py::test_response_without_type_is_not_handled` | As: ignored, no error, the connection stays. |
| `tests/test_receiver.py::test_response_without_type_is_routed` | As: ignored, no error, the connection stays. |
| `tests/test_new_cast_status.py::test_new_app_on_same_transport` | Plus: a broadcast before the answer to the join is dropped (D-CI-3). |
| `tests/test_new_cast_status.py::test_same_app` | |

## Tests not ported

| Parent test | Reason |
|---|---|
| `tests/test_socket_client.py::test_send_holds_socket_lock` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_read_holds_socket_lock` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_disconnect_channel_removed_while_waiting` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_callback_without_request_id_runs_unlocked` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_callback_not_connected_runs_unlocked` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_callback_write_error_runs_unlocked` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_stopped_during_worker_does_not_log_exception` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_stopped_exception_exits_worker` | Locks and threads: one task owns the stream. |
| `tests/test_socket_client.py::test_read_one_record` | SSL socket and selector glue. |
| `tests/test_socket_client.py::test_read_retried_when_writable` | SSL socket and selector glue. |
| `tests/test_socket_client.py::test_connect_wraps_before_registering` | SSL socket and selector glue. |
| `tests/test_socket_client.py::test_connect_closes_raw_socket_on_failed_wrap` | SSL socket glue; ownership closes a failed stream. |
| `tests/test_socket_client.py::test_read_pending_data` | SSL glue; its message of 70,000 bytes is over the frame limit, a deliberate difference. |
| `tests/test_socket_client.py::test_log_prefix_with_percent` | The parent's logger adapter. |
| `tests/test_socket_client.py::test_log_stacklevel` | The parent's logger adapter. |
| `tests/test_socket_client.py::test_log_exception_with_percent` | The parent's logger adapter. |
| `tests/test_socket_client.py::test_log_disabled_level_is_skipped` | The parent's logger adapter. |
| `tests/test_socket_client.py::test_connection_retry_logging` | Reconnecting: the crate does not reconnect (ADR 0003). |
| `tests/test_dial.py::test_get_group_info_elected_leader` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_get_group_info_elected_leader_format` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_get_group_info_elected_leader_scope` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_get_group_info_elected_leader_self` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_get_host_from_zc_service_info` | Zeroconf: the driver connects to the TV's address. |
| `tests/test_dial.py::test_get_host_from_zc_service_info_none` | Zeroconf: the driver connects to the TV's address. |
| `tests/test_dial.py::test_url_encode_hostname` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_url_host_header` | DIAL: the driver connects to the TV's address. |
| `tests/test_dial.py::test_urllib_decodes_encoded_hostname` | DIAL: the driver connects to the TV's address. |
| `tests/test_multizone.py::test_listener_without_session_callback` | Groups are not used. |
| `tests/test_multizone.py::test_playback_session_from_status` | Groups are not used. |
| `tests/test_multizone.py::test_playback_session_reset` | Groups are not used. |
| `tests/test_multizone.py::test_playback_session_updated` | Groups are not used. |
| `tests/test_multizone.py::test_playback_session_updated_without_endpoint` | Groups are not used. |
| `tests/test_multizone.py::test_set_playback_devices_message` | Groups are not used. |
| `tests/test_multizone.py::test_set_playback_devices_requires_a_device` | Groups are not used. |
| `tests/test_multizone.py::test_set_playback_devices_response` | Groups are not used. |
| `tests/test_init.py::test_import` | Python only. |

## Deliberate differences

A sync keeps these differences; it does not undo them. The disposition or ADR that decided each
is in [`openspec/`](../../openspec/) and [`docs/adr/`](../../docs/adr/).

| Difference | Decided by |
|---|---|
| A media status counts only from the followed transport and, after a join, from the answer on; the parent routes by namespace. | D-CI-3; design D7 of `cast-client` |
| SEEK without `resumeState`, so a paused video stays paused; the parent sends `PLAYBACK_START`. | D-CI-8 |
| An error answer fails the request; the parent counts any answer as success. | `cast-media-info`, `power-and-volume` |
| One connection, no retries, no mDNS; the crate reports the end and its reason. | ADR 0003, ADR 0004 item 3, D-CI-1 |
| Frames of 1 to 65,536 bytes; the parent has no limit. | ADR 0004 item 6 |
| No payload in the log; the parent logs every message at debug. | ADR 0004 item 6 |
| An absent volume level, mute state, standby or control type is no value; the parent fills in defaults. | D-PV-5 |
| A write not taken within 10 s ends the connection. | Design D11 of `cast-client` |
| Never LAUNCH, LOAD, STOP or a queue command; no app controllers, no DIAL, no multizone. | ADR 0004 item 2 |
| The CONNECT payload names `integration-androidtv` as user agent. | Design D6 of `cast-client` |
