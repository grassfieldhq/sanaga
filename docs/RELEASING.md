# Releasing Sanaga

GitHub builds the packages itself (`.github/workflows/release.yml`); nothing
has to be built on your computer.

| You do | GitHub builds | Published as |
|---|---|---|
| push a tag `1.2.3` | every package | the release **1.2.3** (`1.2.3-beta.1`: a pre-release) |
| push to `main` | nothing is published | (CI only checks the build) |

A release is made **only from a version tag**. A published version is never
replaced and its tag is never moved: if the tag's release exists already the
build stops; a fix is a new version. The workflow's actions are pinned to
commits and its build containers to digests; only the publishing job may
write to the repository.

Tags and releases follow [Semantic Versioning](https://semver.org/) exactly:
`MAJOR.MINOR.PATCH` (`0.4.0`), optionally a pre-release part (`1.0.0-rc.1`),
**no `v` in front**. MAJOR goes up for changes that break something, MINOR
for new features, PATCH for fixes only.

The packages:

| File | For | Built on |
|---|---|---|
| `sanaga-X.flatpak` | every distribution (codecs inside) | GNOME 50 runtime + ffmpeg-full |
| `sanaga_X_amd64.deb` | Debian 13, Ubuntu 24.04+ and their family | Ubuntu 24.04 (`cargo deb`) |
| `sanaga-X.x86_64.rpm` | Fedora 43+ | Fedora 43 (`cargo generate-rpm`) |
| `sanaga-X-1-x86_64.pkg.tar.zst` | Arch and its family | Arch (`makepkg`, `packaging/arch/PKGBUILD`) |
| `sanaga-X-x86_64-linux.tar.gz` | the others (program + `install.sh`) | Ubuntu 24.04 |
| `SHA256SUMS` | checking the downloads | |

A build that fails (tests included) publishes nothing: the previous release
stays as it was.

## Making a release

1. Put the version in `Cargo.toml` and `page-helper/Cargo.toml` (`version =
   "0.5.0"`), in `packaging/arch/PKGBUILD` (`pkgver=0.5.0`) and in the example
   of `README.md` (Install); add its line to the `<releases>` of
   `packaging/site.grassfield.Sanaga.metainfo.xml`; run `cargo build` once so
   `Cargo.lock` follows.
2. In `CHANGELOG.md`, rename `## [Unreleased]` to `## [0.5.0] — 2026-11-10`
   and start a new empty `## [Unreleased]` above it. That part of the
   changelog becomes the release's notes.
3. Commit, then tag and push:

   ```sh
   git commit -am "Sanaga 0.5.0"
   git tag 0.5.0
   git push origin main --tags
   ```

4. Follow the build in the repository's **Actions** tab (about 20–30
   minutes, the Flatpak is the longest). The release appears in **Releases**.

The tag must be the version in `Cargo.toml` (tag `0.5.0` ↔ `version =
"0.5.0"`), otherwise the build stops at once and says so; a version that is
not Semantic Versioning stops it too.

## Later

- **Flathub**: the Flatpak manifest is ready for a submission to Flathub
  (users then install from their software centre and get updates).
- **AUR**: `packaging/arch/PKGBUILD` builds from the release tag; publish it
  as the `sanaga` AUR package after the first tagged release.
- **ARM (aarch64)**: the same jobs on GitHub's `ubuntu-24.04-arm` machines.

## Checking a package

Each package of a release carries a signed statement (Sigstore, made by
`actions/attest-build-provenance`) saying it was built by this repository's
Release workflow from a given commit. To check one:

```sh
gh attestation verify sanaga_0.4.0_amd64.deb --repo grassfieldhq/sanaga
```

`SHA256SUMS` in the release lists the packages' checksums.
