# Install

## Requirements

a3t needs these things:

- macOS or Linux. The release builds are for macOS on Apple silicon and for Linux on x86_64 and arm64.
- `git`, for every command that reads or syncs the store.
- `ssh-keygen` from OpenSSH, for the secrets. It makes the signing key of a machine.
- `curl`, `tar` and `gzip`, for the release install. `az update` needs only `tar` and `gzip`, because `tar` unpacks the archive with `gzip`.
- `gh`, the GitHub command line tool, only for `az update --gh` with a private release repository.
- `uvx` from uv, only for `az data`. It runs the hub client.
- Rust and `just`, only for a build from source.

## Install

### Release archive

Each release has one archive per platform and one checksum file:

| Platform | Archive |
|---|---|
| macOS, Apple silicon | `az-aarch64-apple-darwin.tar.gz` |
| Linux, x86_64 | `az-x86_64-unknown-linux-gnu.tar.gz` |
| Linux, arm64 | `az-aarch64-unknown-linux-gnu.tar.gz` |

Download the archive of your platform from the [Releases page](https://github.com/azataiot/a3t/releases), or use `curl`. The checksum file names the version, so the first line reads the tag of the latest release. On macOS:

```bash
tag=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/azataiot/a3t/releases/latest) && tag=${tag##*/} && \
base=https://github.com/azataiot/a3t/releases/download/$tag && \
curl -fsSLO "$base/az-aarch64-apple-darwin.tar.gz" && \
curl -fsSLO "$base/az_${tag#v}_checksums.txt" && \
shasum -a 256 --ignore-missing -c "az_${tag#v}_checksums.txt" && \
tar -xzf az-aarch64-apple-darwin.tar.gz && \
mkdir -p ~/.local/bin && mv az ~/.local/bin/az && \
az --version
```

On Linux, x86_64:

```bash
tag=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/azataiot/a3t/releases/latest) && tag=${tag##*/} && \
base=https://github.com/azataiot/a3t/releases/download/$tag && \
curl -fsSLO "$base/az-x86_64-unknown-linux-gnu.tar.gz" && \
curl -fsSLO "$base/az_${tag#v}_checksums.txt" && \
sha256sum --ignore-missing -c "az_${tag#v}_checksums.txt" && \
tar -xzf az-x86_64-unknown-linux-gnu.tar.gz && \
mkdir -p ~/.local/bin && mv az ~/.local/bin/az && \
az --version
```

On Linux, arm64:

```bash
tag=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/azataiot/a3t/releases/latest) && tag=${tag##*/} && \
base=https://github.com/azataiot/a3t/releases/download/$tag && \
curl -fsSLO "$base/az-aarch64-unknown-linux-gnu.tar.gz" && \
curl -fsSLO "$base/az_${tag#v}_checksums.txt" && \
sha256sum --ignore-missing -c "az_${tag#v}_checksums.txt" && \
tar -xzf az-aarch64-unknown-linux-gnu.tar.gz && \
mkdir -p ~/.local/bin && mv az ~/.local/bin/az && \
az --version
```

Each step runs only when the one before it worked, so a failed download stops before the checksum. The checksum line must say `OK`. For a fixed release, set `tag=v0.7.1` and run the block from its second line.

With `gh`, the download is one line. On macOS:

```bash
gh release download --repo azataiot/a3t --pattern 'az-aarch64-apple-darwin.tar.gz' --pattern 'az_*_checksums.txt'
```

On Linux, the pattern is the archive of your platform from the table above. Then examine the checksum and install as above.

The archive holds one file, `az`. Put it in a folder on your `PATH`, because the agent hooks call `az` by name.

The Azure CLI is also named `az`. If both are installed, the folder of a3t must come first on `PATH`. `az --version` must then print one line, `az` and the version.

### Update

A release build updates itself from the releases of its repository:

```bash
az --version          # the installed version
az update --check     # the installed and the latest version, no change
az update             # install the latest release when it is newer
az update <tag>       # install that release, such as v1.2.3, also an older one
az update --gh        # download with gh, for a private release repository
```

`az update` reads the release from the GitHub API and downloads it over HTTPS. It needs no `gh` and no login. A release build follows only HTTPS addresses, redirects included. GitHub allows a limited number of API calls an hour without a login, so a refused lookup names a wait or `--gh`. A refused download names only a wait, because `gh` downloads from the same place.

`az update --gh` downloads with `gh` instead, which also reads a private release repository. A public repository needs no `gh` login with `gh` 2.96.0 or later. An older `gh` needs `gh auth login`.

The update does these steps:

1. It compares the SHA-256 hash of the archive with the checksum file of the release.
2. It runs the new binary and reads its version.
3. It renames the new binary over the old one. The old binary stays beside it as `az.previous`.

After an update, run `az hooks install --all --permissions`, `az rules install --all`, `az skills install --all` and `az doctor`. Restart `az serve` if it runs from this binary.

### Build from source

```bash
git clone https://github.com/azataiot/a3t.git
cd a3t
just install
```

`just install` builds the `az` binary with `cargo install`. It links the binary as `az` and `a3t` in `~/.local/bin`.

A source build has no release source, so `az update` stops. Run `just update` in the checkout, or set `A3T_RELEASE_REPO` to `owner/name` at build time. A debug build also reads `A3T_RELEASE_REPO` at run time.
