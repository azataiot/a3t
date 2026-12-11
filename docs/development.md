# Develop and release

## Develop

```bash
just check    # format, clippy, the tests and the private-words scan
```

The tests run every command against real git repositories in temporary folders. Stand-ins replace `gh`, the GitHub release API, the hub client and the macOS keychain.

## Publish a release

Review the version and changelog in the release pull request. Merge it to build both archives. The Release workflow publishes the draft after it downloads and verifies both archives and their checksums. If a build or upload fails, run the Release workflow on `main` with the existing tag. A run for a published tag verifies its assets.

The workflow uses a GitHub App installed on this repository. The App needs write access to contents, issues, and pull requests. Create an Actions environment named `release` that only `main` can deploy to. Configure the client ID of the App as the Actions variable `RELEASE_APP_CLIENT_ID`, and a private key of the App as the secret `RELEASE_APP_PRIVATE_KEY` of that environment. Only the job that runs release-please reads the key, and its token covers this repository only.

A check on each pull request requires a title in the Conventional Commits form.
