# AUR packaging

This directory maintains the `t3code-rs-bin` and `t3code-rs-nightly-bin` packages. Both repackage
the x86_64 and ARM64 AppImages from this repository's GitHub Releases, like upstream's `t3code-bin`.

## Publishing

The release workflow calls `.github/workflows/publish-aur.yml` after publishing a GitHub release;
the workflow can also be run manually for a specific tag. It selects the stable or nightly
package, updates its version and both architectures' asset names and checksums, builds it for the
host architecture, regenerates `.SRCINFO`, and pushes it to the AUR when the repository has an
`AUR_SSH_PRIVATE_KEY` secret. Without the secret it stops after the build.

To validate a release on Arch Linux:

```bash
sudo pacman -Syu --needed base-devel github-cli jq namcap
GH_TOKEN=$(gh auth token) RELEASE_TAG=v0.1.0 \
  packaging/aur/scripts/release.sh
```
