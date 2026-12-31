# Development

## Releasing

A release publishes five archives with one `SHA256SUMS` file, and an image for two platforms, but for a release whose
run failed: such a release stays on the releases page with its tag, and some or all of its archives and its image can be
missing. The `Release` workflow runs on a published release, on a manual dispatch, and on a pull request that touches
one of its eight inputs: `.dockerignore`, `.github/workflows/release.yml`, `Cargo.lock`, `Cargo.toml`, `Dockerfile`,
`LICENSE`, `rust-toolchain.toml` and `scripts/third-party-licenses.py`. It runs on no push, so a change to `src/` gets
its release build with the next dry run or release, and the `Tests` workflow covers it until then. To release:

1. On the day of the release, resolve the Dockerfile's one pinned digest again, the runtime base's, under the tag that
   the comment above its `FROM` line names. `docker buildx imagetools inspect <tag>` prints the tag's current digest.
   Where the tag moved, write the new digest into the `FROM` line and the day into the comment above it, and commit the
   change to `main`. A release on a later day than its dry run resolves the digest again, and a tag that moved by then
   takes a new commit and a new dry run. A base update reaches a published image with the next release and no earlier,
   and a version tag stays on the one build that its release made.
2. Set `version` under `[package]` in `Cargo.toml` to the version (`X.Y.Z`, or `X.Y.Z-rc.1` for a prerelease), and
   rename the changelog's `## Unreleased` heading to `## X.Y.Z`, or write that section where no change opened one. The
   version change moves `Cargo.lock` too: run `cargo update --workspace` to write it and commit both files with the
   changelog, since each build runs with `--locked`. Then merge that one commit to `main`. The changelog's heading and
   the release's tag are the version exactly as this step sets it, a suffix included: `## X.Y.Z-rc.1` and the tag
   `X.Y.Z-rc.1` for a prerelease. A version with a suffix is a prerelease: its image takes none of the tags `X.Y`, `X`
   and `latest`, and step 3 creates its release as a prerelease.
3. Run the manual dispatch as the dry run on the head of `main` once the changes of steps 1 and 2 are on it, also for a
   release whose step 1 moved no pin. Then create the release on GitHub with the tag `X.Y.Z`, no `v` prefix, at the
   commit that the dry run proved, with the version as its title and a link to the [changelog](changelog.md) page in its
   notes. Create the release of a version with a suffix as a prerelease. Publishing it starts the workflow.
4. On each event the guard refuses a package version that is not `X.Y.Z` or `X.Y.Z-suffix`, which holds for a number
   with a leading zero and for an empty part of a suffix too
   (`Cargo.toml states a package version that is not X.Y.Z or X.Y.Z-suffix`), and a version of more than 128 bytes,
   since the publish job writes the version as an image tag
   (`Cargo.toml states a version of more than 128 bytes, which an image tag cannot hold`). On a pull request and on a
   dry run it refuses a changelog with no section for that version
   (`docs/site/changelog.md has no '## {version}' section for the package version`), so the dry run of step 3 shows a
   missed heading before the release exists. On a release it refuses the release before anything builds when the tag has
   another form (`release tag '{TAG}' is not X.Y.Z or X.Y.Z-suffix`), differs from the package version
   (`release tag '{TAG}' differs from the package version '{version}' in Cargo.toml`), or has no section in the
   changelog (`docs/site/changelog.md has no '## {TAG}' section for this release`). It refuses a release whose
   prerelease mark disagrees with its tag too: a tag with a suffix on a release that is not marked as a prerelease
   (`release tag '{TAG}' has a suffix, and the release is not marked as a prerelease`), and a tag with no suffix on a
   release that is marked as one (`release tag '{TAG}' has no suffix, and the release is marked as a prerelease`).
   Otherwise the run builds two images, `linux/amd64` on `ubuntu-24.04` and `linux/arm64` on `ubuntu-24.04-arm`, and
   pushes each by digest. Each image runs through `--version`, which must print `phoebis-proxy {VERSION}`. The run
   builds five archives, each on a runner of its own platform, for `aarch64-apple-darwin`, `aarch64-unknown-linux-musl`,
   `x86_64-apple-darwin`, `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-musl`. Each binary runs through `--version`
   as the images do, and the two Linux binaries pass a static link check. An archive holds the binary, the license and
   the notices of the third-party code, as `phoebis-proxy-{VERSION}-{TARGET}.tar.gz`, or `.zip` for Windows. Once each
   image and each archive has passed, the run checks that each of the five archives is there, that the version's own tag
   is among the tags to write and that the pushed digests make a manifest list with amd64 and arm64, and it writes no
   tag where one of the three checks fails. It writes no tag either where the registry holds the version's tag on
   another list than this run's. Directly ahead of the tags the run reads the release again and writes no tag where the
   read of the release or of its tag fails, where the release is gone or a draft, where its tag or its mark differs from
   the published one's, or where the tag is gone or names another commit. It then publishes this run's list at
   `ghcr.io/phoebis-project/phoebis-proxy` under `X.Y.Z`, `X.Y`, `X` (from major 1), `latest` and `sha-<short sha>`,
   with none of `X.Y`, `X` and `latest` for a prerelease, and uploads the five archives with `SHA256SUMS` to the
   release.

A manual dispatch (Actions, Release, Run workflow) is the dry run: it builds and smokes each target and both platforms
and pushes nothing. Run it on `main` after a change to a packaging input and ahead of each release. A run of a release
that fails behind an image's push and ahead of the step that writes the tags leaves untagged digests in the registry,
and no image tag and no archive on the release. A release whose run fails for a reason in its commit keeps its tag on
that commit, and the correction ships as the next patch version, whether or not an image tag or an archive of the
version is public. The same holds where the tag stands at a commit of another version: the guard refuses the release,
the tag stays on that commit, and the next patch version is released from the right commit. The repository is public, so
GitHub serves the tag and its source archive from the publication on, and a reader who took them keeps that tree under
the version. The changelog section of the failed version stays as the tree at its tag holds it, and the next patch
version gets a section of its own. A release that the guard refuses for its prerelease mark is deleted alone, and its
tag stays on its commit. The release is then created again for that tag with the right mark, and its publication starts
a new run. A second start of the first run does not help, since that run reads the first event, and a changed mark
starts no run. Where GitHub refuses the second release for the kept tag, the release ships as the next patch version. A
change that an operator sees writes its entry under `## Unreleased`, the first section of the [changelog](changelog.md),
and step 2 renames that heading to the version.
