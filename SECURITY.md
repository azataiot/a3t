# Security policy

## Supported versions

a3t is in beta. Only the latest release gets security fixes. A fix ships in a new release, so update with `az update` or download the newest archive from the [releases page](https://github.com/azataiot/a3t/releases).

| Version | Security fixes |
|---|---|
| Latest release | Yes |
| Any older release | No |

## Report a vulnerability

Report a vulnerability in private. Do not open a public issue, pull request or discussion for it.

1. Open the [Security tab](https://github.com/azataiot/a3t/security) of this repository.
2. Select **Report a vulnerability**.
3. Fill in the form and submit it.

A report goes only to the maintainers. Include what you can of the following:

- The version of `az` (`az --version`) and your platform.
- The part of a3t that is affected, for example the vault, the guard hook, sync or `az serve`.
- The steps to reproduce the problem, and what an attacker gains.

Do not put real secrets, keys or private store content in a report.

## What to expect

The maintainers read each report in the private advisory, and they ask questions and post updates there. When a report is confirmed, the fix ships in a new release, and the advisory is published with it. The advisory credits the reporter, unless the reporter asks for no credit.

## Security model

[docs/security.md](docs/security.md) describes what the vault and `az serve` protect, and what they do not. A report about a limit that this page already names, such as `az serve` having no login, is a known limit and not a vulnerability.
