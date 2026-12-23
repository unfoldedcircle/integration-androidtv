# Spec Delta

## Purpose

What a TV tells and does through commands of its ADB shell, without a program of the client on the
TV: the app in front, the media sessions, the inputs and the launcher's apps are read, an input is
shown and an app is opened.

## ADDED Requirements

### Requirement: The app in front is read with the TV's wakefulness

The client SHALL read the activity in front, as package and activity, and the TV's wakefulness
(awake, dreaming, dozing, asleep) with one command of the shell. It SHALL read the activity from
the print forms of Android 11, 12 and 14. It SHALL report the activity as the TV prints it, also
when the TV is not awake, together with the wakefulness, so that its caller shows an app only
while the TV is awake or dreaming.

#### Scenario: The form of Android 11 and 12

- **WHEN** the TV prints the resumed activity as `mResumedActivity: ActivityRecord{…}` and
  `ResumedActivity: ActivityRecord{…}`
- **THEN** the package and the activity of that record are reported

#### Scenario: The form of Android 14

- **WHEN** the TV prints the resumed activity as `topResumedActivity=ActivityRecord{…}`
- **THEN** the package and the activity of that record are reported

#### Scenario: A short activity name

- **WHEN** the record names the activity as `<package>/.MainActivity`
- **THEN** the activity is reported with the package in front of it

#### Scenario: The TV is in standby

- **WHEN** the TV prints the wakefulness `Asleep` and still names a resumed activity
- **THEN** that activity is reported together with the wakefulness asleep

### Requirement: Media sessions are read with state, position and title

The client SHALL read the TV's media sessions with one command of the shell: per session its
package, whether it is active, its playback state, its position, and its title and subtitle where
the TV prints them. It SHALL read the state as a number and as a name with a number. It SHALL mark
the session the TV sends media keys to, and SHALL keep the TV's order. A session without a state
or without metadata SHALL be reported as such.

#### Scenario: A state as a number

- **WHEN** a session prints `state=PlaybackState {state=3, position=1870, …}`
- **THEN** its state is 3 (playing) and its position is 1870 ms

#### Scenario: A state as a name

- **WHEN** a session prints `state=PlaybackState {state=PAUSED(2), …}`
- **THEN** its state is 2 (paused)

#### Scenario: A session without state and metadata

- **WHEN** a session prints `state=null` and `metadata: null`
- **THEN** it is reported without a state, a position and a title

#### Scenario: The session of the media keys is not the first

- **WHEN** the TV names a session as its media button session and lists another one before it
- **THEN** both are reported in the TV's order and the named one is marked

#### Scenario: Text of an app in the state line

- **WHEN** a session's state line holds names of custom actions with commas and brackets
- **THEN** state, position, speed and update time are read as the TV printed them

### Requirement: A position comes with what is needed to advance it

The client SHALL report a position together with the time the app set it and the playback speed,
and SHALL report the TV's clock at the time of the query, so that its caller can work out the
position now. A position that is negative, or longer than 24 hours, SHALL be reported as unknown.

#### Scenario: A playing session

- **WHEN** a session set the position 60 000 ms at the TV's time 1 000 000 ms with speed 1.0, and
  the TV's clock at the query is 1 030 000 ms
- **THEN** the position now is worked out as 90 000 ms

#### Scenario: A position that is the time of day

- **WHEN** a live TV app reports a position of 1 800 000 000 000 ms
- **THEN** the position is reported as unknown

#### Scenario: The TV's clock cannot be read

- **WHEN** the TV does not print its clock
- **THEN** the sessions are reported without a clock, and their positions as the apps set them

### Requirement: The TV's inputs are listed with kind, port and state

