# Spec Delta

## MODIFIED Requirements

### Requirement: The icon of the app is shown while there is no artwork

With the option enabled, `media_image_url` SHALL be the icon of the app in the foreground while
there is no image of the played media. The icon SHALL be served to the Remote by the driver, in
the form and size the SDK chooses for artwork, so that the Remote does not need access to the
internet. Without an icon the image SHALL be the Android TV image of the driver. A kept image of the
app from a SHIELD (`shield-apps`) or over ADB (`adb-mode`) comes before the icon.

#### Scenario: App with an icon

- **GIVEN** a TV with the option and no media information
- **WHEN** an app comes to the foreground whose icon was found
- **THEN** `media_image_url` shows the icon, served by the driver

#### Scenario: App not in the store

- **GIVEN** a TV with the option
- **WHEN** an app comes to the foreground that the store does not know
- **THEN** the source is the package identifier and the image is the Android TV image of the driver

#### Scenario: A SHIELD's banner first

- **GIVEN** a SHIELD paired for its apps with the option, a kept banner of Netflix and a found icon of Netflix
- **WHEN** Netflix comes to the foreground without media information
- **THEN** `media_image_url` shows the banner

#### Scenario: An image from ADB first

- **GIVEN** a TV with ADB and the option, a kept image of Netflix from the TV and a found icon of Netflix
- **WHEN** Netflix comes to the foreground without media information
- **THEN** `media_image_url` shows the image from the TV
