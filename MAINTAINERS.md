# Maintainers

Who can do what in this repository, and what happens when they are away.

| Task | Who can do it today |
|------|---------------------|
| Merge a pull request, change repository settings | the owner, [@vidwadeseram](https://github.com/vidwadeseram) |
| Publish Windows and Linux releases (push a `v<version>` tag) | the owner |
| Publish to the Mac App Store, the App Store and Google Play | the owner, whose store accounts and signing keys are used |
| Accept a contributor agreement | the owner |

One person holds every one of these, so nothing is released or merged while that person is unavailable.

## If the owner is not available

- **Users lose nothing.** The app works offline, projects are plain files in a [documented format](docs/wiki/project-format.md), and no server of ours is involved.
- **Anyone may continue the work.** The source is under the [Mozilla Public License 2.0](LICENSE), so a fork can be built, changed and published under another name. The build is described in the [development guide](docs/wiki/development-guide.md).
- **A fork cannot update installed copies** or publish under the same store listings: that needs the owner's accounts and keys, which are never in this repository.
- **Security reports** still arrive through [GitHub](SECURITY.md), but nobody else can read or answer them.

## Not settled yet

- A second person with administrator rights, so that merging and releasing do not depend on one account.
- Where the signing keys and store credentials are kept for that person. This file never says where they are.