The client SHALL list the TV's inputs with one command of the shell: per input its identifier, the
package it belongs to, its kind (HDMI, tuner, composite, S-Video, SCART, component, VGA, DVI,
DisplayPort, the input of an HDMI-CEC device, or an app's input), the number of its HDMI port, its
connection state, and the name of a device connected by HDMI-CEC to that port.

#### Scenario: A TV with four HDMI inputs

- **WHEN** the TV lists four inputs whose hardware is of the HDMI type with the ports 1 to 4
- **THEN** each is reported as HDMI with its port

#### Scenario: Several inputs of one hardware device

- **WHEN** four tuner inputs end in `/HW0` and the TV's map names one of them for device 0
- **THEN** all four are reported as tuners

#### Scenario: The hardware list holds every device twice

- **WHEN** the TV lists every hardware device a second time under a further number
- **THEN** each input is reported once, with the kind of the device it names

#### Scenario: A device connected by HDMI-CEC

- **WHEN** the TV lists a CEC device with a name on port 3
- **THEN** the HDMI input of port 3 is reported with that name

#### Scenario: A streaming box

- **WHEN** the TV lists only inputs of apps and no hardware
- **THEN** every input is reported as an app's input

### Requirement: The input being shown is reported

The client SHALL report, with the list of inputs, the identifier of the input the TV shows, and
none while an app or the home screen is in front.

#### Scenario: An HDMI input is shown

- **WHEN** the TV's main session is the session of an HDMI input
- **THEN** that input's identifier is reported as the input being shown

#### Scenario: An app is in front

- **WHEN** the TV has no main session
- **THEN** no input is reported as shown

### Requirement: The input of a connected device counts as that of its HDMI port

The client SHALL tell whether the TV shows a given input. When the TV names the input of a device
connected by HDMI-CEC as the one shown, the input of the HDMI port the device is connected to SHALL
count as shown, and the other way round. The inputs of two devices at one port SHALL be two inputs.
While no input is reported as shown, the answer SHALL be that it is not known.

#### Scenario: The TV names the device behind the port

- **WHEN** the caller asks for the input of HDMI 2, `…/HW3`, and the TV reports `…/HDMI200004` as
  the one shown
- **THEN** the input of HDMI 2 is told as shown

#### Scenario: Another port

- **WHEN** the caller asks for the input of HDMI 1 and the TV reports `…/HDMI200004`
- **THEN** the input of HDMI 1 is told as not shown

### Requirement: The manufacturer and the model are read

The client SHALL read the TV's manufacturer and model with one command of the shell. A value the TV
does not have SHALL be reported as unknown.

#### Scenario: A Philips TV

- **WHEN** the TV prints the manufacturer `TPV` and the model `2021/22 Philips UHD Android TV`
- **THEN** both are reported as printed

### Requirement: The labels the user gave the inputs are read

The client SHALL read, with one command of the shell, the labels the user gave the TV's inputs and
the inputs the user hid, each by the input's identifier. It SHALL report a setting the TV does not
print in the known form as not recognised, told apart from a user who set nothing.

#### Scenario: An input the user named

- **WHEN** the user's settings hold the label "Games console" for an HDMI input
- **THEN** that label is reported with the input's identifier

#### Scenario: A label with the separators of the setting

- **WHEN** a label holds a comma, a colon or characters outside ASCII
- **THEN** exactly that label is reported

#### Scenario: An input the user hid

- **WHEN** the user's settings name an input as hidden
- **THEN** its identifier is reported among the hidden inputs

#### Scenario: The user set nothing

- **WHEN** the TV prints `null` for both settings
- **THEN** the result is no label and no hidden input

### Requirement: The launcher's apps are listed

The client SHALL list the activities the TV's launcher offers, each as package and activity, with
one command of the shell. It reports no names: the TV's shell does not print them.

#### Scenario: A TV with apps

- **WHEN** the TV answers with 25 activities
- **THEN** 25 pairs of package and activity are reported, each activity with its full name

### Requirement: Output that is not recognised is told apart from nothing

The client SHALL report a query whose output holds none of the lines it knows as not recognised,
told apart from an empty result such as no app in front, no media session, no input shown or no
launcher activity. It SHALL skip lines it does not know and SHALL NOT fail on any output a TV
sends.

#### Scenario: Another print form

- **WHEN** the output of the media session query holds no line of the known form
- **THEN** the query ends as not recognised

#### Scenario: No session

- **WHEN** the TV prints that it has 0 sessions
- **THEN** the result is an empty list of sessions

#### Scenario: Unknown lines between known ones

- **WHEN** a vendor's build prints further lines within a session
- **THEN** the known values of that session are reported

### Requirement: Queries are fixed, read-only and bounded

Each query SHALL be one fixed command that only reads and holds nothing of a user. Its output and
its time SHALL be limited; output over the limit SHALL fail the query and leave the connection
open. The number of sessions, inputs and apps kept and the length of every text SHALL be limited,
and a result that was shortened SHALL say so.

#### Scenario: Too much output

- **WHEN** a query's output reaches its limit
- **THEN** the query fails as cut and the connection stays open

#### Scenario: A long title

- **WHEN** a session's title has 1000 characters
- **THEN** the title is reported cut to the limit

### Requirement: An input is shown by its identifier

The client SHALL show an input by starting the address
`content://android.media.tv/passthrough/<identifier>` on the TV, with the identifier encoded so
that `/` is `%2F`, and SHALL report whether the TV started it. An identifier that is empty, too
long or not printable ASCII SHALL be refused without sending anything.

#### Scenario: An HDMI input

- **WHEN** the caller shows the input `com.example.tvinput/.hdmi.HdmiInputService/HW3`
- **THEN** the TV is asked to view
  `content://android.media.tv/passthrough/com.example.tvinput%2F.hdmi.HdmiInputService%2FHW3`
- **AND** the result says that the TV started it

#### Scenario: The TV reports an error

- **WHEN** the TV answers with a line that starts with `Error:`
- **THEN** the result says that nothing was started, and the connection stays open

#### Scenario: An identifier that is not allowed

- **WHEN** the caller gives an identifier with a line end
- **THEN** it is refused and nothing is sent to the TV

### Requirement: An input can be shown with the TV's own TV app or by the key of its port

The caller SHALL be able to choose another way to show an input than its address alone: the address
with the TV app of Philips or Sony named, or the key of an HDMI port from 1 to 4, which needs the
port and not the identifier. The client SHALL send no other key.

#### Scenario: The TV app is named

- **WHEN** the caller shows an input with the TV app of Philips
- **THEN** the TV is asked to view the same address with the activity
  `org.droidtv.playtv/.PlayTvActivity`

#### Scenario: The key of a port

- **WHEN** the caller shows an input by the key of HDMI 2
- **THEN** the TV is given the key `KEYCODE_TV_INPUT_HDMI_2`

### Requirement: An input is shown the way its TV needs

The client SHALL give the ways to show an input on a TV in their order, from the manufacturer, the
model and the HDMI port of the input: for a Philips TV its TV app, then the address alone; for a
Sony TV its TV app, then the key of HDMI 1 to 4, then the address alone; for every other TV the
address alone. The identifiers of the inputs SHALL NOT decide which TV it is.

#### Scenario: A Philips TV

- **WHEN** an input is shown on a TV of the manufacturer `TPV`
- **THEN** the TV app of Philips is named, and nothing else is sent once the TV took it

#### Scenario: A Sony TV

- **WHEN** the input of HDMI 3 is shown on a TV of the manufacturer `Sony`
- **THEN** the TV app of Sony is named, and nothing else is sent once the TV took it

#### Scenario: A Sony TV without the TV app

- **WHEN** the input of HDMI 3 is shown on a TV of the manufacturer `Sony` that answers that the
  activity does not exist
- **THEN** the key of HDMI 3 is sent, and nothing after it

#### Scenario: Another TV

- **WHEN** an input is shown on a TV that is neither, also one whose inputs have the identifiers of
  a Philips TV
- **THEN** the address alone is sent

### Requirement: The next way is tried only when nothing was started

The client SHALL try the next way to show an input only when the TV answered that nothing was
started. It SHALL NOT try another after no answer in time or after the connection ended, since the
TV may have shown the input, nor after a key, for which a TV has no such answer. The result SHALL
say which way was used.

#### Scenario: A TV without the activity

- **WHEN** the TV answers that the activity does not exist
- **THEN** the address alone is sent next, and the result names it as the way that was used

#### Scenario: No answer

- **WHEN** the TV does not answer the first way in time
- **THEN** the result is "no answer" and no other way is tried

### Requirement: An app is opened by its package

The client SHALL open an app by its package and activity, or by its package alone, as the TV's
launcher would, and SHALL report whether the TV started it. For a package alone, the client SHALL
ask the TV for the package's launcher activity and start that activity. A package or activity with
other characters than a name of Android may hold SHALL be refused without sending anything.

#### Scenario: Package and activity

- **WHEN** the caller opens `com.example.tv` with the activity `com.example.tv.MainActivity`
- **THEN** the TV is asked to start that activity as a launcher start, and the result says
  started

#### Scenario: The package alone

- **WHEN** the caller opens `com.example.tv` without an activity
- **THEN** the TV is asked for its launcher's activities, and then to start the one of that package

#### Scenario: A package without a launcher activity

- **WHEN** the caller opens a package without an activity, and the TV's launcher has none for it
- **THEN** the result says that there is no activity, and the TV is not asked to start anything

#### Scenario: A package that is not a name

- **WHEN** the caller gives a package with a space or a quote
- **THEN** it is refused and nothing is sent to the TV
