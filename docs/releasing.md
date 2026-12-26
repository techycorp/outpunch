# Releasing

Every outpunch package, in every language, is published at the same version: the release tag's.
A release publishes every package, even ones that did not change. `scripts/version.py` lists where
each version lives.

## Cutting a release

1. Bump every package:

   ```sh
   python scripts/version.py bump <version>
   ```

   It needs `cargo`, `bundle`, `npm` and `uv` on the PATH.

2. Add a `## v<version>` section to `CHANGELOG.md`.

3. Confirm, then commit and push:

   ```sh
   python scripts/version.py check <version>
   ```

4. Wait for CI to pass on that commit, then run a dry run of the release on it. Every build runs
   (all wheels and native binaries); nothing is published:

   ```sh
   gh workflow run release.yml --ref master
   ```

5. When the dry run passes, tag and push the tag:

   ```sh
   git tag v<version> && git push origin v<version>
   ```

## What the release workflow does

On a `v*` tag, `.github/workflows/release.yml`:

1. **verify-version:** fails unless every package and the changelog match the tag.
2. **Builds** every artifact. Nothing publishes until all builds succeed, so a failed build can't
   leave a release half-published. The `x86_64-linux` Ruby gem is also installed and exercised, once
   per Ruby it ships for, in a container matching the Heroku stack with no compiler present.
3. **Publishes** to crates.io, PyPI, npm and RubyGems, all through trusted publishing
   (short-lived OIDC tokens; no stored secrets).
4. **verify-published:** waits until every package is served at the new version
   by its registry. A publish command can succeed before the registry serves it.
5. **Creates the GitHub release** only if every package is live.

### Failures are never silent

- Each publish runs through `.github/scripts/publish-if-missing.sh`. It asks the registry's API
  whether that exact version exists: if it does, the publish is skipped with a warning (so a failed
  release can be re-run); if not, the publish command runs and its exit status is the step's. Any
  unexpected registry response fails the step.
- PyPI is per file, so it uses the publish action's `skip-existing` instead.
- RubyGems versions are per platform: `rubygems` checks the source gem and `rubygems:x86_64-linux`
  the precompiled gem, each on its own, so one being live never hides the other being missing.
- Every release job has a `timeout-minutes`, so a hung build or registry call fails the release
  instead of stalling it for GitHub's 6-hour default.
- CI fails if `release.yml` or `.github/scripts/` suppress an error (`|| true` and the like).
- `.github/workflows/release-failure-check.yml` runs every publish command against the real
  registries with credentials that must be rejected, and fails unless each one fails. It runs
  whenever the release workflow or its scripts change, and on demand.

### Re-running a failed release

Packages already published are always skipped, so a release can safely run again.

- **Transient failure** (a registry outage): use **Re-run failed jobs**.
- **Fix in the release workflow or scripts, package code unchanged:** a re-run uses the tagged
  commit, so it can't pick up the fix. Commit the fix, move the tag to it and push the tag again
  (`git tag -f vX.Y.Z && git push -f origin vX.Y.Z`); the release runs again and publishes only
  what is missing. First confirm `git diff vX.Y.Z HEAD -- crates bindings adapters Cargo.toml Cargo.lock`
  is empty.
- **Fix in package code:** bump to the next patch version and release that.
