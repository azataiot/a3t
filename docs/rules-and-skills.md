# Rules and skills

## Rules

### Project rules

The rules for agents live in the store, not in the repo: `~/.a3t/projects/myapp/AGENTS.md`. `ag init` and the session hook link the file into the repo as `./AGENTS.md`. Git does not track the link.

The benefit: every machine gets the same rules after `ag sync`. Thus all agents on all machines follow one set of rules, and the repo stays free of agent files. A repo with its own `AGENTS.md` keeps it.

A project can also keep a worktree include file in the store: `~/.a3t/projects/myapp/worktreeinclude`. `ag init` and the session hook link it into the repo as `./.worktreeinclude`, in the same way. A repo with its own file of that name keeps it.

### Global rules

One rules file can hold for every project and every agent: `~/.a3t/user/AGENTS.md`. Link it to the place where each agent reads its global rules:

```bash
ag rules install --all   # or one of: claude, codex, agy, grok
```

The benefit: you change one file. After `ag sync`, each agent that you linked, on each machine, reads the new text through its link.

A file that is in the way moves to `<name>.before-a3t` beside it. An agent with no config folder is skipped. `ag doctor` shows each link.

## Skills

A skill is a folder with a `SKILL.md` file. The store has two places for skills:

- **Hub skills**: `~/.a3t/skills/<skill>`, for every project.
- **Project skills**: `~/.a3t/projects/<name>/skills/<skill>`, for one project.

```bash
ag skills list             # hub skills and this project's skills
ag skills install --all    # link the hub skills for each agent: claude, codex, agy or grok
ag skills link             # link this project's skills into .claude/skills and .agents/skills
```

The benefit: you write a skill one time, and no repo holds a copy that can drift. On each machine, the session-start hook syncs and then links the skills for every agent. `ag skills install --all` and `ag skills link` do the same links by hand. When a skill leaves the store, ag removes its link.

ag keeps the project links out of git through the `info/exclude` file of the repo. An entry that is a real folder, or a link to another place, stays as it is.

## With an ag server

On a machine that uses an [ag server](server.md), the rules and skills come from the server, not the store: the session-start hook and the `ag rules` and `ag skills` commands fetch them into `~/.ag/mirror` and link them from there.
