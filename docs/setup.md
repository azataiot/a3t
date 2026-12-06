# Set up a machine and a repo

## Set up a machine

Create two empty private git repositories, one for the store and one for the vault. Then run:

```bash
az setup --store-remote <store-url> --vault-remote <vault-url>
```

`setup` does these steps:

- It clones the store into `~/.a3t` and the vault into `~/.a3t/vault`.
- It writes `~/.a3t/config.toml` with the machine name and the two remotes.
- It adds `/a3t` to your global gitignore, so no repo tracks its `./a3t` link.

Run it one time per machine. On a web host, `--no-vault` in place of the vault remote leaves the secrets out. A later run keeps the value of each flag that you do not give.

Your own settings are per machine. `setup` writes them to `~/.config/a3t/config.toml`:

```bash
az setup --owner sam                 # your name on the comments you write in the web view
az setup --hub-endpoint https://xet.example --hub-namespace acme --hub-token HUB_TOKEN
```

The hub flags are needed only for `az data`. The hub endpoint must use `https://`, or `http://` on a loopback address.

### Global gitignore

Your global ignore file for git can live in the store too, as `~/.a3t/user/gitignore`. One edit then reaches every machine with the next `az sync`.

```bash
az setup --global-gitignore
```

This sets `core.excludesFile` of git to the store file. The first machine gives its own file to the store. A later machine stops when it holds a rule that the store file lacks: add the rule to the store file, or pass `--drop`.

## Use it in a repo

Each repo names its project in `az.toml`:

```toml
[project]
name = "myapp"
store = "a3t"
```

Then, in the repo:

```bash
az init                  # link ./a3t to ~/.a3t/projects/myapp
az config get branch     # read [workflow] settings, with defaults
az sync                  # commit a3t's own changes, pull with rebase, push
az doctor                # show the clones, the links and the agent hooks
```

`az init` makes the folders `docs`, `sheets`, `pages`, `skills`, `memory` and `local` in the project folder. Each checkout and each git worktree of the repo that you link gets the same folder, so they all share one set of docs.

`az sync` commits only the paths that a3t owns. On a conflict it stops, names the files and overwrites nothing. It also stops when it finds a change that someone made by hand outside those paths.

Over SSH, the git commands of a sync share one connection, and OpenSSH keeps it for ten minutes. a3t leaves the connection alone when you chose your own SSH command: `GIT_SSH_COMMAND` or `GIT_SSH` in the environment, or `core.sshCommand` in the git config.
