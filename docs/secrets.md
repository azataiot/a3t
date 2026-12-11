# Secrets

Secrets live in the vault, a second git repository, as encrypted files. Your repos hold no `.env` file.

The benefit: each machine that you approve gets every secret with `az sync`. An agent runs a command with secrets and never sees a value. Each write is a new version, so you can go back.

```bash
az key init                                    # one time per machine
az secrets set OPENAI_API_KEY --global         # value from stdin, never an argument
az secrets set DATABASE_URL --env staging      # this project's staging layer
az secrets set GOOGLE_APPLICATION_CREDENTIALS --file vision.json
az secrets list 'S3_*'                         # names and layers, never values
az secrets run --env staging -- just test      # secrets reach the command, not the screen
az secrets run --explain --env production      # which layer each name comes from
az secrets run --keep-existing -- just dev     # a name the shell already set keeps its value
az secrets history DATABASE_URL --env staging  # every version, with time and machine
az secrets use DATABASE_URL <version> --env staging   # make an older version the one in use
az secrets delete DATABASE_URL --env staging   # mark it deleted on every machine
az secrets import .env --env staging --check   # compare a dotenv file, write nothing
az secrets rotate                              # encrypt every secret again, to the current keys
```

In a terminal, `az secrets set` asks for the value and does not show it. A file secret reaches the command as a path: `az secrets run` writes the file to a private temporary folder and removes the folder when the command ends.

`az secrets import` reads a dotenv file with the rules of python-dotenv. It stops at a `${VAR}` in a value and at a name that occurs two times, because python-dotenv would change those values in silence. After the writes, it reads each value back and compares its SHA-256 with the file. It prints counts and names, never a value.

## Layers

Secrets sit in layers: `global` for secrets shared across projects, then each project’s `base`, then its environments, such as `staging` or `production`. A lookup falls through from the environment to `base`, and to the global items the project lists in `az.toml`:

```toml
[secrets]
global = ["OPENAI_API_KEY"]
```

## Keys

Every secret is encrypted with [age](https://age-encryption.org) to each machine’s key and to an offline recovery key. Each write adds a version, so nothing is overwritten. A delete leaves a marker that keeps the secret deleted on every machine.

On macOS `az key init` keeps the key of the machine in the login keychain, as the item `a3t machine key`. A key from an older a3t that is still the file `~/.config/a3t/identity` moves into the keychain at the first command that needs it, or at `az key init`. The file is deleted only after the keychain gives back the same key. If the keychain and the file hold different keys, nothing changes: keep the key whose public key is in `recipients/` of the vault and delete the other. `az doctor` says where the key is. On Linux the key stays a file.

Over SSH the login keychain of a Mac can be locked. While the key is still a file, a3t uses the file. After the move, run `security unlock-keychain` first. After `az update` replaces the binary, macOS can ask one time whether `az` may read the key.

`az key recovery` makes the recovery key one time and stores it in the macOS keychain. It runs on macOS only. Run `az secrets rotate` after it, so every secret also opens with the recovery key.

## Add a machine

Each machine signs its vault commits with its own SSH signing key. A sync pulls a vault commit only when a signer that this machine trusts signed it.

1. On the new machine, run `az setup`, `az key init` and `az sync`. `az key init` prints the fingerprint of the signing key.
2. On a machine that already has the secrets, run `az key approve <machine>`. Compare the fingerprint that it shows with the one from step 1.
3. On that same machine, run `az sync`, `az secrets rotate` and `az sync`.
4. On the new machine, run `az sync`. The secrets now open there.

To remove a machine, delete its files in `recipients/` and `signers/` of the vault, then run `az secrets rotate`. The removed machine still holds the values that it read. Change those values at their source too.
