# Releasing

Pushing a tag like `v0.2.0` starts the [release workflow](../.github/workflows/release.yml). It builds the Linux `.tar.gz` and the Windows setup `.exe` and publishes a GitHub release with `latest.json`, the file installed copies read to find new versions.

## Making a release

1. Write what changed under `## [Unreleased]` in [CHANGELOG.md](../CHANGELOG.md).
2. Set the new version everywhere and date the changelog:

   ```sh
   sh scripts/set-version.sh 0.2.0
   ```

3. Commit, tag and push:

   ```sh
   git commit -am "Release 0.2.0"
   git tag v0.2.0
   git push
   git push --tags
   ```

The release appears on GitHub when the workflow finishes, and running copies offer the update the next time they start.

Versions follow [semantic versioning](https://semver.org): bump the last number for fixes, the middle one for new features.
