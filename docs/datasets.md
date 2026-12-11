# Datasets

Datasets live on a Xet hub. The store keeps one small file per dataset, pinned to a hub revision. Thus the store stays small, and each machine pulls the same revision.

```bash
ag data push ocr-lines ~/Datasets/ocr-lines --keep ~/Datasets/ocr-lines
ag data pull ocr-lines             # the pinned revision, into ./data/ocr-lines
ag data add base-model <namespace>/base-model --kind model --keep-note "rebuilt by train.py"
ag data list                       # repo, revision and the state of the kept copy
```

Every dataset names a copy kept off the hub. `--keep` must hold the same number of files and bytes as the pushed folder. A copy in another form, such as an archive, needs `--keep-any` and a `--keep-note` that names the form. `ag data list` and `ag doctor` show such a copy, and a copy that is only a note, as unverified.

The hub token is a global secret. `--hub-token` names it, and the project lists that name in `ag.toml`. When the line is missing, `ag data` prints it. `ag data` gives the token to the hub client in its environment only, and masks it in the output.
