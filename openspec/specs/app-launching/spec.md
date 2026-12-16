# app-launching Specification

## Purpose

Users start apps on the TV from the Remote and see which app is in the foreground. The remote
protocol can open a link and reports the package identifier of the foreground app, but it cannot
list the installed apps. This capability defines the list of apps the driver offers, how a
selected source is turned into something the TV can open, and how a package identifier becomes a
name a user recognises.

## Requirements

### Requirement: The entity offers a list of apps as sources

The media-player entity SHALL report as `source_list` the names of the apps the driver knows a
link for, in the order of the table of built-in apps. The list SHALL be the same for every TV and
SHALL NOT depend on which apps are installed.

#### Scenario: Source list

- **GIVEN** a connected TV
- **WHEN** the Remote reads the entity
- **THEN** `source_list` starts with `YouTube`, `Prime Video`, `Plex`, `Netflix`

#### Scenario: App not installed

- **GIVEN** a TV without the Plex app
- **WHEN** the Remote reads the entity
- **THEN** `source_list` still holds `Plex`

### Requirement: Built-in apps

The driver SHALL know the apps of the table below by name and SHALL open the link the table
holds for an app when that app is selected as a source.

#### Scenario: Every built-in app

- **WHEN** the Remote selects a source by a name in the left column
- **THEN** the TV is asked to open the link in the right column

| Name | Link |
|---|---|
| YouTube | `https://www.youtube.com` |
| Prime Video | `https://app.primevideo.com` |
| Plex | `plex://` |
| Netflix | `netflix://` |
| HBO Max | `https://play.hbomax.com` |
| Max | `https://play.max.com` |
| Emby | `embyatv://tv.emby.embyatv/startapp` |
| Disney+ | `https://www.disneyplus.com` |
| Apple TV | `https://tv.apple.com` |
| Spotify | `spotify://` |
| Ziggo | `ziggogo://` |
| Videoland | `videoland-v2://` |
| Steam Link | `steamlink://` |
| Waipu TV | `waipu://tv` |
| Magenta TV | `atv://de.telekom.magentatv` |
| Zattoo | `zattoo://zattoo.com` |
| Pluto TV | `https://pluto.tv/` |
| ARD Mediathek | `https://www.ardmediathek.de/` |
| ZDF Mediathek | `https://www.zdf.de/filme` |
| Kodi | `market://launch?id=org.xbmc.kodi` |
| 1und1 | `1und1tv://1und1.tv` |
| ARTE | `arte://display` |
| Google Play Store | `https://play.google.com/store/` |
| DVB-C/T/S | `market://launch?id=org.droidtv.playtv` |
| ATV Inputs | `market://launch?id=org.droidtv.channels` |
| ATV PlayFI | `market://launch?id=com.phorus.playfi.tv` |
| ATV Now on TV | `market://launch?id=org.droidtv.nettvrecommender` |
| ATV Media | `market://launch?id=org.droidtv.contentexplorer` |
| ATV Browser | `market://launch?id=com.vewd.core.browserui` |
| Quickline TV | `market://launch?id=ch.quickline.tv.uhd` |
| myCANAL | `market://launch?id=com.canal.android.canal` |

#### Scenario: Netflix

- **WHEN** the Remote selects the source `Netflix`
- **THEN** the TV is asked to open `netflix://`

### Requirement: A selected source is resolved in a fixed order

For `select_source` the driver SHALL compare the source with the names of the built-in apps and,
on a match, ask the TV to open the link of that app. Otherwise it SHALL compare the source with
the names of the TV inputs and, on a match, send the key of that input. Otherwise it SHALL ask
the TV to open the source as it was given. Names SHALL match regardless of case.

#### Scenario: Built-in app

- **WHEN** the Remote selects the source `Disney+`
- **THEN** the TV is asked to open `https://www.disneyplus.com`

#### Scenario: Input

- **WHEN** the Remote selects the source `HDMI 2`
- **THEN** one short press of `KEYCODE_TV_INPUT_HDMI_2` is sent

#### Scenario: Different case

- **WHEN** the Remote selects the source `netflix`
- **THEN** the TV is asked to open `netflix://`

#### Scenario: A button stored with an earlier name

- **GIVEN** a button that selects the source `Youtube`, stored with the Python driver
- **WHEN** the user presses it
- **THEN** the TV is asked to open `https://www.youtube.com`

### Requirement: Any link or package identifier can be opened

A source that is neither a built-in app nor an input SHALL be passed to the TV unchanged, so that
a user can start any app by a link the app handles or by its package identifier. The driver
SHALL NOT check whether the TV can open it.

