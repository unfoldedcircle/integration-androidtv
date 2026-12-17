# ADR 0009 — The device task sequences the key presses of a TV

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-17                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0002, ADR 0003, ADR 0005; change `remote-entity` (M3d) design D6, D7, D9; PR 90, #91, #98; core-api draft `feat/remote-press-and-hold`; integration-rust-sdk#170; SDK specs `device-lifecycle`, `entity-commands` (`b4295f0`) |

## Context

The remote entity (M3d) sends commands that take time: repetitions with a pause, sequences, and
holds, which are a native long press of the protocol (`START_LONG`, then `END_LONG`). The
media-player entity has the same in small: a `LONG` profile action holds a key for 0.8 s. And a
button the user holds on the Remote is a long press of unknown length: the core and the UI send
it as `send_cmd` with `press: true` and `stop_send` to an entity with the `stop_send` feature, and
the SDK will deliver it as one `Hold` and exactly one `Release` (integration-rust-sdk#170).

Three things make it unsafe to let an entity's command handler carry out such a command:

- The SDK drops a handler that is not done within the command timeout (10 s, counted from the
  command's arrival, waiting included). A handler dropped between `START_LONG` and `END_LONG`
  leaves a key held on the TV.
- The SDK runs the commands of one device one at a time. While a handler waits through a run, the
  next commands of the TV queue behind it; a held button of the Remote, which sends the same
  `send_cmd` again and again, then makes the TV act long after the button was let go. This
  stopped PR 90.
- The connection can end, and a Remote can leave, in the middle of a run. Only the device task
  of the TV (ADR 0003) knows that, and only it can send the end of a long press before it closes
  the session.

## Decision

1. **Every command of a TV passes one sequencer in the TV's device task**, whatever entity sent
   it. A command is a run: steps to send (M3a's `Command`, a key with a direction or a link) and
   waits between them, planned completely by the entity before anything is sent. A held button
   is a run whose long press has no planned end; the SDK's `Hold` starts it and its `Release`,
   whatever the reason, ends it.
2. **The sequencer is pure**, like the machine and the reducer of ADR 0003: runs, results and the
   time in; the steps to send, the answers and its next deadline out. The device task routes and
   executes; it holds no policy. Each step still passes the machine's gate, which decides "sent",
   "not connected" or "needs pairing" (ADR 0003 item 1).
3. **One run at a time per TV, in arrival order.** A run is answered when its first step was
   handed over or when its last was, as the entity asks; the Integration API asks for the first
   for a `send_cmd` with `repeat` over 2. Exceptions to the order, each from the API's rules: a
   `send_cmd` identical to the active one resets its remaining repetitions, at its pace; a
   `stop_send` without a held button ends what is left of the entity's active run; and any
   command that arrives during a held button ends the hold first, so that nothing waits behind a
   hold of unknown length.
4. **A started long press is ended by the device task, never by a handler.** The end is sent
   when a planned hold time is over, at a `Release`, when another command ends a hold, and
   whenever the task closes a session on purpose (no Remote uses the TV, the TV is removed,
   shutdown), before the session is closed. After a lost connection nothing of a run is sent
   again. The SDK's stop conditions (keep-alive limit, Remote gone) are a second line, not the
   only one.
5. **Entity handlers do not sleep between key presses.** A command that needs more than one step
   in time is a run.

### Alternatives considered

- **The handler carries out its command**, step by step with sleeps. Rejected: the three reasons
  above.
- **A runner per entity** outside the device task. Rejected: it does not see that the connection
  ends or that the Remote left, cannot order the remote's commands with the media player's, and
  needs a second channel to the session.
- **The sequencer inside the connection machine.** Rejected: the machine decides about
  connections; timed runs are a separate concern with their own deadline. They meet at the gate
  only.
- **A new command stops the running one** (the Apple TV Rust rewrite). Rejected: activities send
  their next step when the answer arrives and would cut every repeated command short.

## Consequences

**Positive**

- No path leaves a key held while the connection is open; this is a property test of the
  sequencer and the task.
- A held button no longer makes the TV act on for seconds: identical commands replace each other.
- Both ways a Remote holds a button fit one structure: the API's repeat mode (identical
  `send_cmd` resetting each other, ended by `stop_send`), which the activity screen sends, and
  the SDK's `Hold`/`Release` from the remote screen and page buttons.
- Timing is tested without a network or sleeps, with tables of events and times.

**Negative / costs**

- A long repetition is answered "ok" when its first press was sent; a later failure is only
  logged.
- A command of the media-player entity can wait behind a remote run, up to its bound (8 s).
- The device task of M3a gains an input and a step in its `Stop` executor; M3c's `LONG` should
  move to a run to get the same guarantee.
