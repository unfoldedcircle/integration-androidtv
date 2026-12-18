# Traceability

Evidence for the requirements this change adds. The openHAB binding is
`bundles/org.openhab.binding.androidtv` of openhab-addons at commit `c4b5f93e` (2026-12-18,
EPL-2.0), package `internal/protocol/shieldtv`; its files are named without that path. "The
analysis" is the maintainers' analysis of the SHIELD remote service (2026-12-18), which is not
published. Nothing here has been tested by us on a SHIELD yet; the device checks are tasks 8.x.

## shield-protocol

| Requirement | Evidence | Disposition |
|---|---|---|
| The SHIELD's service is reached over TLS on port 8987 | binding: `ShieldTVConnectionManager.java` (port 8987, TLS, any server certificate, a key store with the issued identity); the analysis (mDNS type and TXT records, the server certificate, a client certificate requested but not required) | new; the fingerprint is reported for the owner (design D5, D11); device check 8.1 |
| Every message is one write, and a long one is announced | the analysis (the SHIELD reads each chunk as a message, announcements over 2048 bytes); binding: `ShieldTVRequest.java` (each message sent as one write) | new (design D3) |
| Received messages are found however the reads are cut | the analysis (the SHIELD announces its own messages over 2048 bytes to a client that announces framing); binding: `ShieldTVMessageParser.java` (splits at the closing service number, ignores announcements) | new; the decoder does not depend on reads (design D3); device check 8.3 |
| A session starts with a greeting | binding: `ShieldTVRequest.loginRequest` (the greeting), `ShieldTVMessageParser.java` (the access level answer, logged as "hostname"); the analysis (levels, the services allowed before authorisation, the connection closed for others) | new (design D4) |
| Only offered services are used | the analysis (a message for a service that is not running closes the connection; the offered services in the access level answer; four services not running on the SHIELDs seen so far) | new (design D4); device check 8.1 |
| Pairing shows a code on the TV and returns the identity | binding: `ShieldTVRequest.pinRequest`, `ShieldTVMessageParser.java` (certificate reply with private key and certificate), `ShieldTVConnectionManager.setKeys`; the analysis (PKCS#8 and X.509 DER, authorised without reconnect, the identifier as the key of the stored certificate) | new; a random identifier per installation instead of the binding's fixed one (design D5); device checks 8.2, 8.6 |
| A failed code can be retried | binding: `ShieldTVMessageParser.java` (the wrong-code answer, logged as an unknown payload); the analysis (expired and replaced codes reported to a client that announces it; a new request makes a new code) | new (design D5); device check 8.2 |
| An identity the SHIELD no longer knows is told apart | the analysis (access level none for an unknown certificate; a factory reset replaces the device identifier and the server certificate) | new (design D9) |
| Host information is available before pairing | binding: `ShieldTVConnectionManager.java` (the request after login), `ShieldTVMessageParser.java` (name, address, device identifier, ABIs); the analysis (allowed before pairing) | new (design D7); device check 8.1 |
| Installed apps are listed | binding: `ShieldTVConnectionManager.java` (the list request), `ShieldTVMessageParser.java` (name, package, banner address; duplicates; the home screen missing); the analysis (fields, no answer for an empty list, banner server) | new (design D6); device check 8.3 |
| An app is launched by its package with a result | binding: `ShieldTVRequest.startApp`, `ShieldTVConstants.APP_START_SUCCESS`, `APP_START_FAILED`; the analysis (the result values, wake before launch) | new (design D6); device check 8.5 |
| Installed, updated and removed apps are reported | binding: `ShieldTVMessageParser.java` ("individual app update ignored"); the analysis (reports to a client that announces the apps service) | new (design D6); device check 8.4 |
| A silent connection counts as lost | binding: `ShieldTVRequest.keepAlive`, `ShieldTVConstants.KEEPALIVE_REPLY` (a round-trip message, echoed); the analysis (no keep-alive and no idle close by the SHIELD) | new; 5 s and 16 s as in the Android TV Remote session (design D8); device check 8.4 |
| Received messages are bounded | — | new (design D3, Bounds) |
| Nothing secret is logged | the living spec `androidtv-remote-protocol` (the same rule for the Android TV Remote protocol); binding: `ShieldTVMessageParser.java` logs the private key at trace level | new; the binding's behaviour is not taken over (design D10) |
