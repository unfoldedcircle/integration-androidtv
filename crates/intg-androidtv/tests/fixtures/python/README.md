# Configuration directories of the Python driver

Invented configuration directories of the Python driver, one per historic form of its
`config.json` (design D13 of the OpenSpec change `device-store`). The import of the Rust driver is
tested against them (`tests/store.rs`).

Everything here is made up: the identifiers, the names, the addresses (`192.0.2.0/24`, reserved
for documentation) and the identities. **No file comes from a real installation.** Every
certificate has the subject `CN=fixture`.

| Directory | Python versions | What it holds |
|---|---|---|
| `v0.4-single` | 0.4.x | `id`, `name`, `address`; the shared identity `androidtv_remote_cert.pem`, `androidtv_remote_key.pem` |
| `v0.5-profiles` | 0.5.0 – 0.6.x | + `manufacturer`, `model`, `auth_error`; an identity per TV; two TVs, the second marked |
| `v0.7-cast` | 0.7.0 – 0.7.2 | + `use_chromecast`, `use_external_metadata` |
| `v0.7.3-volume` | 0.7.3 – 0.7.x | + `use_chromecast_volume`, `volume_step`; one written `5.0` |
| `v0.10-voice` | 0.8.0 – 0.10.1 | + `use_voice`: the TV of the spec scenario "Import of one TV" (address changed to `192.0.2.20`) and a second TV |
| `leftover-shared` | 0.5.0 and later | a TV with its own identity and leftover shared files: the TV keeps its own |
| `two-without-identity` | 0.4.x upgraded | two TVs without their own identity, the shared files: only the first TV takes them |
| `missing-and-broken` | 0.5.0 and later | a TV without identity files, a TV with an empty key file |
| `odd-entries` | any | an element without `id`, a number as element, `volume_step: "5"`, `backoff_max` |
| `damaged` | any | `config.json` cut off in the middle |

The Python driver writes `config.json` with `json.dump` (separators `", "` and `": "`, no line
break) and the keys in the PKCS#1 form (`BEGIN RSA PRIVATE KEY`) of `androidtvremote2`'s
certificate generator.

## How the identities were generated

Each identity is a fresh 2048-bit RSA key with a self-signed certificate, the key converted to
PKCS#1 as the Python driver writes it:

```shell
openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=fixture" \
    -keyout key8.pem -out androidtv_<id>_remote_cert.pem
openssl rsa -in key8.pem -traditional -out androidtv_<id>_remote_key.pem
rm key8.pem
```

The shared identity of the single-device versions is written to `androidtv_remote_cert.pem` and
`androidtv_remote_key.pem` the same way. In `missing-and-broken` the key file of the second TV
was emptied afterwards.

To check that no file came from elsewhere:

```shell
for c in */*_cert.pem; do openssl x509 -in "$c" -noout -subject; done   # subject=CN=fixture
head -qn1 */*_key.pem | sort | uniq -c                                   # BEGIN RSA PRIVATE KEY
```
