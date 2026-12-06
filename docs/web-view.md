# Web view

```bash
az serve --listen 127.0.0.1:3410 --allow-host a3t.example
```

`serve` shows the docs, sheets and pages of the store, and takes comments on docs. It answers only its listen address and each host name that `--allow-host` gives.

Name the address of the web view one time, on any machine. It goes to the store, so every machine has it after a sync:

```bash
az setup --web-url https://a3t.example
az url plan                          # https://a3t.example/p/myapp/docs/plan
```

A machine that reaches the host by another address sets its own value with `--web-url-here`. `--web-url` removes that own value on the machine where you run it.

After a push, `az sync` tells the web host, and the host pulls at once. It does not wait for the host. A page that the host does not find yet gets one sync before the answer. Run `az sync` on a timer on the host as the fallback.

A doc page and a sheet page have **Copy agent prompt** (the bot icon) in the top bar. It copies a short prompt for a new agent session. The prompt names the doc or the sheet and tells the agent to run `az sync` and `az brief <path>`. It holds the web path, never the host. When the page cannot reach the clipboard, a dialog shows the text, selected.

In **Viewer options** (⋯), enable **UI review mode** for the current tab. Choose **Comment on UI** (speech bubble with a plus) to select a control and save a note. Choose **View UI comments** (stacked speech bubbles) to read notes or send a review round. An agent can wait for that round with `az review --user ui-feedback`. Selecting words within a document opens its existing text comment tools.
