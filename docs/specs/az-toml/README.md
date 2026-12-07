# The az.toml configuration format

**Draft, format 1.** The next beta contract requires an explicit root version. The [current schema](az.schema.json) still accepts unversioned files, and az 0.6.1 ignores the version during normal project discovery. The next implementation must bring both readers into agreement. [Beta policy](../../../README.md#beta-status)

A minimal format 1 file declares the version before the first table.

```toml
version = 1

[project]
name = "alpha"
```

## Validate a file

Run the Rust checker from a project directory or pass a file explicitly.

```sh
az config check
az config check --file path/to/az.toml
az config schema
```

The checker parses TOML locally and validates it against the bundled Draft 4 schema. It works without network access or store setup.
A successful check prints the file path. A failed check prints a diagnostic and exits nonzero. The schema command prints the same JSON Schema used by the checker.

For example, this project targets a staging branch and allows one global secret by name.

```toml
version = 1

[project]
name = "alpha"

[workflow]
base = "staging"

[secrets]
global = ["EXAMPLE_TOKEN"]
```

## Reading the contract

Each numbered row is both a normative rule and an acceptance criterion. Uppercase SHALL and SHALL NOT carry the requirement levels defined by BCP 14. The rows use the Easy Approach to Requirements Syntax (EARS). The last column supplies inputs and observable results for automated tests. [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) · [RFC 8174](https://www.rfc-editor.org/rfc/rfc8174) · [EARS](https://alistairmavin.com/ears/)

The Rust checker implements input validation. Version-based changes to project discovery and hook behavior are proposed separately.

## Input contract

The table lists the settings that the current checker accepts. The planned Git settings below replace two workflow keys in the draft contract.

| Key | Accepted TOML input | Effective default |
|---|---|---|
| `version` | Integer `1`, at the root | The current checker accepts omission. The draft requires this key. |
| `project.name` | Nonempty ASCII letters, digits, underscores, hyphens, or dots. The first character cannot be a dot. | Required |
| `workflow.branch` | String | `direct` |
| `workflow.base` | String | `main` |
| `workflow.merge` | String | `squash` |
| `workflow.release` | String | `none` |
| `workflow.worktree` | Boolean or one of the strings `"true"`, `"false"`, `""` | `false` |
| `workflow.test`, `workflow.lint`, `workflow.check` | String | Empty string |
| `workflow.excalidraw` | String | Project name |
| `secrets.global` | Array of names matching `^[A-Z_][A-Z0-9_]*$` | Empty array |

| ID | EARS acceptance criterion | Test inputs and expected result |
|---|---|---|
| IN-01 | When validation receives TOML, the checker SHALL apply the schema to its parsed TOML types. | Both examples above pass. An unquoted date in `workflow.base` fails. The same date in a third-party table passes. |
| IN-02 | If a known field violates the settings table, then the checker SHALL reject the file. | Exercise each row. Missing `project.name`, `".alpha"`, a non-text base branch, and a lowercase secret name each fail. |
| IN-03 | When a file adds metadata at the root or inside `[project]`, the checker SHALL accept that metadata. | Add `[team]` or `project.label` to the minimal example. Both pass. |
| IN-04 | If a file adds an unknown key inside `[workflow]` or `[secrets]`, then the checker SHALL reject it. | `workflow.worktre`, the retired `workflow.review`, and `secrets.globals` each fail. |
| IN-05 | When a file contains third-party metadata, the reader SHALL leave built-in settings unaffected. | With only `[workflwo]` specifying `base = "staging"`, the getter still returns `main`. |

## Versions and compatibility

The root version selects configuration semantics. Binary releases and document revisions have independent versions.

| ID | EARS acceptance criterion | Test inputs and expected result |
|---|---|---|
| VER-01 | If the root version is absent, then the reader SHALL report the missing version and skip project actions. | A file with only `project.name` fails validation. The diagnostic identifies `version`. No link or sync occurs. |
| VER-02 | When the root version is integer `1`, the reader SHALL select format 1. | The minimal example selects format 1 with its declared defaults and hook behavior. |
| VER-03 | If the version is unsupported, then the reader SHALL report the file, requested integer, and supported versions before any project action. | With `version = 99`, the diagnostic names the file, 99, and 1. No link or sync occurs. |
| VER-04 | If the version has another TOML type, then the reader SHALL report the file and expected integer type and skip project actions. | Try `"1"`, `1.0`, and `true`. Each produces an integer-type diagnostic and no link or sync. |
| VER-05 | If a beta release retires a format, then the reader SHALL reject that format before project actions. | Run the unsupported-version fixture against the release. Expect a diagnostic and no link or sync. |

The version identifies the configuration contract. Before 1.0, a release can change that contract or retire a format without shipping a compatibility reader.

## Project discovery and hooks

| ID | EARS acceptance criterion | Test inputs and expected result |
|---|---|---|
| HOOK-01 | When a project command searches from a directory, the reader SHALL use the nearest ancestor-or-current `az.toml` and its containing directory as the project root. | Give parent and child configs distinct names. From a directory below the child, `az path` resolves the child project. |
| HOOK-02 | While a valid format 1 project owns the checkout, when a session hook runs, the hook SHALL apply its project lifecycle regardless of `project.store`. | Run startup and stop with an absent selector, `"a3t"`, and `"other"`. Startup links the project. A due stop syncs it. |
| HOOK-03 | If discovery crosses the current Git worktree boundary, then the automatic hook SHALL skip project actions. | Start and stop inside an independent nested repository with only an outer config. The outer link and remote stay unchanged. |
| HOOK-04 | If an unversioned file contains the former store selector, then the hook SHALL report the missing version and skip project actions. | Set only `project.name` and `project.store = "a3t"`. Expect a diagnostic and no link or sync. |
| HOOK-05 | If a configuration error prevents project discovery or version selection, then the hook SHALL report it and allow the session to continue without project actions. | Supply malformed TOML or version 99. Observe a diagnostic, successful hook exit, and no link or sync. |
| HOOK-06 | When project discovery finds no config, the project hooks SHALL stay idle. | From a directory without an ancestor config, startup and stop produce no project link or sync. |
| HOOK-07 | When project configuration is absent or invalid, the guard SHALL continue to enforce its independent access checks. | Compare the guard's decision for the same protected path with valid, missing, and malformed configs. All three refuse access. |

## Git settings (planned)

`git.base_branch` names the pull request target and defaults to `"main"`. `git.use_worktree` is a boolean that defaults to `false`.
The current CLI reads the corresponding `workflow.base` and `workflow.worktree` settings.

```toml
[git]
base_branch = "main"
use_worktree = true

[git.worktree]
include_source = "store"

[w3.add]
base = "origin/main"
```

w3 owns the starting ref for `w3 add`. With no configured base, it uses the current checkout’s `HEAD`.
With `"origin/main"`, it uses the local remote-tracking ref. Fetch explicitly when the task requires the latest remote commit.

| ID | EARS acceptance criterion | Test |
|---|---|---|
| GIT-01 | When a project declares `[w3.add]`, A3T SHALL treat the table as extension data. | Set the PR target to `staging` and the w3 base to `origin/main`. Validation passes and the PR target remains `staging`. |
| GIT-02 | If a file sets `git.worktree.start_from`, the draft checker SHALL reject the unknown field. | Add `start_from = "remote"` to the worktree table. Expect validation to fail. |

## Worktree include source (planned)

The draft reserves `git.worktree.include_source` for the file that supplies worktree include rules. The current hooks do not read this setting.

| ID | EARS acceptance criterion | Test |
|---|---|---|
| WT-01 | When the source is omitted or set to `"store"`, A3T SHALL link the project's stored `worktreeinclude` if present and the link path is free. | Run init with a stored file and an empty checkout. Both configurations create the same `.worktreeinclude` link. |
| WT-02 | If a repo-owned file occupies the link path in store mode, A3T SHALL preserve it and report the conflict with the store file. | Put distinct files in both locations. Check the diagnostic and the repo file's contents. |
| WT-03 | When the source is `"repo"`, A3T SHALL use the repository root's `.worktreeinclude` as the source. | With distinct files in both locations, the repo file supplies the rules. With only a stored file, init creates no link. |
| WT-04 | When the source is `"none"`, A3T SHALL skip include-file handling. | With only a stored file, init creates no link. With a repo-owned file, its contents stay intact. |
| WT-05 | If the source has any other value, the checker SHALL reject it. | The draft schema accepts the three named strings and rejects `"local"`, `"a3t"`, and `false`. |

## Effective settings

| ID | EARS acceptance criterion | Test inputs and expected result |
|---|---|---|
| GET-01 | When an optional setting is omitted, the reader SHALL resolve its default from the settings table. | Parameterize every optional field. For project `alpha`, the board name is `alpha` and the global name list is empty. |
| GET-02 | When a workflow value is an empty string, the getter SHALL return its listed default. | Set each workflow key to `""`. Its output equals the output for an omitted key. |
| GET-03 | When a workflow key has an explicit valid value, the getter SHALL return its effective text by short key name. | `config get base` returns `staging` in the second example. Boolean true and string `"true"` both print `true`. |
| GET-04 | If the requested key is unknown, the getter SHALL exit nonzero and name the key. | `az config get review` reports the retired key as unknown. |
| GET-05 | When reading a command setting, the getter SHALL NOT execute its contents. | Set `workflow.test` to `touch marker`. The getter prints `touch marker` and no marker file appears. |

## Validation CLI

| ID | EARS acceptance criterion | Test inputs and expected result |
|---|---|---|
| CLI-01 | When invoked without a file argument, `az config check` SHALL validate the discovered configuration. | From a subdirectory, a valid parent file gives exit zero and its path. With no file in any ancestor, the command exits nonzero. |
| CLI-02 | When given `--file PATH`, `az config check` SHALL validate exactly that file. | Outside Git, select an invalid file beside a valid `az.toml`. The command names the selected file and exits nonzero. |
| CLI-03 | When checking a file, `az config check` SHALL operate offline and leave the file untouched. | With networking disabled and no store setup, check a valid file. Expect exit zero and identical file bytes. |
| CLI-04 | If the file is unreadable or invalid, then `az config check` SHALL exit nonzero and identify the file. | Try a missing path, malformed TOML, and an unknown workflow key. Each fails. |
| CLI-05 | If TOML syntax is invalid, then `az config check` SHALL identify the source location. | Put an illegal token on line 3. Expect the diagnostic to identify line 3. |
| CLI-06 | If a field fails schema validation, then `az config check` SHALL identify the field and the failed type or constraint. | Set `workflow.base` to an integer. Expect the field path and the required string type. |
| CLI-07 | When reporting an input error, `az config check` SHALL omit source excerpts and input values except the unsupported version number. | Place a unique marker in a malformed value. The marker appears in neither output stream. VER-03 still reports version 99. |
| CLI-08 | When invoked from any directory, `az config schema` SHALL write the bundled schema to standard output. | Run outside a checkout. Compare output bytes with `az.schema.json` from the same release. |
