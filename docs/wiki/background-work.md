# Work in the Background

> **Status: Implemented** for exports and the agent (`crates/app/src/background.rs`, `WorkService.java`, `ios/background_work.mm`). **Never run on a phone yet**; the steps are on [#125](https://github.com/skepjandi/reframe/issues/125).

Phones pause an app soon after the user leaves it. An export or a request to the agent can take minutes. One mechanism asks for more time for all of it. Desktops need none.

More time is a bonus. What counts is that nothing is lost when it ends: every edit and every step of a conversation is written down before the next begins ([Agent Crate](./agent-crate.md)).

| | Android | iOS |
|---|---|---|
| How | A foreground service with a notification | `BGContinuedProcessingTask` on iOS 26 and later; about 30 seconds before that |
| Begins | When the work begins, which is only ever because of the user, in the app | the same |
| Shows | Progress and *Stop* | The system's own display, with progress and stop |
| Ends by itself | After 6 hours in a day, on Android 15 and later; when the user swipes the app away | Whenever the system needs the resources, first when progress looks stuck |
| When the app is closed from the overview | The work is stopped in good order | The system ends the app without telling it |

**When the time is over**, everything is stopped as if the user had pressed *Stop*, and a notification says that it paused. iOS does not tell apart whether the system or the user stopped it.

**Progress** is that of the export. How many steps the agent has is not known, so its bar has no end. No bar ever reaches the end before the work does.

**Notifications** say one of five fixed sentences and never name a project, a file or what was asked: they show on a locked screen. Permission is asked for when the first long work begins, never at the start of the app, and once. Without it the work goes on unseen.

## Types of the Android service

| Work | Type | Why |
|---|---|---|
| The agent | `dataSync` | "Fetch data", "local file processing" and "transfer data between a device and the cloud" are what the [documentation](https://developer.android.com/develop/background-work/services/fgs/service-types) names for it |
| An export, Android 15 and later | `mediaProcessing` | Made for "converting media to different formats"; it has 6 hours of its own |
| An export, before that | `dataSync` | Names "import or export operations" |

Google Play asks for a declaration, with a video, for each type. That is part of a release ([#180](https://github.com/skepjandi/reframe/issues/180)).

## Permissions

`FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC` and `FOREGROUND_SERVICE_MEDIA_PROCESSING` are granted at installation and show no question. `POST_NOTIFICATIONS` is the user's choice from Android 13 on. `scripts/check-android-permissions.sh` fails on any other.

On iOS, `scripts/ios-build.sh` names the task in the `Info.plist` and checks the finished app for it.

## Heat, power and memory

What a phone reports about itself reaches the app through `crates/app/src/device.rs`. Desktops report nothing.

| Reported | Android | iOS | What the app does |
|---|---|---|---|
| Warm, or saving power | Thermal status *moderate*; battery saver | `thermalState` *fair*; low power mode | Looking through footage ahead of time waits, and the chat says so |
| Hot | *Severe* and above | *Serious* and above | the same |
| Memory runs short, or the app is out of sight | `onTrimMemory` | Memory warning; entering the background | Cached pictures and idle decoders of the preview and the thumbnails are given back |

Nothing the user asked for is left out because of heat, and no edit is dropped. An export draws with at most two threads on a phone at any time.

The network is not looked at. Whether it is mobile data needs one more permission on Android, and nothing large is sent: pictures for the agent are made small on every device, and video and sound never leave it.
