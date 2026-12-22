# Parent: androidtvremote2

This crate rebuilds the Python library that the Python driver uses for the Android TV Remote
Service v2 protocol. It tracks that library as its **parent**
([ADR 0008](../../docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md)).

| | |
|---|---|
| Package | [`androidtvremote2`](https://pypi.org/project/androidtvremote2/) on PyPI |
| Repository | <https://github.com/tronikos/androidtvremote2> |
| Licence | Apache-2.0, without a NOTICE file |
| Synced to | 0.3.3, tag `v0.3.3`, commit `f95bfb4` |

The machine-readable record is `[package.metadata.parent]` in [`Cargo.toml`](Cargo.toml).
`python3 tools/parent-version.py` checks that record and the ported tests below;
`--latest` also fails when PyPI has a newer release. A new release is checked with the skill
[`.agents/skills/parent-sync/`](../../.agents/skills/parent-sync/SKILL.md).

## What was taken over

- **The key code names** of `proto/keycodes.proto` (the parent's `RemoteKeyCode`); their origin
  is in [`proto/NOTICE.md`](proto/NOTICE.md). `proto/remotemessage.proto` and
  `proto/polo.proto` are no longer the parent's: see the deliberate differences.
- **The names and field numbers** of the remote messages the parent knows, where the meaning is
  the same.
- **The pairing secret:** SHA-256 over the client's modulus and exponent, the TV's modulus and
  exponent (big-endian, without leading zero bytes) and the last four hex digits of the code;
  the first byte of the hash must equal the first two hex digits of the code.
- **The feature bits** of the negotiation: ping, key, IME, voice, power, volume, app link
  (push-to-talk, the parent's `UNKNOWN_1`, comes from the maintainers' analysis).
- **The device information** the client sends (D-RP-4): package name `atvremote`, version
  `1.0.0`, the two fields of unknown meaning to the parent set to 1 (the operating system Android
  and its version "1").
- **The voice sizes**, in the legacy mode only: audio is sent in payloads of at most 20480 bytes,
  a shorter payload is filled with zeros to 8192 bytes, wrapped in `RemoteVoicePayload`, without
  an audio format in "voice begin".
- **The tests** listed as ported below. Each is written anew in Rust and carries the doc comment
  `Ported from androidtvremote2 0.3.3, tests/<file>::<test>`; that comment and this file are the
  parent's attribution. No source code was copied.

## Ported tests

A test is named by its file and name in the parent at `v0.3.3`. The version check finds the Rust
test of each row by its doc comment.

| Parent test | Note |
|---|---|
| `tests/test_base.py::test_single_message` | |
| `tests/test_base.py::test_multiple_messages_in_one_read` | |
| `tests/test_base.py::test_message_split_in_body` | |
| `tests/test_base.py::test_message_split_inside_length_varint` | |
| `tests/test_base.py::test_complete_message_followed_by_partial_varint` | |
| `tests/test_base.py::test_byte_by_byte_and_arbitrary_splits` | |
| `tests/test_base.py::test_one_byte_at_a_time` | |
| `tests/test_base.py::test_empty_data_is_ignored` | |
| `tests/test_base.py::test_corrupt_length_varint_closes_the_connection` | |
| `tests/test_base.py::test_send_message_writes_length_prefixed_bytes` | |
| `tests/test_base.py::test_round_trip_through_both_sides` | |
| `tests/test_base.py::test_send_message_can_suppress_debug_logging` | As the log test of design D11: nothing secret and no audio in the log. |
| `tests/test_pairing.py::test_start_pairing_completes_the_handshake` | |
| `tests/test_pairing.py::test_finish_pairing_sends_the_secret` | |
| `tests/test_pairing.py::test_finish_pairing_handles_odd_hex_length_modulus_and_even_hex_exponent` | |
| `tests/test_pairing.py::test_duplicate_acks_do_not_raise` | |
| `tests/test_pairing.py::test_pairing_code_must_be_six_characters` | |
| `tests/test_pairing.py::test_pairing_code_must_be_hex` | |
| `tests/test_pairing.py::test_wrong_pairing_code_is_rejected_locally` | Plus: the pairing stays open. |
| `tests/test_pairing.py::test_pairing_requires_a_connection` | |
| `tests/test_pairing.py::test_start_pairing_times_out` | |
| `tests/test_pairing.py::test_connection_lost_while_pairing` | |
| `tests/test_pairing.py::test_error_status_aborts_pairing` | |
| `tests/test_pairing.py::test_unhandled_message_aborts_pairing` | |
| `tests/test_pairing.py::test_undecodable_message_aborts_pairing` | |
| `tests/test_remote.py::test_configure_reports_device_info_and_negotiates_features` | |
| `tests/test_remote.py::test_features_are_intersected_with_the_device` | |
| `tests/test_remote.py::test_ime_can_be_disabled_by_the_client` | |
| `tests/test_remote.py::test_missing_essential_feature_is_logged_as_an_error` | As a report. |
| `tests/test_remote.py::test_unknown_feature_bits_do_not_break_negotiation` | |
| `tests/test_remote.py::test_set_active_is_answered` | |
| `tests/test_remote.py::test_ping_is_answered_with_the_same_value` | |
| `tests/test_remote.py::test_remote_start_updates_is_on_and_resolves_the_future` | |
| `tests/test_remote.py::test_ime_key_inject_updates_current_app` | |
| `tests/test_remote.py::test_volume_level_updates_volume_info` | |
| `tests/test_remote.py::test_remote_error_is_logged_as_an_error` | |
| `tests/test_remote.py::test_unhandled_message_is_logged_and_ignored` | |
| `tests/test_remote.py::test_undecodable_message_does_not_raise` | |
| `tests/test_remote.py::test_send_key_command_accepts_ints_and_names` | |
| `tests/test_remote.py::test_send_key_command_rejects_unknown_names` | The key part; for the direction part see below. |
| `tests/test_remote.py::test_send_launch_app_command` | |
| `tests/test_remote.py::test_start_voice_sends_search_then_voice_begin` | |
| `tests/test_remote.py::test_start_voice_times_out_without_a_response` | |
| `tests/test_remote.py::test_start_voice_requires_a_connection` | |
| `tests/test_remote.py::test_start_voice_rejects_a_second_session` | |
| `tests/test_remote.py::test_start_voice_rejects_a_concurrent_session` | |
| `tests/test_remote.py::test_losing_the_connection_clears_the_voice_session` | |
| `tests/test_remote.py::test_end_voice_sends_the_end_message` | |
| `tests/test_remote.py::test_voice_chunks_are_split_and_padded` | In the legacy mode. |
| `tests/test_remote.py::test_voice_chunk_payloads_carry_the_session_id` | In the legacy mode. |
| `tests/test_remote.py::test_send_voice_chunk_requires_a_connection` | |
| `tests/test_remote.py::test_idle_disconnect_task_is_replaced_on_activity` | As: activity moves the deadline. |
| `tests/test_remote.py::test_idle_disconnect_closes_the_connection` | |
| `tests/test_voice_stream.py::test_send_chunk_forwards_to_the_protocol` | In the legacy mode. |
| `tests/test_voice_stream.py::test_end_sends_voice_end_once` | |
| `tests/test_voice_stream.py::test_send_chunk_after_end_is_refused` | |
| `tests/test_voice_stream.py::test_send_chunk_raises_when_the_connection_is_gone` | |
| `tests/test_androidtv_remote.py::test_send_launch_app_command_prefixes_only_app_ids` | The market prefix of design D9. |
| `tests/test_androidtv_remote.py::test_commands_after_disconnect_raise` | |
| `tests/test_androidtv_remote.py::test_start_voice_after_disconnect_raises` | |
| `tests/test_androidtv_remote.py::test_finish_pairing_after_disconnect_raises` | |
| `tests/test_androidtv_remote.py::test_cancelling_async_connect_closes_protocol_and_idle_task` | |
| `tests/test_androidtv_remote.py::test_parse_name_and_mac` | |
| `tests/test_androidtv_remote.py::test_parse_name_and_mac_without_a_common_name` | |
| `tests/test_androidtv_remote.py::test_voice_round_trip_through_the_facade` | |
| `tests/test_certificate_generator.py::test_certificate_matches_the_hostname` | |
| `tests/test_certificate_generator.py::test_key_is_a_usable_rsa_2048_key` | |
| `tests/test_certificate_generator.py::test_certificate_is_valid_for_about_ten_years` | |
| `tests/test_certificate_generator.py::test_modulus_hex_has_an_even_number_of_digits` | As: the modulus has 256 bytes. |
| `tests/test_certificate_generator.py::test_each_call_generates_a_new_key` | |

## Tests not ported

| Parent test | Reason |
|---|---|
| `tests/test_base.py::test_connection_lost_sets_on_con_lost` | asyncio glue. |
| `tests/test_base.py::test_send_message_without_transport_does_not_raise` | asyncio glue. |
| `tests/test_base.py::test_send_message_is_a_noop_when_closing` | Deliberate difference: a send after the end is an error. |
| `tests/test_remote.py::test_send_text_uses_the_focused_fields_counters` | Text input works differently here (design D19 of `protocol-crate`): the ids come from "start input" and "text changed", not from the parent's counters of misread messages. Own tests in `core/session.rs` (section 13). |
| `tests/test_remote.py::test_ime_show_request_updates_the_field_counter` | The TV's field 21 is the keyboard's visibility, not a batch edit with counters (design D19). |
| `tests/test_remote.py::test_ime_batch_edit_is_used_when_key_inject_has_no_counters` | The parent's counters of misread messages (design D19). |
| `tests/test_remote.py::test_send_key_command_dispatches_the_text_prefix` | No `text:` key prefix: text is its own request (design D19); the driver does not use text input (D-RP-6). |
| `tests/test_remote.py::test_send_text_builds_the_batch_edit` | A different batch edit: the whole text is replaced for the field's editor and the newest text id (design D19). |
| `tests/test_remote.py::test_send_text_rejects_empty_text` | An empty text is a valid "set text": it clears the field (design D19). |
| `tests/test_remote.py::test_unexpected_voice_begin_is_ignored` | Deliberate difference: a session nobody started is declined (`a_voice_session_nobody_started_is_declined`). |
| `tests/test_remote.py::test_send_key_command_accepts_directions` | Our API takes a typed direction. The same holds for the direction part of `test_send_key_command_rejects_unknown_names`. |
| `tests/test_remote.py::test_connection_lost_cancels_the_idle_disconnect_task` | asyncio task glue; our timer belongs to the task. |
| `tests/test_remote.py::test_close_cancels_the_idle_disconnect_task` | asyncio task glue; our timer belongs to the task. |
| `tests/test_remote.py::test_no_new_idle_task_once_the_transport_is_closing` | asyncio task glue; our timer belongs to the task. |
| `tests/test_voice_stream.py::test_context_manager_ends_the_session` | Python context manager; M5 ends sessions explicitly. |
| `tests/test_voice_stream.py::test_context_manager_ends_the_session_on_error` | Python context manager; M5 ends sessions explicitly. |
| `tests/test_androidtv_remote.py::test_send_key_command_forwards` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_send_text_forwards` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_start_voice_returns_a_stream` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_properties_are_none_before_connecting` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_properties_follow_the_protocol` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_callbacks_are_notified_until_removed` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_removing_an_unknown_callback_raises` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_disconnect_closes_the_protocol_and_stops_the_timer` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_disconnect_is_idempotent` | The parent's facade API. |
| `tests/test_androidtv_remote.py::test_disconnect_cancels_the_reconnect_task` | Reconnecting (D-RP-8): the crate does not reconnect. |
| `tests/test_androidtv_remote.py::test_keep_reconnecting_cancels_previous_reconnect_task` | Reconnecting (D-RP-8): the crate does not reconnect. |
| `tests/test_androidtv_remote.py::test_generate_cert_if_missing_creates_both_files` | Files: the driver stores identities (M3, M4). |
| `tests/test_androidtv_remote.py::test_generating_a_new_cert_invalidates_the_cached_context` | Files: the driver stores identities (M3, M4). |
| `tests/test_androidtv_remote.py::test_missing_certificate_raises_invalid_auth` | Files: the driver stores identities (M3, M4). |
| `tests/test_certificate_generator.py::test_generation_does_not_emit_deprecation_warnings` | Python only. |

## Deliberate differences

A sync keeps these differences; it does not undo them. The disposition or ADR that decided each
is in [`openspec/`](../../openspec/) and [`docs/adr/`](../../docs/adr/).

| Difference | Decided by |
|---|---|
| No reconnect loop; the crate reports the end and its reason. | D-RP-8, ADR 0003, ADR 0005 |
| `proto/polo.proto` is the maintainers' definition of the pairing channel: the payload is a `oneof`, the protocol version an `int32` without a default, `Status` has `STATUS_UNKNOWN` and the default `STATUS_OK`, and comments say what the TV accepts. The bytes are the parent's. | Design D20 of `protocol-crate`, ADR 0005 |
| Only a TLS alert of the TV before "remote start" means a rejected identity; the parent treats every `ssl.SSLError` as `InvalidAuth`. | D-RP-5, D-CL-7 (and design D8 of `protocol-crate`) |
| Frames of at most 256 KiB, a length prefix of at most 5 bytes; the parent has no limit. | D-RP-3 |
| No secret and no audio in the log; the parent logs every sent message, the pairing secret included. | D-RP-7 |
| Sends have results: a request after the end is an error; the parent drops it silently. | ADR 0002 (Consequences), ADR 0005 |
| A wrong code (`InvalidCode`), a code the TV refuses (`PairingRejected`) and a lost connection are told apart; the parent raises `InvalidAuth` or `ConnectionClosed` for several of them. | D-DP-3 |
| A write the TV does not take within 10 s ends the connection. | Design D10 of `protocol-crate` |
| Connecting has a 10 s limit up to "remote start". | ADR 0005 item 6 |
| A new identity's key is stored as PKCS#8; the parent writes PKCS#1. Both are read. | D-RP-2 |
| Text input after the maintainers' analysis of Android TV Remote Service 7.1: the focused field (editor id and input type not 0), its text with ids and the keyboard are reported; "set text" replaces the whole text for the field's editor and the newest text id in UTF-16 units; the field's action, or `KEYCODE_ENTER` without one; blind typing for the editor 0; the TV's placeholder package is not reported as an app. The parent sends one batch edit with counters read from messages it misreads (fields 20 and 21) and takes every package as the app. The driver does not use text input (D-RP-6). | Design D19 of `protocol-crate` |
| Loading an identity refuses a key that does not belong to the certificate; the parent only finds out in the TLS handshake, where it looks like a TV that refuses the identity. | Review of #216 |
| Voice by default as the analysis describes it: the audio format in "voice begin" (16 kHz by default), raw audio in field 31 in chunks of 200 bytes, no padding. The parent's way (no format, wrapped payloads of 8 to 20 KB) is kept as the legacy mode. | Design D6 of `protocol-crate`, after the maintainers' analysis of Android TV Remote Service 7.1 (2026-12-17) |
| Field 31 from the TV ends the voice session; the parent reads it as a payload and ignores it, so its session stays open until `end_voice()`. | Design D6 |
| A voice session nobody started is declined with "voice end"; the parent ignores it. | Design D6 |
| Push-to-talk (feature 16), on request and only where the TV offers it; the parent does not know the feature. | Design D6 |
| The TV's error is read as its code and reported by name; the parent reads a bool. | Design D6 |
| `remotemessage.proto` is the maintainers' full definition of the remote channel of Android TV Remote Service 7.1, not the parent's: one message type for each direction (`ClientMessage`, `ServerMessage`) instead of one `RemoteMessage`, proto2, and the parent's misreadings corrected (the table in `proto/NOTICE.md`). The field numbers of the messages the parent knows are the same. A sync compares the parent's definition with it; it does not take the parent's over. | Design D17 of `protocol-crate` |
| An app link can carry the request's other fields, on request: the app to open it in (`package_name`), the Play Store page when that app is missing (`redirect_to_play_store`) and the start of playback (`start_playback`), each left out when not asked for; `launch_app` sends the link alone as before. The parent sends only the link. | Design D21 of `protocol-crate` |
| The volume report carries the output device (id, type, name), the volume control and the minimum, with level, range and mute `None` when the TV leaves them out (it sends them only with variable control), and the crate sets the level or mute and steps the volume (`RemoteSetVolumeLevel`, `RemoteAdjustVolumeLevel`) for the output device the TV reported last; the parent reports level, maximum and mute, 0 and not muted when left out, and sends no volume request. | Design D18 of `protocol-crate` |
| The session is ready a settle time after "remote start" (100 ms by default, the caller's choice), not at it: a Chromecast HD ignores a key sent at once. The ported test `test_remote_start_updates_is_on_and_resolves_the_future` checks the power state at once and the ready report after the settle time. | Design D5 |
| The TV's `os_version` is kept as `DeviceInfo::os_version`, when the TV names Android as its operating system or names none; the parent does not read it. | Design D9 of `voice-by-support` |
