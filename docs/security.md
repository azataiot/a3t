# Security model

## What the vault protects

The vault gives these protections:

- **Encryption**: each secret is an age file, encrypted to the key of each machine and to the recovery key. The git host of the vault sees only ciphertext, secret names and machine names.
- **Signed history**: each machine signs its vault commits. A sync refuses a commit with no trusted signature, and it refuses a rewritten history. A new machine needs `ag key approve` on the other machines.
- **No value on the screen**: `set` reads the value from stdin. `list`, `history`, `import` and `run --explain` print names, never values.
- **The guard hook**: it refuses an agent tool call that names the key folder or a folder of decrypted file secrets.
- **Screens in sync**: sync holds back a doc file with credential-shaped text, and stops on such text in agent memory.

## What the vault does not protect

The vault has these limits:

- A command that you start with `ag secrets run` gets the values. It can print them or send them.
- On macOS the key of a machine is in the login keychain, and macOS asks before another program reads it. On Linux it is a file in `~/.config/a3t`, and a person or a program with your user account can read it.
- The signing key of a machine is a file in `~/.config/a3t` on every system, because git and `ssh-keygen` read it from a file. A program with your user account can read it and sign vault commits as this machine, but it cannot open a secret with it.
- The guard hook is a filter on agent tool calls, not a sandbox.
- The store is not encrypted. The store also holds the names of the secrets of each project, never a value. Keep the store remote private.

## What `serve` protects

`serve` gives these protections:

- **Known hosts only**: a request with another `Host` value gets status 421. This stops a foreign domain that points at the address.
- **Same-origin writes**: a comment must come from a page of this server. A named host takes comments only from its `https` origin.
- **Sandboxed files**: each file of a doc folder, and each page on the main host, runs in a browser sandbox. Its scripts cannot act as you on the web view.
- **Store only**: the server refuses a path that leaves the store, sync keeps symlinks out of the store, and no page shows a path outside the store.
- **Read-only sheets**: the web view cannot change a sheet.
- **Access token, if you set one**: with `--token` or `A3T_SERVE_TOKEN`, every request needs the token, as a bearer header or the cookie that a login link sets. The server compares it in constant time. See [Access token](web-view.md#access-token).

## What `serve` does not protect

`serve` has these limits:

- **No login by default**: with no access token, every person who reaches the address can read every doc, sheet and page, and can write comments. Set a token, or put it behind a private network or a proxy that you trust.
- **One shared token**: the token is the same for every person. It names no user and has no roles. Change it to shut everyone out, and restart `serve`.
- **Token over plain HTTP**: on the listen address the token and its cookie cross the network unencrypted. Use the token on a named host behind the TLS proxy, or on a loopback address.
- **No TLS**: `serve` speaks plain HTTP. Use a TLS proxy for a named host.
- **No secrets, if you set it up so**: run it on a host set up with `--no-vault`, so no secret is on that host.
- **Pages on `--pages-host`** run with no sandbox. Give that host only pages that you trust.
