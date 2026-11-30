# Licensing

| What | Licence |
|------|---------|
| Reframe source code and documentation | [Mozilla Public License 2.0](LICENSE) |
| Qt, FFmpeg and other third-party software | their own licences, see [NOTICE.md](NOTICE.md) |
| Contributions | yours, licensed to the project under the [CLA](CLA.md) |

## Store builds

Reframe is distributed through the Mac App Store, the App Store and Google Play. Those stores impose their
own terms on the people who download an app. The Owner may distribute Reframe, including every contribution
covered by the [CLA](CLA.md), through those stores under the stores' terms. This is a permission the Owner
holds over the code it owns or has been licensed under the CLA. It does not change the MPL-2.0 licence
that applies to the public source, and it does not apply to third-party code the Owner has no right to
sublicense.

## What this means for dependencies

Code the Owner cannot sublicense cannot go into a store build. For that reason the project keeps its bans
on GPL-only code and GPL-only Qt modules (`AGENTS.md`, invariants 7 and 11; `deny.toml`). Qt is linked
dynamically under the LGPLv3 with its notices and relink path.

## Status

The store terms question is still open for legal review (`docs/wiki/roadmap.md`, risk 1). This page
describes the intended arrangement and is not legal advice.
