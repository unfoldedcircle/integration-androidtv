# Traceability

Evidence for the requirements this change adds.

- "Reports" are the `atv-probe adb report` folders of five devices: a Sony BRAVIA XR-77A80J
  (Android 12), a Philips 48OLED806 (Android 11) and two Hisense U7 (Android 14) from #292, and
  the maintainers' SHIELD TV (Android 11) and onn 4K Pro (Android 14). They are not committed;
  the fixtures of the tests are made from them with invented titles, labels and app names.
- "AOSP" is the Android Open Source Project (Apache-2.0), read on the tags `android-11.0.0_r1`,
  `android-12.0.0_r1` and `android-14.0.0_r1`; no code is copied.
- The helper has run on a SHIELD TV (Android 11), an onn 4K Pro (Android 14) and three TV sets of
  testers (#292: Philips, Android 11; Sony, Android 12; Hisense, Android 14) since 2026-12-22.
  What a requirement of `adb-helper` says about a TV is checked by the device checks, tasks 8.x,
  which hold the results.

## adb-device-info

| Requirement | Evidence | Disposition |
|---|---|---|
| The app in front is read with the TV's wakefulness | Reports: `mResumedActivity:` on Android 11 and 12, `topResumedActivity=` on 14, `ResumedActivity:` and `mWakefulness=` on all five; `Display Power: state=ON` on Android 11 only. #292: a Hisense still named the last app as resumed in standby | new (design D3); device checks 8.1, 8.2 |
| Media sessions are read with state, position and title | Reports: the "Media button session" line, `state=3` on Android 11 and 12, `state=PLAYING(3)` on 14, `state=null`, `metadata: null`, custom actions with commas in the state line (Hisense), a playing video without a description (Sony), a second session listed first (SHIELD) | new (design D4); device check 8.1 |
| A position comes with what is needed to advance it | Reports: `position`, `updated` and `speed` in every state line; a live TV app with the time of day as its position (Philips). AOSP: `PlaybackState.getLastPositionUpdateTime` is the elapsed time since the start of the TV | new; the clock from `/proc/uptime` is not checked on a TV yet (design D4); device check 8.3 |
| The TV's inputs are listed with kind, port and state | Reports of the Sony, Philips and Hisense TVs: `inputMap`, `mHardwareList` with `type` and `hdmi_port`, `mHardwareInputIdMap`, `mHdmiDeviceList`; doubled hardware lists (Sony, Philips); four tuner inputs on one device (Sony); no hardware on the SHIELD and the onn. AOSP: `TvInputHardwareInfo` (the types), `TvInputInfo` (identifiers end in `/HW<device>` and `/HDMI<address><id>`) | new (design D5); device check 8.4 |
| The input being shown is reported | Reports: `sessionStateMap` with `inputId` and `mainSessionToken` while an input was shown on the Sony TV and a Hisense; no session and a `null` token with an app in front | new; seen on the Philips TV, too, since 2026-12-22 (design D5); device check 8.4 |
| The labels the user gave the inputs are read | AOSP: `TvInputSettings` inside `TvInputInfo.java`, the same text on Android 11, 12 and 14: the secure settings `tv_input_custom_labels` and `tv_input_hidden_inputs`, entries joined by `:`, an identifier and its label by `,`, each encoded by `Uri.encode`. The helper cannot read them: Android refuses the settings to a process that is no app (design, Phase 3) | new, added in phase 6 (design "Phase 6"); the form is from AOSP; two Sony TVs with Android 12 print it (#292, 2026-12-22 and 2026-12-26); device check 8.9 |
| The launcher's apps are listed | Reports of the SHIELD, the Sony and Philips TVs and the onn: `cmd package query-activities --brief` for the leanback launcher category | new (design D6); device check 8.1 |
| Output that is not recognised is told apart from nothing | The print forms differ between Android 11, 12 and 14 in the reports; a vendor or a later version can differ again | new (design D2) |
| Queries are fixed, read-only and bounded | ADR 0011 item 5; the largest output in the reports is 19 KiB (`dumpsys tv_input`, Philips) | new (design D2, Bounds) |
| The input of a connected device counts as that of its HDMI port | #292: a Hisense and a Sony TV name the input of the CEC device (`…/HDMI200004`, `…/HDMI34000B`) as the one shown, where the port (`…/HW3`, `…/HW4`) was asked for or in use | new, added 2026-12-22 (design D7, "Showing an input on Philips and Sony TVs") |
| The manufacturer and the model are read | Reports: `ro.product.manufacturer` is `TPV` on the Philips TV; the connection tells the model only | new, added 2026-12-22 (design D7) |
| An input is shown by its identifier | #292: the tester switched the inputs of both Hisense TVs with `am start -a android.intent.action.VIEW -d content://android.media.tv/passthrough/…`; the Android TV Remote protocol's input keys were ignored there. AOSP: `TvContract.buildChannelUriForPassthroughInput`. #49 (input keys ignored on Philips and Sony TVs) | new; the address works on Hisense and not on a Philips 48OLED806 (design D7); device check 8.5 |
| An input can be shown with the TV's own TV app or by the key of its port | As for the next row. ADR 0011 item 1: these keys are the only ones sent over ADB | new, added 2026-12-22 (design D7); device check 8.5 |
| An input is shown the way its TV needs | #292, #49 (2026-12-22): a Philips 48OLED806 shows an input only with `org.droidtv.playtv/.PlayTvActivity` named; the keys of HDMI 1 to 3 work over ADB on a Sony XR-77A80J, and so does `com.sony.dtv.tvx/.MainActivity`, from the home screen and from YouTube too (2026-12-23); on other TVs with inputs of MediaTek the activity of Philips does not exist, or the address alone works | new, added 2026-12-22 (design D7); device check 8.5 |
| The next way is tried only when nothing was started | #49: a TV without the activity answers "Activity class … does not exist". AOSP: `input keyevent` ends the same whether or not a key was taken | new, added 2026-12-22 (design D7) |
| An app is opened by its package | AOSP: the intent arguments of `am start` (`-n`, `-a`, `-c`), and `ActivityTaskSupervisor.resolveIntent`, which finds only activities with the category `DEFAULT` for a package alone; the onn 4K Pro: Kodi opened by its activity and not by its package; #59 (apps by package) | new; checked on the onn and a SHIELD TV (design D7); device check 8.6 |

## adb-helper

| Requirement | Evidence | Disposition |
|---|---|---|
| The helper is one file on the TV, written when it is missing | Reports: `/data/local/tmp` is writable for the shell user on all five; `adb-protocol` device check 8.5 (a file written on the SHIELD). AOSP: `DexPathList` loads a file that ends in `.dex`; `dalvik_system_DexFile.cc` exempts the shell user from the rule against writable dex files | new (design D15); device checks 8.7, 8.12 |
| The helper is started as one command and greets | Reports: `app_process` is there on all five, 32-bit only; `shell_v2` on all five. Android's `media` command up to version 10 and scrcpy's server are started the same way | new (design D8, D10); device check 8.7 |
| The helper only reads | ADR 0011 item 5, ADR 0012 item 2 | new (design D8, D20); reviewed in task 3.9 |
| The helper ends with its connection | AOSP: `daemon/shell_service.cpp` sends `SIGHUP` to the process of a command whose stream closed and closes its pipes. `adb-protocol` device check 8.8: a SHIELD resets an open connection about 11 minutes after standby. AOSP: `RemoteException.rethrowFromSystemServer` turns a dead system process into a `DeadSystemException` | new; the helper's own limit of 90 s covers a client that is gone unnoticed, and it exits with code 69 when Android's system process is gone (design D8); device checks 8.11, 8.12; the restart of the system process was seen on no device |
| The helper says what it can do, and a caller falls back | AOSP: `MediaSessionService.enforceMediaPermissions`; the shell package holds `STATUS_BAR_SERVICE` on Android 11, 12 and 14, `MEDIA_CONTENT_CONTROL` on 12 and 14, `REAL_GET_TASKS` on all three. A vendor's build may differ | new (design D9, D10, D15); device check 8.7 |
| Installed TV apps are listed with their names | #59 (the installed apps instead of a fixed list); the shell's list has no names (reports). AOSP: `PackageManager.queryIntentActivities`, `ResolveInfo.loadLabel` | new (design D10); device check 8.8 |
| The banner or icon of an app is delivered as a bounded image | The change `shield-apps` shows banners for a SHIELD; other TVs have no source for them. AOSP: `PackageManager.getActivityBanner`, `getApplicationBanner` | new; the sizes and the limit of 128 KiB are ours (design D11); device check 8.8 |
| Inputs are listed with their labels | Reports: `dumpsys tv_input` has no labels; the Sony TV's label showed only in its input app's media session. AOSP: `TvInputInfo.loadLabel`, `loadCustomLabel` (reads a secure setting) | new; the user's label may not be readable (design D9); device check 8.9 |
| The app in front is reported and its changes are pushed | AOSP: `ActivityManager.getRunningTasks`, allowed in full with `REAL_GET_TASKS`; `PowerManager.isInteractive`. The shell query costs 45 to 263 ms per program in the reports | new; a check on the TV once a second (design D13); device check 8.11 |
| Active media sessions are pushed with their metadata | Reports: the shell gives no duration, artist, album or artwork, and no title for a playing video on the Sony TV. AOSP: `MediaSessionManager.getActiveSessions`, `MediaController.Callback`, `MediaMetadata` | new (design D12); device check 8.10 |
| Events the caller does not take are bounded | ADR 0005 (stated bounds); the driver's rule that every buffer is bounded; `adb-protocol` design D6 (reading is the flow control of a stream). AOSP: a pipe holds 64 KiB, and the ADB service sends the next message of a stream only after the last one was acknowledged | new, added in phase 4 (design D15, "Phase 4", "Phase 5"); what the helper does on a TV while its client does not read is inferred and was not seen on a device; device check 8.10 |
| Artwork is named by a hash and delivered on request | AOSP: `MediaMetadata.getBitmap` for art, album art and display icon, and their address keys | new; fetched instead of pushed, 480 pixels and 128 KiB are ours (design D11); device check 8.10 |
| The helper's lines and images are bounded and checked | ADR 0005 (stated bounds); the driver's rule that every buffer is bounded | new (design D10, D11, Bounds) |
| Names and texts of the TV are checked and do not end the helper | Review of the change on 2026-12-22: the client ended the helper for a line the helper wrote for one app without a readable name. AOSP: a package name and a class name hold no white space, `/` or control character, but `ActivityInfo.name`, the identifier of an input and the texts of an app are what a vendor or an app set | new, added with the review fixes (design "Review fixes and records"); no TV with such a name is known |
| The end of the helper says what to do next | ADR 0003; `adb-protocol` requirement "The end of a connection says what to do next" | new (design D16) |
| Titles, labels and images are not logged | `adb-protocol` requirement "Nothing secret is logged" (the output of a command) | new; extended to the helper's lines (design D17) |
