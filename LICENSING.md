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
that applies to the public source, and it does not apply to third-party code, which stays under its own licence.

## What this means for dependencies

Third-party dependencies are not covered by the Owner's grant. They are distributed under their own licences,
which the Owner must comply with in every build, store builds included: Qt is linked dynamically under the
LGPLv3 with its notices and relink path, FFmpeg is an LGPL-only build, and Rust crates are permissive or
MPL-2.0 (see [NOTICE.md](NOTICE.md)). A dependency whose licence does not allow distribution through the
stores cannot go into a store build. For that reason the project keeps its bans on GPL-only code and
GPL-only Qt modules (`AGENTS.md`, invariants 7 and 11; `deny.toml`).

## Open decision: what contributors agree to

Not decided, and not a decision this page can make. The owner chooses, with a lawyer.

| Option | What it allows | What it costs |
|--------|----------------|---------------|
| **(a)** Keep the [CLA](CLA.md) | The Owner can distribute contributions under any terms, stores included | Some people do not sign agreements that let one party relicense their work |
| **(b)** A smaller agreement, for app store distribution only | Store builds, and nothing beyond that | Still something to sign; a later licence change needs every contributor again |
| **(c)** No agreement: a sign-off on each commit ([DCO](https://developercertificate.org)) and an exception for app stores in this file | The least to ask of contributors | Whether such an exception covers MPL-2.0 code already contributed by others is a legal question |

Questions for the lawyer: which of these do Apple's, Google's and Microsoft's store terms need for MPL-2.0 code;
does MPL-2.0 section 3.2 already allow store builds without any agreement; and under which legal name the Owner acts.

Until this is settled, only the Owner's own code and automated dependency updates are merged.

## Status

The store terms question is still open for legal review (`docs/wiki/roadmap.md`, risk 1). This page
describes the intended arrangement and is not legal advice.
