# Spec Delta

## ADDED Requirements

### Requirement: A pre-release of the Rust driver installs next to the Python driver

Until the Rust driver replaces the Python driver, the packaging SHALL set, in the `driver.json` of
an archive of the Rust driver, the driver identifier `androidtv_rs` and the name `Android TV (Rust
preview)`, in place of the values for a custom archive. Its version SHALL be `0.20.0-alpha.N`,
`0.20.0-beta.N` or `0.20.0-rc.N`.

#### Scenario: Preview next to the Python driver

- **GIVEN** a Remote with the built-in Android TV driver and the custom archive of the Python driver
- **WHEN** the archive of the Rust driver is installed
- **THEN** the Remote lists a third integration, `Android TV (Rust preview)`, and the other two keep their TVs

#### Scenario: Version of a pre-release

- **WHEN** the version `0.20.0-alpha.1` is tagged on the Rust driver
- **THEN** the archive presents the version `0.20.0-alpha.1` and the identifier `androidtv_rs`

### Requirement: Every change of the Rust driver has an installable archive

Until the cutover, every change of the branch of the Rust driver SHALL be built into an archive
that a user can install, kept as a build artifact. A version tag of the Rust driver SHALL create
a pre-release with the archive and its checksum file, and SHALL NOT replace or change the
"Development Build" or the releases of the Python driver.

#### Scenario: A merged change

- **WHEN** a change is merged into the branch of the Rust driver
- **THEN** its build offers an archive to download, with a version that names the commit

#### Scenario: A pre-release tag

- **WHEN** the tag `v0.20.0-alpha.1` is pushed for the Rust driver
- **THEN** a pre-release `v0.20.0-alpha.1` holds its archive and checksum, and the pre-release `latest` of the Python driver is unchanged

### Requirement: A build checks the licences and sources of its dependencies

A build SHALL fail when a dependency of the driver has a licence that is not allowed for shipping
on the Remote, comes from a source that is not allowed, or is a crate the project bans, such as a
second cryptographic library. A dependency in more than one version SHALL be reported.

#### Scenario: A dependency under the GPL

- **WHEN** a change adds a dependency licensed under the GPL
- **THEN** the build fails and names the dependency and its licence

#### Scenario: A second cryptographic library

- **WHEN** a change adds a dependency that builds a second TLS cryptographic library into the driver
- **THEN** the build fails and names the crate that brings it

### Requirement: The archive lists the third-party licences

A build SHALL generate the list of the third-party software it contains, with each licence, from
the dependencies it actually builds, and the archive SHALL hold that list next to `LICENSE`.

#### Scenario: A new dependency

- **WHEN** a dependency is added and the archive is built
- **THEN** the list in the archive names it with its licence, without a manual step
