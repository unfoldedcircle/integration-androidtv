# Spec Delta

## MODIFIED Requirements

### Requirement: Every text for a user is available in every language of the Remote

Every text of the driver that a user reads — the description of the driver, the introduction and
all texts of the setup, and the names the driver gives to entities — SHALL be offered in every
language the SDK's standard setup offers. English SHALL be used only for a text of a language
that the Remote or the SDK adds later, until the next release of the driver.

#### Scenario: Any language of the Remote

- **GIVEN** the Remote is set to any language the SDK's standard setup offers, currently Danish, German (Germany and Switzerland), English, Spanish, Finnish, French, Hungarian, Italian, Dutch, Norwegian, Polish, Portuguese, Slovak or Swedish
- **WHEN** the Remote shows the driver and its setup
- **THEN** description, introduction and setup are shown in that language, with no text in English

#### Scenario: Missing translation

- **GIVEN** the Remote and the SDK offer a language the driver's release does not have yet
- **WHEN** the Remote shows a text of the driver
- **THEN** the English text is shown, and the next release of the driver has the text in that language