#### Scenario: Package identifier

- **WHEN** the Remote selects the source `org.jellyfin.androidtv`
- **THEN** the TV is asked to open `org.jellyfin.androidtv`

#### Scenario: Deep link

- **WHEN** the Remote selects the source `https://www.netflix.com/title/80057281`
- **THEN** the TV is asked to open that link

### Requirement: TV inputs can be selected by name

The driver SHALL send the key of a TV input when the input is selected as a source by one of
the names of the table below. The inputs SHALL NOT be part of `source_list`.

#### Scenario: Every input

- **WHEN** the Remote selects a source by a name in the left column
- **THEN** one short press of the key in the right column is sent

| Name | Key |
|---|---|
| HDMI 1 to HDMI 4 | `KEYCODE_TV_INPUT_HDMI_1` to `KEYCODE_TV_INPUT_HDMI_4` |
| Toggle Antenna / Cable | `KEYCODE_TV_ANTENNA_CABLE` |
| Toggle Network | `KEYCODE_TV_NETWORK` |
| Satellite | `KEYCODE_TV_SATELLITE` |
| Analog TV | `KEYCODE_TV_TERRESTRIAL_ANALOG` |
| Digital TV | `KEYCODE_TV_TERRESTRIAL_DIGITAL` |
| Composite 1, Composite 2 | `KEYCODE_TV_INPUT_COMPOSITE_1`, `KEYCODE_TV_INPUT_COMPOSITE_2` |
| Component 1, Component 2 | `KEYCODE_TV_INPUT_COMPONENT_1`, `KEYCODE_TV_INPUT_COMPONENT_2` |
| VGA 1 | `KEYCODE_TV_INPUT_VGA_1` |

#### Scenario: Satellite

- **WHEN** the Remote selects the source `Satellite`
- **THEN** one short press of `KEYCODE_TV_SATELLITE` is sent

### Requirement: The result of a selection tells whether it was sent

The driver SHALL answer `select_source` with "ok" when the request was handed to the connection
to the TV, and as the `command-mapping` capability defines for any command when there is no
usable connection or the TV no longer accepts the pairing. "ok" SHALL NOT mean that the app
started: the TV does not confirm it.

#### Scenario: Unknown link

- **GIVEN** the driver is connected to the TV
- **WHEN** the Remote selects the source `nosuchapp://`
- **THEN** the result is "ok" and the foreground app does not change

#### Scenario: Not connected

- **GIVEN** the driver is not connected to the TV
- **WHEN** the Remote selects the source `Netflix`
- **THEN** the result is "service unavailable"

### Requirement: The foreground app is reported as the source

Whenever the TV reports the app in the foreground, the driver SHALL report it as `source`. This
includes apps that were not started through the driver.

#### Scenario: App started with the TV's own remote

- **GIVEN** the driver is connected and the home screen is in the foreground
- **WHEN** the user starts Netflix with another remote
- **THEN** the entity reports the source `Netflix`

### Requirement: The foreground app is named in a fixed order

The driver SHALL name the foreground app by the first that applies: the name the table of known
package identifiers holds for its identifier; the name of the first entry of the table of name
parts that is contained in its identifier; the name found on the internet, as the `app-metadata`
capability defines; the package identifier itself.

#### Scenario: Known identifier

- **WHEN** the TV reports `com.netflix.ninja` as the foreground app
- **THEN** the source is `Netflix`

#### Scenario: Name part

- **WHEN** the TV reports `com.plexapp.android` as the foreground app
- **THEN** the source is `Plex`

#### Scenario: Unknown app

- **GIVEN** a TV without the option for app names from the internet
- **WHEN** the TV reports `com.example.unknown` as the foreground app
- **THEN** the source is `com.example.unknown`

### Requirement: A foreground app of the source list has the name of the list

When the foreground app is one of the apps of the source list, the reported `source` SHALL be
written exactly as in `source_list`, so that the Remote can mark the running app in the list. The
tables of this capability hold the names in that form.

#### Scenario: YouTube runs

- **WHEN** the TV reports `com.google.android.youtube.tv` as the foreground app
- **THEN** `source` is `YouTube`, as written in `source_list`

#### Scenario: Ziggo runs

- **WHEN** the TV reports `com.ziggo.tv` as the foreground app
- **THEN** `source` is `Ziggo`, as written in `source_list`

### Requirement: Known package identifiers

The driver SHALL name the apps of the table below by their package identifier.

