# Contributing

First off, thanks for taking the time to contribute!

Found a bug, typo, missing feature or a description that doesn't make sense or needs clarification?
Great, please let us know!

### Bug Reports :bug:

If you find a bug, please search for it first in the [Issues of this repository](https://github.com/unfoldedcircle/integration-androidtv/issues),
and also in our common [feature and bugtracker repository for Remote Two](https://github.com/unfoldedcircle/feature-and-bug-tracker/issues).
If it isn't already tracked, [create a new issue](https://github.com/unfoldedcircle/integration-androidtv/issues/new).

### New Features :bulb:

If you'd like to see or add new functionality to the library, describe the problem you want to solve in a
[new Issue](https://github.com/unfoldedcircle/integration-androidtv/issues/new).

### Pull Requests

**Any pull request needs to be reviewed and approved by the Unfolded Circle development team.**

We love contributions from everyone.

⚠️ If you plan to make substantial changes, we kindly ask you, that you please reach out to us first.  
Either by opening a feature request describing your proposed changes before submitting code, or by contacting us on
one of the other [feedback channels](#feedback-speech_balloon).

Since this software is being used on the embedded Remote Two/3 devices, we have to make sure it remains
compatible with the embedded runtime environment and runs smoothly.

Submitting pull requests for typos, formatting issues etc. are happily accepted and usually approved relatively quick.  

With that out of the way, here's the process of creating a pull request and making sure it passes the automated tests:

### Contributing Code :bulb:

1. Fork the repo.

2. Make your changes or enhancements (preferably on a feature-branch).

   Contributed code must be licensed under the [Mozilla Public License 2.0](https://choosealicense.com/licenses/mpl-2.0/),
   or a compatible license, if existing parts of other projects are reused (e.g. MIT licensed code).  
   It is required to add a boilerplate copyright notice to the top of each source file:

    ```
    //! {what the file is for}
    //!
    //! :copyright: (c) {year} {person OR org} <{email}>
    //! :license: MPL-2.0, see LICENSE for more details.
    ```

3. Make sure your changes are formatted, pass the lints, carry the header and document without
   warnings:
    ```shell
    cargo fmt --all -- --check
    cargo clippy --locked --all-targets -- -D warnings
    tools/check-headers.sh
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace
    ```

4. Make sure the tests still pass and add tests for new or changed logic.
    ```shell
    cargo test
    ```

   A change to a dependency is checked as well. A new dependency is agreed with us first; name it
   with its licence in the pull request.
    ```shell
    cargo deny --locked check licenses sources bans
    cargo about generate --locked --target aarch64-unknown-linux-musl \
        -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs
    ```
   - `cargo deny` refuses a licence that is not in `deny.toml`: check that the licence allows
     shipping the driver on the Remote. If it does, add it to `deny.toml` and `about.toml` and say
     which crate needs it; a copyleft licence such as the GPL is never added.
   - It refuses a banned crate such as `ring` or `openssl-sys`: the dependency brings a second
     cryptographic library ([ADR 0006](docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md)).
     Turn off the feature that brings it, or choose another dependency.
   - `THIRD-PARTY-LICENSES.md` is generated; commit it with the dependency change. CI fails when
     it is out of date.

5. Push to your fork.

6. Submit a pull request.

At this point we will review the PR and give constructive feedback.  
This is a time for discussion and improvements, and making the necessary changes will be required before we can
merge the contribution.

### Pre-releases of the Rust driver (maintainers)

Every change of `rust` builds an archive (workflow "Build"). A pre-release is made with a tag:

1. Set the version in `crates/intg-androidtv/Cargo.toml`, for example `0.20.0-alpha.1`
   (`0.20.0-alpha.N`, `-beta.N` or `-rc.N` until the cutover), run `cargo check` so `Cargo.lock`
   follows, and merge it into `rust`.
2. Tag that commit of `rust` with the same version and a `v`, and push the tag:
    ```shell
    git tag v0.20.0-alpha.1 <commit> && git push origin v0.20.0-alpha.1
    ```

The "Build" run of the tag fails when the tag is not the version of `Cargo.toml`, is not a
pre-release or is not on `rust`. Otherwise it publishes a GitHub pre-release with the archive and
`uc-intg-androidtv.hash`. `tools/build-version.sh v0.20.0-alpha.1` checks a tag before it is
pushed. `tools/git-tag.py` is the Python driver's and reads `driver.json`, not `Cargo.toml`.

### Feedback :speech_balloon:

There are a few different ways to provide feedback:

- [Create a new issue](https://github.com/unfoldedcircle/integration-androidtv/issues/new)
- [Reach out to us on Twitter](https://twitter.com/unfoldedcircle)
- [Visit our community forum](http://unfolded.community/)
- [Chat with us in our Discord channel](http://unfolded.chat/)
- [Send us a message on our website](https://unfoldedcircle.com/contact)
