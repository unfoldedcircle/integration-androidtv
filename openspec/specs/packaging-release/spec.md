# packaging-release Specification

## Purpose

The driver is delivered in two ways: built into the firmware of the Remote, and as an archive a
user installs on a Remote as a custom integration. This capability defines the form of the
archive, how a release gets its version and its notes, and what a release must contain, so that
the Rust driver can be installed and updated in the same way.

## Requirements

### Requirement: The archive has the layout the Remote installs

A build SHALL produce a gzip-compressed tar archive with, at its top level: `driver.json`; the
directory `bin` with the executable `driver`; the directory `config` with the data files the
driver ships, such as device profiles, where they are files and not part of the executable;
`LICENSE`; and `version.txt` with the version of the build.

#### Scenario: Installing the archive

- **WHEN** a user uploads the archive to a Remote as a custom integration
- **THEN** the Remote installs it, starts `bin/driver`, and the driver finds its profiles

### Requirement: The archive runs on the Remote without anything else

The executable SHALL run on the Remote (Linux, 64-bit ARM) without a runtime, an interpreter or a
library that is not part of the archive or of the firmware.

#### Scenario: Fresh Remote

- **GIVEN** a Remote on which no custom integration was ever installed
- **WHEN** the archive is installed
- **THEN** the driver starts

### Requirement: The archive is named by version and architecture

The archive SHALL be named `uc-intg-androidtv-<version>-aarch64.tar.gz`, where `<version>` is the
version tag of a release (for example `v0.10.1`) or, for other builds, the description of the
commit relative to the last version tag. A release SHALL come with the file
`uc-intg-androidtv.hash` that holds the SHA-256 checksum of each archive.

#### Scenario: Release 0.10.1

- **WHEN** the tag `v0.10.1` is built
- **THEN** the release holds `uc-intg-androidtv-v0.10.1-aarch64.tar.gz` and `uc-intg-androidtv.hash` with its checksum

### Requirement: The archive does not collide with the built-in driver

The packaging SHALL set, in the `driver.json` of the archive, the driver identifier
`androidtv_custom` and the name `Android TV custom`, so that the archive and the driver built into
the firmware can be present on one Remote and a user can tell them apart. The `driver.json` of the
source SHALL stay a file a build can rewrite in this way; the firmware build sets its own values.

#### Scenario: Both installed

- **GIVEN** a Remote with the built-in Android TV driver
- **WHEN** the archive is installed
- **THEN** the Remote lists two integrations, `Android TV` and `Android TV custom`

### Requirement: A version has one source and a release checks it

The version of the driver SHALL follow Semantic Versioning and SHALL be stated in one place of the
source. A build for a version tag SHALL fail when the tag and the stated version differ. The
version in the metadata the driver presents SHALL be the stated version.

#### Scenario: Tag without a version change

- **GIVEN** the source states version `0.10.1`
- **WHEN** the tag `v0.11.0` is built
- **THEN** the build fails and nothing is released

### Requirement: The version fits what the Remote accepts

The version of an archive SHALL have at most 20 characters: the Remote refuses to install an
archive with a longer version. A build whose version is longer SHALL fail.

#### Scenario: Pre-release

- **WHEN** the version `0.20.0-alpha.12` is built
- **THEN** the build succeeds, the version has 15 characters

### Requirement: A version tag creates a release

A build for a version tag SHALL run the format check, the lint and the tests and, when they pass,
create a public release with the archive, the checksum file and release notes. A failing check
SHALL prevent the release.

#### Scenario: Tests fail

- **WHEN** a version tag is built and a test fails
- **THEN** no release is created

### Requirement: The main branch has a development build

Every change of the main branch SHALL replace one pre-release named "Development Build" (tag
`latest`) with a build of that state, whose archive name also carries the time of the build, so
that a fix can be tried before a release.

#### Scenario: Fix merged

- **WHEN** a fix is merged to the main branch
- **THEN** the pre-release `latest` holds an archive built from it, and the previous one is gone

### Requirement: Changes are recorded for users

Every change a user notices SHALL be recorded in `CHANGELOG.md` in the form of Keep a Changelog,
under "Unreleased" until it is released. Commit messages SHALL follow Conventional Commits; the
notes of a release are generated from them.

#### Scenario: New profile

- **WHEN** a pull request adds a device profile
- **THEN** it adds a line under "Unreleased" in `CHANGELOG.md`

### Requirement: Licences are stated

The driver SHALL be licensed under the Mozilla Public License 2.0, the archive SHALL hold the
licence text, and the repository SHALL list the third-party software a build contains with its
licences.

#### Scenario: New dependency

- **WHEN** a dependency is added
- **THEN** the list of third-party licences is updated with the same change