#### Scenario: Every known identifier

- **WHEN** the TV reports a package identifier of the left column as the foreground app
- **THEN** the source is the name in the right column

| Package identifier | Name |
|---|---|
| `com.google.android.backdrop`, `com.google.android.apps.tv.dreamx` | Backdrop Daydream |
| `com.android.systemui`, `com.google.android.tvlauncher`, `com.google.android.apps.tv.launcherx` | Android TV |
| `com.google.android.katniss` | Google app |
| `com.google.android.gms` | Google Play services |
| `com.android.vending` | Google Play Store |
| `com.android.tv.settings` | Settings |
| `com.spotify.tv.android` | Spotify |
| `com.cbs.ca` | Paramount+ |
| `com.apple.android.music` | Apple Music |
| `com.apple.atve.androidtv.appletv` | Apple TV |
| `net.init7.tv` | TV7 |
| `com.zattoo.player` | Zattoo |
| `com.swisscom.tv2` | Swisscom blue TV |
| `ch.srgssr.playsuisse.tv` | Play Suisse |
| `ch.srf.mobile.srfplayer` | Play SRF |
| `com.nousguide.android.rbtv` | Red Bull TV |
| `tv.arte.plus7` | ARTE |
| `com.google.android.videos` | Google TV |
| `tv.wuaki` | Rakuten TV |
| `homedia.sky.sport` | SKY |
| `com.teamsmart.videomanager.tv` | SmartTube |
| `com.nathnetwork.supersmart` | SuperSmart |
| `nl.rtl.videoland.v2` | Videoland |
| `com.disney.disneyplus` | Disney+ |
| `com.netflix.ninja` | Netflix |
| `org.jellyfin.androidtv` | Jellyfin |
| `com.discovery.dplay` | discovery+ |
| `com.talpa.kijk` | KIJK |
| `nl.newfaithnetwork.app` | New Faith Network |
| `nl.uitzendinggemist` | NPO Start |
| `com.valvesoftware.steamlink` | Steam Link |
| `org.videolan.vlc` | VLC |
| `com.ziggo.tv` | Ziggo |
| `com.hbo.hbonow` | HBO Max |
| `com.wbd.stream` | Max |
| `de.swr.avp.ard.tv` | ARD Mediathek |
| `com.zdf.android.mediathek` | ZDF Mediathek |
| `de.exaring.waipu` | Waipu TV |
| `de.telekom.magentatv.tv` | Magenta TV |
| `tv.pluto.android` | Pluto TV |
| `com.nvidia.ota` | System upgrade |
| `org.droidtv.playtv` | DVB-C/T/S |
| `ch.quickline.tv.uhd` | Quickline TV |

#### Scenario: SmartTube

- **WHEN** the TV reports `com.teamsmart.videomanager.tv` as the foreground app
- **THEN** the source is `SmartTube`, not `YouTube`

### Requirement: Known name parts

For a package identifier that is not in the table of known identifiers, the driver SHALL try the
parts of the table below from the top and use the name of the first part the identifier contains.

#### Scenario: Every name part

- **WHEN** the TV reports a package identifier that is not a known identifier and contains a part of the left column
- **THEN** the source is the name in the right column of the first such part from the top

| Part of the identifier | Name |
|---|---|
| `youtube` | YouTube |
| `videomanager` | YouTube |
| `amazonvideo` | Prime Video |
| `apple` | Apple TV |
| `plex` | Plex |
| `kodi` | Kodi |
| `emby` | Emby |
| `dune` | Dune HD |
| `einsundeins` | 1und1 |

#### Scenario: YouTube variants

- **WHEN** the TV reports `com.google.android.youtube.tv` or `com.google.android.youtube.tvmusic`
- **THEN** the source is `YouTube`

### Requirement: Home screen and screensaver are recognised

The driver SHALL treat `com.android.systemui`, `com.google.android.tvlauncher`,
`com.google.android.apps.tv.launcherx` and `com.spocky.projengmenu` as the home screen, and
`com.google.android.backdrop` and `com.google.android.apps.tv.dreamx` as the screensaver. The
effect on state and media information is defined by the `media-player-entity` capability.

#### Scenario: Google TV home screen

- **WHEN** the TV reports `com.google.android.apps.tv.launcherx` as the foreground app
- **THEN** the source is `Android TV` and the entity is handled as showing the home screen

#### Scenario: Other launcher

- **WHEN** the TV reports `com.spocky.projengmenu` as the foreground app
- **THEN** the entity is handled as showing the home screen
