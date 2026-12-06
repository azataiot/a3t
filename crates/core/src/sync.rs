use crate::home::{LOCAL_PATHS, STORE_IGNORES, VAULT_IGNORES};
use crate::ignore::ensure_lines;
use crate::secrets::keys;
use crate::{Error, Home, Result, git};
use std::path::{Path, PathBuf};

// Vault commits are signed with this Mac's a3t signing key. A pull first
// checks every incoming commit against the signers this Mac already trusts.
pub struct Signing {
    pub key: PathBuf,
    pub approved: PathBuf,
}

impl Signing {
    fn git_config(&self) -> Vec<String> {
        vec![
            "-c".into(),
            "gpg.format=ssh".into(),
            "-c".into(),
            format!("user.signingkey={}", self.key.display()),
            "-c".into(),
            "commit.gpgsign=true".into(),
        ]
    }
}

pub const COMMIT_PREFIX: &str = "az: sync from ";
pub const STORE_PATHS: [&str; 5] = ["projects", "user", "memory", "skills", ".gitignore"];
pub const VAULT_PATHS: [&str; 5] = ["global", "projects", "recipients", "signers", ".gitignore"];
const OPERATIONS: [&str; 5] = [
    "MERGE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
];

// The sync timer, the web server and agents all sync one clone. Two runs at
// once race on the index and on the push, so they take turns.
const LOCK_FILE: &str = "a3t-sync.lock";

// Another machine can push between this run's fetch and its push. The run
// then fetches and rebases again, a few times at most.
const PUSH_ATTEMPTS: usize = 3;

pub fn sync(home: &Home) -> Result<Vec<String>> {
    let settings = home.settings()?;
    let _turn = take_turn(&home.root)?;
    crate::screen::refuse_old_aside(&home.root)?;
    crate::memory::screen_linked(home)?;
    crate::secrets::key_list::screen(home)?;
    let mut report = crate::memory::copy_all(home)?;
    ensure_lines(&home.root.join(".gitignore"), &STORE_IGNORES, true)?;
    ensure_lines(
        &home.root.join(".gitignore"),
        &crate::docs::STORE_IGNORES,
        true,
    )?;
    let held = crate::screen::held_back(home)?;
    let held_paths: Vec<String> = held.iter().map(|h| h.path.clone()).collect();
    report.extend(held.iter().filter_map(crate::screen::Held::line));
    let store = || {
        sync_repo(Pass {
            repo: &home.root,
            owned: &STORE_PATHS,
            links: Links::Refuse,
            label: "store",
            machine: &settings.machine,
            signing: None,
            derived: Some(&KEY_LISTS),
            push_first: true,
            machine_only: &[LOCAL_PATHS],
            held: &held_paths,
        })
    };
    let mut not_told = None;
    let mut told = |synced: Synced| {
        // Told at once: a later failure of the vault must not leave the
        // web view without the news of a push that did happen.
        if synced.pushed {
            not_told = crate::signal::tell_host(home);
        }
        synced.line
    };
    if settings.remotes.vault.is_none() {
        report.push(told(store()?));
    } else {
        let vault = home.vault();
        if !vault.join(".git").exists() {
            report.push(told(store()?));
            return Err(Error::new(format!(
                "vault: configured but missing at {}. Run `az setup` again",
                vault.display()
            )));
        }
        let vault_pass = || {
            ensure_lines(&vault.join(".gitignore"), &VAULT_IGNORES, true)?;
            sync_repo(Pass {
                repo: &vault,
                owned: &VAULT_PATHS,
                links: Links::Carry,
                label: "vault",
                machine: &settings.machine,
                signing: Some(vault_signing),
                derived: None,
                push_first: false,
                machine_only: &[],
                held: &[],
            })
        };
        report.push(told(store()?));
        report.push(vault_pass()?.line);
        // The store pass can merge in a list from a vault that this Mac has
        // not pulled yet, so each written list is followed by a vault pass
        // and a rebuild, until the list matches the vault.
        let mut passes = 0;
        loop {
            let changed = crate::secrets::key_list::rebuild(home)?;
            if changed.is_empty() {
                break;
            }
            if passes == PUSH_ATTEMPTS {
                return Err(Error::new(format!(
                    "secret names: the key list of {} still differs from the vault after {PUSH_ATTEMPTS} syncs. Run `az sync` again",
                    changed.join(", ")
                )));
            }
            passes += 1;
            report.push(format!(
                "secret names: wrote the key list of {}",
                changed.join(", ")
            ));
            report.push(told(store()?));
            report.push(vault_pass()?.line);
        }
    }
    report.extend(not_told);
    Ok(report)
}

fn vault_signing(vault: &Path) -> Result<Option<Signing>> {
    let key = keys::signing_key_path()?;
    // A signers folder deleted here, or by a commit, still counts.
    let committed = || match ref_target(vault, &format!("refs/heads/{}", git::branch(vault)?))? {
        Some(tip) => under_signing(vault, &tip),
        None => Ok(false),
    };
    if !key.exists() && !vault.join("signers").is_dir() && !committed()? {
        return Ok(None);
    }
    if !key.exists() {
        return Err(Error::new(
            "vault: this machine has no signing key yet. Run `az key init`, then sync again",
        ));
    }
    Ok(Some(Signing {
        key,
        approved: keys::approved_signers_path()?,
    }))
}

// Files that sync writes itself from another source. The commits about to
// leave this machine are screened for them, given the remote tip they build
// on. A conflict in these files alone takes the remote side, because the
// rebuild after the vault pass writes them again from the merged vault.
pub struct Derived {
    pub screen: fn(&Path, Option<&str>, &str) -> Result<()>,
    pub matches: fn(&str) -> bool,
}

const KEY_LISTS: Derived = Derived {
    screen: crate::secrets::key_list::screen_outgoing,
    matches: crate::secrets::key_list::is_list_path,
};

// Reads the signing state of a repo from its files and this Mac's key.
pub type ReadSigning = fn(&Path) -> Result<Option<Signing>>;

pub struct Synced {
    pub line: String,
    pub pushed: bool,
}

// One repo of a sync, and how sync treats it.
#[derive(Clone, Copy)]
pub struct Pass<'a> {
    pub repo: &'a Path,
    pub owned: &'a [&'a str],
    pub links: Links,
    pub label: &'a str,
    pub machine: &'a str,
    // None for a repo that is never signed.
    pub signing: Option<ReadSigning>,
    pub derived: Option<&'a Derived>,
    // With a commit of its own to send, the pass can push before it fetches.
    pub push_first: bool,
    // Glob pathspecs of folders that sync never stages, whatever the ignore
    // files say.
    pub machine_only: &'a [&'a str],
    // Paths that the screen holds back this run. Sync never stages them and
    // never touches the working file.
    pub held: &'a [String],
}

pub fn sync_repo(pass: Pass) -> Result<Synced> {
    let Pass {
        repo,
        owned,
        links,
        label,
        machine,
        signing,
        derived,
        push_first,
        ..
    } = pass;
    let gated = signing.is_some();
    let read_signing = || signing.map_or(Ok(None), |read| read(repo));
    let mut signing = read_signing()?;
    if !repo.join(".git").exists() {
        return Err(Error::new(format!(
            "{label}: {} is not a git clone",
            repo.display()
        )));
    }
    refuse_unfinished(repo, label)?;
    refuse_foreign_changes(repo, owned, label)?;
    let made = commit_owned(pass, signing.as_ref())?;
    let committed = made.is_some();
    let branch = git::branch(repo)?;
    let mut taken = Vec::new();
    let mut pushed = false;
    // A push can land while its answer is lost. The next fetch then shows
    // the commit on the remote, and that is a push of this run.
    let mut tried: Option<String> = None;
    let one_address = fetch_shows_every_push_target(repo);
    // With a commit to send, the first try is a push with no fetch. Its
    // lease lets the remote take it only when the remote tip is still the
    // commit that the last sync saw. Then the remote has nothing that this
    // clone lacks, and it withdrew nothing. A push that it refuses costs one
    // connection, and the fetch of the next try brings what it holds.
    // A repo with signed commits always fetches: each of its syncs settles
    // the signer approvals against what the remote holds.
    // Only the commit that this run made goes out this way. A commit that
    // was here before can come from the remote, by a pull by hand, and the
    // remote can have withdrawn it since. Only the fetch path sees that.
    let leased = made
        .and_then(|made| made.commit)
        .filter(|_| push_first && one_address && signing.is_none())
        .filter(|_| usual_fetch_layout(repo))
        .and_then(|tip| remote_tip_seen(repo, &branch, &tip).map(|seen| (seen, tip)));
    // The push with no fetch is try 0. It takes none of the tries that
    // fetch, so a remote that was ahead leaves the sync as many as before.
    let first = if leased.is_some() { 0 } else { 1 };
    let mut in_sync = false;
    let mut verified_tip: Option<String> = None;
    let mut verified_signing = signing.is_some();
    for attempt in first..=PUSH_ATTEMPTS {
        let push_first = leased.as_ref().filter(|_| attempt == 0);
        let mut base = None;
        // A pull can bring the first signer. Every later pull of the run,
        // also the one after a lost push race, must then be verified.
        if attempt > first {
            signing = read_signing()?;
        }
        if let Some((seen, _)) = push_first {
            base = Some(seen.clone());
        } else if let Some(fetched) = fetch(repo, &branch)? {
            // Nothing to send and nothing new: the steps of a pull would
            // check no commit, replay none, screen an empty range and write
            // each ref with the id it already holds. Only the steps that
            // read the state of the clone itself still run.
            if !committed
                && tried.is_none()
                && one_address
                && settled(repo, &branch, &fetched, signing.is_some())
            {
                refuse_links(
                    repo,
                    &["ls-tree", "-r", &fetched],
                    links,
                    label,
                    "the remote holds",
                )?;
                if let Some(signing) = &signing {
                    drop_settled_approvals(repo, signing)?;
                }
                set_upstream(repo, &branch)?;
                in_sync = true;
                break;
            }
            let mut first_signing = false;
            if let Some(signing) = &signing {
                verify_incoming(repo, &branch, &fetched, signing, label)?;
            } else if gated && under_signing(repo, &fetched)? {
                verify_first_signing(repo, &fetched, label)?;
                first_signing = true;
            }
            refuse_links(
                repo,
                &["ls-tree", "-r", &fetched],
                links,
                label,
                "the remote holds",
            )?;
            taken.extend(pull_rebase(pass, &branch, &fetched, signing.as_ref())?);
            if let Some(signing) = &signing {
                git::run(repo, &["update-ref", &verified_ref(&branch), &fetched])?;
                drop_settled_approvals(repo, signing)?;
                verified_signing = true;
            } else if first_signing {
                git::run(repo, &["update-ref", &verified_ref(&branch), &fetched])?;
                verified_signing = true;
            }
            remote_holds(repo, &fetched);
            base = Some(fetched);
        }
        if !git::has_commits(repo) {
            return Ok(Synced {
                line: format!("{label}: nothing to sync yet"),
                pushed: false,
            });
        }
        // A rebase drops merge commits, so it can bring back a link that only
        // a merge removed. The tree that leaves this machine is checked as a
        // whole.
        // The push sends the commit that was checked, also when another git
        // process moves the branch in between.
        // A push with a lease sends the commit that the lease was checked
        // against, never a later HEAD.
        let mut tip = match push_first {
            Some((_, tip)) => tip.clone(),
            None => git::run(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?,
        };
        if gated {
            // With no remote tip, the gate starts at the last verified tip,
            // or at the root when this clone verified none.
            let checked_from = match &base {
                Some(base) => Some(base.clone()),
                None => ref_target(repo, &verified_ref(&branch))?,
            };
            tip = sign_outgoing(
                repo,
                checked_from.as_deref(),
                tip,
                machine,
                read_signing,
                label,
            )?;
        }
        if let Some(derived) = derived {
            (derived.screen)(repo, base.as_deref(), &tip)?;
        }
        refuse_links(
            repo,
            &["ls-tree", "-r", &tip],
            links,
            label,
            "the commits to push hold",
        )?;
        // The remote already holds this commit, so a push would open a
        // connection to send nothing.
        // Before the push: a failure here must not hide a push that
        // happened from the caller.
        set_upstream(repo, &branch)?;
        if base.as_deref() == Some(tip.as_str()) && one_address {
            pushed = tried.as_deref() == Some(tip.as_str());
            verified_tip = Some(tip);
            break;
        }
        let refspec = format!("{tip}:refs/heads/{branch}");
        // The expected tip is an ancestor of the commit to push, so the
        // lease never lets a push take a commit away from the remote.
        let lease =
            push_first.map(|(seen, _)| format!("--force-with-lease=refs/heads/{branch}:{seen}"));
        let mut push = vec!["push", "--porcelain"];
        push.extend(lease.as_deref());
        push.extend(["origin", &refspec]);
        let e = match git::run_remote(repo, &push) {
            Ok(result) => {
                pushed = moved_a_ref(&result) || tried.as_deref() == Some(tip.as_str());
                if one_address {
                    remote_took(repo, &branch, &tip);
                }
                verified_tip = Some(tip);
                break;
            }
            Err(e) => e,
        };
        let now = remote_head(repo, &branch);
        // The remote holds the commit, so the push landed and only its
        // answer was lost.
        if matches!(&now, Ok(Some(now)) if *now == tip) && one_address {
            pushed = true;
            remote_took(repo, &branch, &tip);
            verified_tip = Some(tip);
            break;
        }
        let moved = matches!(now, Ok(now) if now != base);
        // After the push with no fetch, the tries that fetch always follow:
        // a hook can refuse that push for a state that only a fetch makes.
        if attempt != 0 && (!moved || attempt == PUSH_ATTEMPTS) {
            return Err(e);
        }
        tried = Some(tip);
    }
    if (verified_signing || signing.is_some())
        && !in_sync
        && let Some(tip) = &verified_tip
    {
        git::run(repo, &["update-ref", &verified_ref(&branch), tip])?;
    }
    taken.sort();
    taken.dedup();
    let taken = if taken.is_empty() {
        String::new()
    } else {
        format!(
            ". It took the remote side of {}, which sync writes again",
            taken.join(", ")
        )
    };
    Ok(Synced {
        line: format!(
            "{label}: {} and in sync with origin/{branch}{taken}",
            if committed {
                "committed"
            } else {
                "nothing new"
            }
        ),
        pushed,
    })
}

// The porcelain form of a push has one line for each ref and each address:
// a flag, a tab, the ref. The flag `=` is a ref that was up to date.
fn moved_a_ref(push_result: &str) -> bool {
    push_result
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .any(|(flag, _)| flag != "=")
}

// A ref of a3t's own for the remote tip that the last sync saw. The tracking
// ref does not serve: a `git fetch` by hand moves it, also to a tip that
// withdrew a commit, and sync must then fetch to see that.
const SEEN: &str = "refs/worktree/a3t/seen";

// The remote tip that the last sync saw, when `tip` is the tip of the branch
// and one commit with that seen tip as its only parent. None in every other
// case.
fn remote_tip_seen(repo: &Path, branch: &str, tip: &str) -> Option<String> {
    let local = format!("refs/heads/{branch}^{{commit}}");
    let local = git::run(repo, &["rev-parse", "--verify", "--quiet", &local]).ok()?;
    if local != tip {
        return None;
    }
    let seen = format!("{SEEN}^{{commit}}");
    let seen = git::run(repo, &["rev-parse", "--verify", "--quiet", &seen]).ok()?;
    let parents = git::run(repo, &["rev-list", "--parents", "-n", "1", tip]).ok()?;
    (parents == format!("{tip} {seen}")).then_some(seen)
}

// True when HEAD and each ref that a pull of `fetched` writes already name
// it: the tracking ref, the seen tip, and the verified tip of a signed repo.
// A ref that is missing or cannot be read gives false.
fn settled(repo: &Path, branch: &str, fetched: &str, signed: bool) -> bool {
    let mut names = vec![
        "HEAD^{commit}".to_string(),
        format!("refs/remotes/origin/{branch}^{{commit}}"),
        format!("{SEEN}^{{commit}}"),
    ];
    if signed {
        names.push(format!("{}^{{commit}}", verified_ref(branch)));
    }
    let mut args = vec!["rev-parse"];
    args.extend(names.iter().map(String::as_str));
    git::run(repo, &args)
        .is_ok_and(|ids| ids.lines().count() == names.len() && ids.lines().all(|id| id == fetched))
}

// A failure here must not hide a push from the caller. The ref then stays
// behind, the lease of the next sync fails, and that sync fetches.
fn remote_holds(repo: &Path, tip: &str) {
    let _ = git::run(repo, &["update-ref", SEEN, tip]);
}

// A push that landed. Git then puts the commit into the tracking ref, and
// the fork point of a later pull is read from the reflog of that ref. The
// seen tip follows only when the tracking ref holds the commit. If not, as
// with another fetch layout or after a push by hand in between, the seen
// tip stays behind, and the next sync fetches. Nothing is written to the
// tracking ref here: it belongs to git.
fn remote_took(repo: &Path, branch: &str, tip: &str) {
    let tracking = format!("refs/remotes/origin/{branch}");
    if git::succeeds(repo, &["merge-base", "--is-ancestor", tip, &tracking]) {
        remote_holds(repo, tip);
    }
}

// True when a fetch of `origin` keeps its branches in `refs/remotes/origin`,
// the layout of a clone. Only then git records a push in the tracking ref.
fn usual_fetch_layout(repo: &Path) -> bool {
    git::run(repo, &["config", "--get-all", "remote.origin.fetch"])
        .is_ok_and(|specs| specs == "+refs/heads/*:refs/remotes/origin/*")
}

// What `push -u` sets, which needs no remote-tracking ref.
fn set_upstream(repo: &Path, branch: &str) -> Result<()> {
    for (key, value) in [
        ("remote", "origin".to_string()),
        ("merge", format!("refs/heads/{branch}")),
    ] {
        let key = format!("branch.{branch}.{key}");
        if git::run(repo, &["config", "--get-all", &key]).is_ok_and(|v| v.trim() == value) {
            continue;
        }
        git::run(repo, &["config", "--replace-all", &key, &value])?;
    }
    Ok(())
}

// True while the store holds a change that has not reached the remote. It
// reads only this clone, so a page can ask without waiting on the network.
pub fn unsent(home: &Home) -> Result<bool> {
    let mut status = vec!["status", "--porcelain", "--"];
    status.extend(STORE_PATHS);
    if !git::run_offline(&home.root, &status)?.is_empty() {
        return Ok(true);
    }
    let branch = git::run_offline(&home.root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let ahead = git::run_offline(
        &home.root,
        &[
            "rev-list",
            "--count",
            &format!("refs/remotes/origin/{}..HEAD", branch.trim()),
        ],
    )?;
    Ok(ahead.trim() != "0")
}

// The lock goes when the file closes, also when the run fails or is killed.
pub(crate) fn take_turn(root: &Path) -> Result<Option<std::fs::File>> {
    let file = turn_file(root)?;
    if let Some(file) = &file {
        file.lock()?;
    }
    Ok(file)
}

fn turn_file(root: &Path) -> Result<Option<std::fs::File>> {
    if !root.join(".git").exists() {
        return Ok(None);
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(git_dir(root)?.join(LOCK_FILE))?;
    Ok(Some(file))
}

// Runs `read` on the worktree while it holds the turn and no git operation
// is halfway. A sync in the middle of a rebase has HEAD detached and lacks
// files that the branch holds. A `merge --squash` that stopped on a conflict
// leaves no marker file, only unmerged entries. None when the turn is busy
// or an operation is halfway: a reader never waits for a sync, which can
// wait on the network.
pub fn read_settled<T>(root: &Path, read: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
    let Some(file) = turn_file(root)? else {
        return read().map(Some);
    };
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
        Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    let git_dir = git_dir(root)?;
    if OPERATIONS.iter().any(|op| git_dir.join(op).exists()) || !unmerged_files(root).is_empty() {
        return Ok(None);
    }
    read().map(Some)
}

// .git is a folder in a plain clone and a file in a linked worktree or a
// clone with a separate git folder, so git names the real folder.
pub(crate) fn git_dir(repo: &Path) -> Result<PathBuf> {
    let dir = git::run_offline(repo, &["rev-parse", "--absolute-git-dir"])?;
    Ok(PathBuf::from(dir.trim_end_matches('\n')))
}

// A pattern of `ls-remote` matches the end of a ref name, so it also lists
// a branch such as `archive/refs/heads/main`. Only the exact name counts.
fn remote_head(repo: &Path, branch: &str) -> Result<Option<String>> {
    let name = format!("refs/heads/{branch}");
    let heads = git::run_remote(repo, &["ls-remote", "origin", &name])?;
    Ok(heads.lines().find_map(|line| {
        let (id, listed) = line.split_once('\t')?;
        (listed == name).then(|| id.to_string())
    }))
}

fn refuse_unfinished(repo: &Path, label: &str) -> Result<()> {
    let unmerged = unmerged_files(repo);
    if !unmerged.is_empty() {
        return Err(Error::new(format!(
            "{label}: unresolved conflicts in {unmerged}. Resolve them in {}, then sync again",
            repo.display()
        )));
    }
    let git_dir = git_dir(repo)?;
    if let Some(op) = OPERATIONS.iter().find(|op| git_dir.join(op).exists()) {
        return Err(Error::new(format!(
            "{label}: a git operation is in progress ({op}) in {}. Finish or abort it, then sync again",
            repo.display()
        )));
    }
    Ok(())
}

// The store and the vault are a3t's own repos. A staged or modified tracked
// file outside a3t's paths means someone worked in git by hand, so sync stops
// instead of guessing how to carry that work through a commit and a rebase.
fn refuse_foreign_changes(repo: &Path, owned: &[&str], label: &str) -> Result<()> {
    let status = git::run_raw(
        repo,
        &["status", "--porcelain=v1", "-z", "--untracked-files=no"],
    )?;
    let mut foreign = Vec::new();
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        let (code, path) = entry.split_at(3.min(entry.len()));
        let mut paths = vec![path.to_string()];
        if (code.starts_with('R') || code.starts_with('C'))
            && let Some(source) = entries.next()
        {
            paths.push(source.to_string());
        }
        foreign.extend(paths.into_iter().filter(|p| !is_owned(p, owned)));
    }
    if foreign.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: changes outside a3t's folders in {}: {}. Commit or undo them by hand, then sync again",
        repo.display(),
        foreign.join(", ")
    )))
}

fn is_owned(path: &str, owned: &[&str]) -> bool {
    owned
        .iter()
        .any(|o| path == *o || path.starts_with(&format!("{o}/")))
}

fn unmerged_files(repo: &Path) -> String {
    git::run(repo, &["diff", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .replace('\n', ", ")
}

// The fetch moves no tracking ref and no branch, so a failed check leaves no
// trace that a later sync could mistake for checked. Every later step names
// the commit by its id.
// None when the remote has no such branch yet. The fetch is the only
// connection of a usual run. Its failure does not say why in a form that is
// safe to read, so only then the remote is asked whether the branch exists.
// The full ref name keeps a tag of the same name out, and a ref of a3t's own
// holds the result: FETCH_HEAD belongs to every git process in the clone.
// One name for every branch: a name with the branch in it can stand in the
// way of a later branch, as `a` does for `a/b`. Git keeps `refs/worktree`
// apart for each worktree of a clone, as it does the sync lock.
fn fetch(repo: &Path, branch: &str) -> Result<Option<String>> {
    let held = "refs/worktree/a3t/incoming";
    let refspec = format!("+refs/heads/{branch}:{held}");
    let fetch = [
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--refmap=",
        "origin",
        &refspec,
    ];
    if let Err(e) = git::run_remote(repo, &fetch) {
        return match remote_head(repo, branch)? {
            None => Ok(None),
            Some(_) => Err(e),
        };
    }
    let held = format!("{held}^{{commit}}");
    Ok(Some(
        git::run(repo, &["rev-parse", "--verify", &held])?
            .trim()
            .to_string(),
    ))
}

// A push can go to other places than the fetch comes from. Then the fetched
// commit says nothing about them, and every sync must push.
fn fetch_shows_every_push_target(repo: &Path) -> bool {
    let urls = |push: &[&str]| {
        let args = [&["remote", "get-url", "--all"], push, &["origin"]].concat();
        git::run(repo, &args).map(|out| out.lines().map(str::to_string).collect::<Vec<String>>())
    };
    match (urls(&[]), urls(&["--push"])) {
        (Ok(fetch), Ok(push)) => fetch.len() == 1 && fetch == push,
        _ => false,
    }
}

// Each incoming commit must be signed by a signer listed at its own parent,
// oldest first. Trust passes down the chain from the tip this Mac last
// verified, so a commit that removes a Mac also stops that Mac's later
// commits. HEAD is no start: a pull by hand can bring a commit into it that
// nothing checked. Only a clone that verified no tip yet starts from HEAD.
fn verify_incoming(
    repo: &Path,
    branch: &str,
    fetched: &str,
    signing: &Signing,
    label: &str,
) -> Result<()> {
    let last_verified = git::run(
        repo,
        &["rev-parse", "--verify", "--quiet", &verified_ref(branch)],
    )
    .ok();
    let approved = std::fs::read_to_string(&signing.approved).unwrap_or_default();
    if !git::has_commits(repo) {
        if under_signing(repo, fetched)? {
            report_untrusted(first_untrusted(repo, fetched, &approved, true)?, label)?;
        }
        return Ok(());
    }
    // The remote may only move forward from the tip this Mac last verified.
    // A rewritten history could restart from a point where a revoked Mac was
    // still trusted, so it is refused before any commit is checked.
    if let Some(seen) = &last_verified
        && !git::succeeds(repo, &["merge-base", "--is-ancestor", seen, fetched])
    {
        return Err(Error::new(format!(
            "{label}: the remote history was rewritten since the last sync, so nothing was pulled. Check the vault remote before syncing again"
        )));
    }
    let range = format!("{}..{fetched}", last_verified.as_deref().unwrap_or("HEAD"));
    report_untrusted(first_untrusted(repo, &range, &approved, false)?, label)
}

fn verify_first_signing(repo: &Path, fetched: &str, label: &str) -> Result<()> {
    let range = if git::has_commits(repo) {
        format!("HEAD..{fetched}")
    } else {
        fetched.to_string()
    };
    report_untrusted(first_untrusted(repo, &range, "", true)?, label)
}

fn report_untrusted(untrusted: Option<Untrusted>, label: &str) -> Result<()> {
    match untrusted {
        None => Ok(()),
        Some(Untrusted {
            commit,
            merge: true,
        }) => Err(Error::new(format!(
            "{label}: incoming merge commit {} is not allowed in the vault, so nothing was pulled",
            &commit[..commit.len().min(10)]
        ))),
        Some(Untrusted { commit, .. }) => Err(Error::new(format!(
            "{label}: commit {} on the remote has no trusted signature, so nothing was pulled. If a new machine joined, run `az key approve <machine>` and sync again",
            &commit[..commit.len().min(10)]
        ))),
    }
}

struct Untrusted {
    commit: String,
    merge: bool,
}

// The oldest commit of `range` that no trusted signer signed. A signer is
// trusted for a commit when the commit's parent lists it or `extra` names it.
// With `from_first_signer`, a commit with no parent under signing is free:
// that history had no signer to sign it.
fn first_untrusted(
    repo: &Path,
    range: &str,
    extra: &str,
    from_first_signer: bool,
) -> Result<Option<Untrusted>> {
    let commits = git::run(
        repo,
        &["rev-list", "--parents", "--reverse", "--topo-order", range],
    )?;
    let signers_file = TempSigners::create(&git_dir(repo)?)?;
    let mut checked = !from_first_signer;
    for line in commits.lines() {
        let mut parts = line.split_whitespace();
        let Some(commit) = parts.next() else {
            continue;
        };
        let parents: Vec<&str> = parts.collect();
        for parent in &parents {
            if checked {
                break;
            }
            checked = under_signing(repo, parent)?;
        }
        // Sync always rebases. A merge commit could carry a revoked signer on
        // one parent while passing verification against the other.
        if checked && parents.len() > 1 {
            return Ok(Some(Untrusted {
                commit: commit.to_string(),
                merge: true,
            }));
        }
        if !checked {
            continue;
        }
        let mut trusted = match parents.first() {
            Some(parent) => signers_at(repo, parent)?,
            None => String::new(),
        };
        trusted.push_str(extra);
        signers_file.write(&trusted)?;
        let config = format!("gpg.ssh.allowedSignersFile={}", signers_file.0.display());
        if !ssh_signed(repo, commit)
            || !git::succeeds(repo, &["-c", &config, "verify-commit", commit])
        {
            return Ok(Some(Untrusted {
                commit: commit.to_string(),
                merge: false,
            }));
        }
    }
    Ok(None)
}

// From the first commit whose parent is under signing on, every commit to
// push must pass the rule of verify_incoming. This machine's own signer
// counts too: the other machines approve a new one by hand, and
// `az key approve` reads its signer from the remote. A commit that fails, as
// one made before this machine had a key, is signed again. With no key it
// stays here and nothing is pushed.
fn sign_outgoing(
    repo: &Path,
    base: Option<&str>,
    tip: String,
    machine: &str,
    read_signing: impl Fn() -> Result<Option<Signing>>,
    label: &str,
) -> Result<String> {
    let range = |tip: &str| match base {
        Some(base) => format!("{base}..{tip}"),
        None => tip.to_string(),
    };
    // Most pushes pass on the signers that the vault lists, and a push of
    // nothing passes at once. Only the rest reads this machine's key.
    if first_untrusted(repo, &range(&tip), "", true)?.is_none() {
        return Ok(tip);
    }
    let signing = read_signing();
    let trusted = match &signing {
        Ok(Some(signing)) => {
            let mut trusted = std::fs::read_to_string(&signing.approved).unwrap_or_default();
            trusted.push('\n');
            trusted.push_str(&keys::signer_line(machine, &signing.key)?);
            trusted.push('\n');
            trusted
        }
        _ => String::new(),
    };
    let Some(bad) = first_untrusted(repo, &range(&tip), &trusted, true)? else {
        return Ok(tip);
    };
    let Some(signing) = signing? else {
        return Err(Error::new(format!(
            "{label}: this machine has no signing key, so its commits stay here and nothing was pushed. Run `az key init`, then sync again"
        )));
    };
    let parent = git::run(
        repo,
        &["rev-parse", "--verify", &format!("{}^", bad.commit)],
    )?;
    // A replay would flatten a merge, so the commits to sign hold none.
    let merge = git::run(
        repo,
        &[
            "rev-list",
            "--merges",
            "-n",
            "1",
            &format!("{parent}..{tip}"),
        ],
    )?;
    if bad.merge || !merge.is_empty() {
        let merge = if bad.merge { bad.commit } else { merge };
        return Err(Error::new(format!(
            "{label}: merge commit {} is not allowed in the vault, so nothing was pushed",
            &merge[..merge.len().min(10)]
        )));
    }
    sign_again(repo, &parent, &signing, label)?;
    let tip = git::run(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    match first_untrusted(repo, &range(&tip), &trusted, true)? {
        None => Ok(tip),
        Some(Untrusted { commit, .. }) => Err(Error::new(format!(
            "{label}: commit {} has no trusted signature, so nothing was pushed",
            &commit[..commit.len().min(10)]
        ))),
    }
}

// Replays each commit after `base` onto its own parent, signed with this
// machine's key. A replay onto the same parent keeps each tree and the order.
// The merge backend keeps a commit that starts empty, whatever backend the
// user's git config picks.
fn sign_again(repo: &Path, base: &str, signing: &Signing, label: &str) -> Result<()> {
    let config = signing.git_config();
    let mut rebase: Vec<&str> = config.iter().map(String::as_str).collect();
    rebase.extend([
        "rebase",
        "--quiet",
        "--merge",
        "--force-rebase",
        "--onto",
        base,
        base,
    ]);
    let Err(e) = git::run(repo, &rebase) else {
        return Ok(());
    };
    let git_dir = git_dir(repo)?;
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        let _ = git::run(repo, &["rebase", "--abort"]);
    }
    Err(Error::new(format!(
        "{label}: signing the commits to push failed, so nothing was pushed: {e}"
    )))
}

struct TempSigners(PathBuf);

impl TempSigners {
    fn create(dir: &Path) -> Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = dir.join(format!(
            "a3t-signers-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(TempSigners(path))
    }

    fn write(&self, text: &str) -> Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.0)?;
        file.write_all(text.as_bytes())?;
        Ok(())
    }
}

impl Drop for TempSigners {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// The commit that a ref names, None when the ref does not exist. A pattern
// of for-each-ref also matches the refs below it, so only the exact name
// counts. A failed read is an error, never a missing ref.
fn ref_target(repo: &Path, name: &str) -> Result<Option<String>> {
    let refs = git::run(
        repo,
        &["for-each-ref", "--format=%(refname) %(objectname)", name],
    )?;
    Ok(refs.lines().find_map(|line| {
        let (refname, id) = line.rsplit_once(' ')?;
        (refname == name).then(|| id.to_string())
    }))
}

fn verified_ref(branch: &str) -> String {
    format!("refs/a3t/verified/{branch}")
}

// True once a commit in the history of `revision` listed a signer. Only an
// entry under the folder counts: the pathspec `signers/` never matches a
// file named `signers`. A peer with a key verifies every commit, also after
// the last signer is removed, so a vault that was signed once stays signed.
// The signing state of a sync and the push gate both decide with this.
fn under_signing(repo: &Path, revision: &str) -> Result<bool> {
    let touched = git::run(
        repo,
        &[
            "rev-list",
            "-n",
            "1",
            "--full-history",
            revision,
            "--",
            "signers/",
        ],
    )?;
    Ok(!touched.is_empty())
}

// A path that the tree lacks lists nothing. A failed read is an error, so
// it can never turn the signing checks off.
fn signers_at(repo: &Path, revision: &str) -> Result<String> {
    let mut out = String::new();
    for path in git::run(repo, &["ls-tree", "--name-only", revision, "signers/"])?.lines() {
        out.push_str(&git::run(repo, &["show", &format!("{revision}:{path}")])?);
        out.push('\n');
    }
    Ok(out)
}

// Only an SSH signature in the commit header counts. Git would also accept
// an OpenPGP signature from the local GPG keyring without reading the
// vault's signer list, and the message could quote the SSH marker.
fn ssh_signed(repo: &Path, commit: &str) -> bool {
    git::run(repo, &["cat-file", "commit", commit]).is_ok_and(|body| {
        body.lines()
            .take_while(|l| !l.is_empty())
            .any(|l| l == "gpgsig -----BEGIN SSH SIGNATURE-----")
    })
}

// An approval only bridges the time until the vault itself lists the new
// signer. Once it does, the local approval goes, so removing a Mac from the
// vault also ends its trust here.
fn drop_settled_approvals(repo: &Path, signing: &Signing) -> Result<()> {
    let Ok(approved) = std::fs::read_to_string(&signing.approved) else {
        return Ok(());
    };
    let mut vault_signers = String::new();
    // A file with no approval keeps none, whatever the vault lists.
    let listed = if approved.lines().any(|l| !l.trim().is_empty()) {
        git::run(repo, &["ls-tree", "--name-only", "HEAD", "signers/"]).unwrap_or_default()
    } else {
        String::new()
    };
    for path in listed.lines() {
        vault_signers.push_str(&git::run(repo, &["show", &format!("HEAD:{path}")])?);
        vault_signers.push('\n');
    }
    let kept: String = approved
        .lines()
        .filter(|l| !l.trim().is_empty() && !vault_signers.lines().any(|v| v.trim() == l.trim()))
        .map(|l| format!("{l}\n"))
        .collect();
    if kept != approved {
        crate::fs_util::write_atomic(&signing.approved, kept.as_bytes(), Some(0o600), true)?;
    }
    Ok(())
}

// The web view serves the store. A symlink in it could point the server
// outside the store, and a disk that folds case or Unicode makes any folder
// name a possible alias of a served one, so the store carries no symlink.
// A submodule would bring in a tree that this check never reads.
#[derive(Clone, Copy, PartialEq)]
pub enum Links {
    Refuse,
    Carry,
}

fn refuse_links(
    repo: &Path,
    listing: &[&str],
    links: Links,
    label: &str,
    whose: &str,
) -> Result<()> {
    if links == Links::Carry {
        return Ok(());
    }
    let mut args = listing.to_vec();
    args.push("-z");
    refuse_listed_links(&git::run(repo, &args)?, label, whose)
}

fn refuse_listed_links(out: &str, label: &str, whose: &str) -> Result<()> {
    let found: Vec<&str> = out
        .split('\0')
        .filter(|entry| entry.starts_with("120000 ") || entry.starts_with("160000 "))
        .filter_map(|entry| entry.split_once('\t').map(|(_, path)| path))
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: {whose} a symlink or a submodule, so nothing was synced: {}. Replace it with the files themselves",
        found.join(", ")
    )))
}

// The commit takes tracked files from the working tree, so a file that git
// tracks in a machine-only folder would leave this machine with it. Sync
// does not untrack it: the deletion would remove it on the other machines.
fn refuse_machine_only(index: &str, machine_only: &[&str], repo: &Path, label: &str) -> Result<()> {
    let tracked: Vec<&str> = index
        .split('\0')
        .filter_map(|entry| entry.split_once('\t').map(|(_, path)| path))
        .filter(|path| machine_only.iter().any(|p| glob_holds(p, path)))
        .collect();
    if tracked.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: git tracks files that stay on this machine, so nothing was synced: {}. In {}, untrack each with `git rm --cached` and commit that, then sync again",
        tracked.join(", "),
        repo.display()
    )))
}

// True when `path` is inside a folder that `pattern` names. Each `*` stands
// for one whole path segment, as in a glob pathspec.
fn glob_holds(pattern: &str, path: &str) -> bool {
    let wanted: Vec<&str> = pattern.split('/').collect();
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() > wanted.len() && wanted.iter().zip(&parts).all(|(w, p)| *w == "*" || w == p)
}

// Each step that stages, compares or commits leaves out the machine-only
// folders and the held paths. The held paths can be many, so every list of
// pathspecs goes to git on its input, one per NUL. A held path is literal:
// a name with `*`, `[` or a leading `:` names only itself.
fn pathspecs<'a>(
    positive: impl IntoIterator<Item = &'a str>,
    machine_only: &[&str],
    held: &[String],
) -> Vec<u8> {
    let mut list: Vec<String> = positive
        .into_iter()
        .map(|p| format!(":(literal){p}"))
        .collect();
    list.extend(
        machine_only
            .iter()
            .map(|p| format!(":(exclude,glob){p}/**")),
    );
    list.extend(held.iter().map(|p| format!(":(exclude,literal){p}")));
    let mut bytes = Vec::new();
    for spec in list {
        bytes.extend(spec.as_bytes());
        bytes.push(0);
    }
    bytes
}

const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

// A held path that the owner or an earlier run staged leaves the index. The
// working file stays as it is, and a second run changes nothing.
fn unstage(repo: &Path, held: &[String]) -> Result<()> {
    if held.is_empty() {
        return Ok(());
    }
    let mut list = Vec::new();
    for path in held {
        list.extend(format!(":(literal){path}").as_bytes());
        list.push(0);
    }
    let mut args = if git::has_commits(repo) {
        vec!["reset", "--quiet"]
    } else {
        vec!["rm", "--cached", "--quiet", "--ignore-unmatch"]
    };
    args.extend(FROM_INPUT);
    git::run_input(repo, &args, &list)?;
    Ok(())
}

fn commit_owned(pass: Pass, signing: Option<&Signing>) -> Result<Option<Made>> {
    let Pass {
        repo,
        owned,
        links,
        label,
        machine,
        machine_only,
        held,
        ..
    } = pass;
    let present: Vec<&str> = owned
        .iter()
        .copied()
        .filter(|p| {
            repo.join(p).exists()
                || !git::run(repo, &["ls-files", "--", p])
                    .unwrap_or_default()
                    .is_empty()
                || !git::run(repo, &["ls-tree", "--name-only", "HEAD", "--", p])
                    .unwrap_or_default()
                    .is_empty()
        })
        .collect();
    unstage(repo, held)?;
    if !present.is_empty() {
        let mut add = vec!["add", "-A"];
        add.extend(FROM_INPUT);
        git::run_input(
            repo,
            &add,
            &pathspecs(present.iter().copied(), machine_only, held),
        )?;
    }
    if links == Links::Refuse || !machine_only.is_empty() {
        let index = git::run(repo, &["ls-files", "-s", "-z"])?;
        if links == Links::Refuse {
            refuse_listed_links(&index, label, "this machine has")?;
        }
        refuse_machine_only(&index, machine_only, repo, label)?;
    }
    // The commit names a3t's paths, so an entry that another process stages
    // after the foreign-change check stays staged and is never pushed. A
    // held path that another process stages is left out the same way.
    let mut diff = vec!["diff", "--cached", "--name-only", "-z", "--"];
    diff.extend(&present);
    let changed = if present.is_empty() {
        String::new()
    } else {
        git::run_raw(repo, &diff)?
    };
    let staged: Vec<&str> = present
        .iter()
        .copied()
        .filter(|p| {
            changed.split('\0').any(|path| {
                (path == *p || path.starts_with(&format!("{p}/")))
                    && !held.iter().any(|h| h == path)
                    && !machine_only.iter().any(|m| glob_holds(m, path))
            })
        })
        .collect();
    if staged.is_empty() {
        return Ok(None);
    }
    let message = format!("{COMMIT_PREFIX}{machine}");
    let config = signing.map(Signing::git_config).unwrap_or_default();
    let mut commit: Vec<&str> = config.iter().map(String::as_str).collect();
    commit.extend(["commit", "-m", &message]);
    commit.extend(FROM_INPUT);
    let said = git::run_input(
        repo,
        &commit,
        &pathspecs(staged.iter().copied(), machine_only, held),
    )?;
    let commit = git::branch(repo)
        .ok()
        .and_then(|branch| named_in(repo, &branch, &said));
    Ok(Some(Made { commit }))
}

// The commit of this run. Its id comes from what `git commit` printed, never
// from HEAD: another git process can move HEAD right after the commit. None
// when the line has another form, and the sync then fetches first.
struct Made {
    commit: Option<String>,
}

// The first line of `git commit` is `[<branch> <short id>] <subject>`. The
// name of the branch is cut by its length: a name can hold `]` and a space
// cannot be in it, so only this form finds the id.
fn named_in(repo: &Path, branch: &str, said: &str) -> Option<String> {
    let rest = said.lines().next()?.strip_prefix('[')?;
    let rest = rest.strip_prefix(branch)?.strip_prefix(' ')?;
    let rest = rest.strip_prefix("(root-commit) ").unwrap_or(rest);
    let short = rest.split_once(']')?.0;
    if short.len() < 4 || !short.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let commit = format!("{short}^{{commit}}");
    // A tag or a branch can have the short id as its name, and git reads a
    // name before an id.
    git::run(repo, &["rev-parse", "--verify", "--quiet", &commit])
        .ok()
        .filter(|full| full.starts_with(short))
}

// The rule of `git pull --rebase` (builtin/pull.c, get_rebase_newbase_and_upstream),
// so sync replays what git pull would. The tracking ref's reflog marks
// commits the remote once held, so one that the remote withdrew is dropped.
// The fork point is ignored only when it is the merge base of HEAD, the
// fetched commit and itself. With no merge base at all, as after the remote
// restarted from a new root, git keeps the fork point.
fn fork_point(repo: &Path, tracking: &str, fetched: &str) -> Option<String> {
    let fork = git::run(repo, &["merge-base", "--fork-point", tracking, "HEAD"]).ok()?;
    let fork = fork.trim();
    if fork.is_empty() {
        return None;
    }
    match git::run(repo, &["merge-base", "--octopus", "HEAD", fetched, fork]) {
        Ok(base) if base.trim() == fork => None,
        _ => Some(fork.to_string()),
    }
}

// Every form takes the commit that sync already checked, so no second fetch
// can bring in a tree that skipped the checks.
fn pull_rebase(
    pass: Pass,
    branch: &str,
    fetched: &str,
    signing: Option<&Signing>,
) -> Result<Vec<String>> {
    let Pass {
        repo,
        label,
        derived,
        held,
        ..
    } = pass;
    let config = signing.map(Signing::git_config).unwrap_or_default();
    let tracking = format!("refs/remotes/origin/{branch}");
    let upstream = fork_point(repo, &tracking, fetched).unwrap_or_else(|| fetched.to_string());
    let mut taken = Vec::new();
    if !git::has_commits(repo) {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["checkout", "--quiet", "-B", branch, fetched]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else if held.is_empty() {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["rebase", "--quiet", "--onto", fetched, &upstream]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else {
        pull_keeping(pass, fetched, &upstream, &config, &mut taken)?;
    }
    // The next fork point is read from this ref's reflog.
    git::run(repo, &["update-ref", "-m", "a3t: sync", &tracking, fetched])?;
    Ok(taken)
}

// Runs one step of a pull in `dir`, which is the clone or a worktree of it.
// A stop on a conflict ends with the rebase aborted, so `dir` is as before.
fn replay_in(
    repo: &Path,
    dir: &Path,
    pull: &[&str],
    config: &[String],
    derived: Option<&Derived>,
    label: &str,
    taken: &mut Vec<String>,
) -> Result<()> {
    let failure = match (git::run(dir, pull), derived) {
        (Ok(_), _) => None,
        (Err(e), None) => Some(e),
        (Err(e), Some(derived)) => match take_remote_side(dir, config, derived, taken) {
            Resolution::Resolved => None,
            Resolution::Refused => Some(e),
            Resolution::Failed(next) => Some(next),
        },
    };
    let Some(e) = failure else {
        return Ok(());
    };
    let unmerged = unmerged_files(dir);
    let git_dir = git_dir(dir)?;
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        let _ = git::run(dir, &["rebase", "--abort"]);
    }
    if unmerged.is_empty() {
        return Err(Error::new(format!("{label}: pull failed: {e}")));
    }
    Err(Error::new(format!(
        "{label}: sync stopped on a conflict in {unmerged}. Nothing was overwritten. Resolve it in {}, then sync again",
        repo.display()
    )))
}

// A held file keeps its local edit, so the tree is not clean and a rebase
// in place refuses. The local commits are replayed in a worktree of their
// own. Then `reset --keep` moves the branch: it changes only the files that
// differ between the two commits, and it refuses as a whole when one of them
// has a local edit or is an untracked file. A held file is never overwritten
// and never set aside, and a refused pull leaves the clone as it was.
fn pull_keeping(
    pass: Pass,
    fetched: &str,
    upstream: &str,
    config: &[String],
    taken: &mut Vec<String>,
) -> Result<()> {
    let Pass {
        repo,
        label,
        derived,
        held,
        ..
    } = pass;
    let ahead = git::run(repo, &["rev-list", "--count", &format!("{upstream}..HEAD")])?;
    let tip = if ahead.trim() == "0" {
        fetched.to_string()
    } else {
        let replay = Replay::add(repo)?;
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["rebase", "--quiet", "--onto", fetched, upstream]);
        replay_in(repo, &replay.dir, &pull, config, derived, label, taken)?;
        git::run(&replay.dir, &["rev-parse", "--verify", "HEAD^{commit}"])?
    };
    let Err(e) = git::run(repo, &["reset", "--quiet", "--keep", &tip]) else {
        return Ok(());
    };
    let changed = git::run_raw(
        repo,
        &["diff", "--name-only", "--no-renames", "-z", "HEAD", &tip],
    )
    .unwrap_or_default();
    let hit: Vec<&str> = changed
        .split('\0')
        .filter(|p| held.iter().any(|h| h == p))
        .collect();
    if hit.is_empty() {
        return Err(Error::new(format!("{label}: pull failed: {e}")));
    }
    Err(Error::new(format!(
        "{label}: sync stopped: the remote changed {}, which this sync held back with a local edit. Nothing was pulled and nothing was overwritten. Bring the edit into the remote version by hand, then sync again",
        hit.join(", ")
    )))
}

// A worktree for the replay of local commits, in the git folder of the
// clone. One that a killed run left is removed first.
struct Replay<'a> {
    repo: &'a Path,
    dir: PathBuf,
}

impl<'a> Replay<'a> {
    fn add(repo: &'a Path) -> Result<Self> {
        let dir = git_dir(repo)?.join("a3t-replay");
        let replay = Replay { repo, dir };
        replay.remove();
        let path = replay.dir.to_string_lossy().into_owned();
        git::run(
            repo,
            &["worktree", "add", "--quiet", "--detach", &path, "HEAD"],
        )?;
        Ok(replay)
    }

    fn remove(&self) {
        let path = self.dir.to_string_lossy();
        let _ = git::run(self.repo, &["worktree", "remove", "--force", &path]);
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = git::run(self.repo, &["worktree", "prune"]);
    }
}

impl Drop for Replay<'_> {
    fn drop(&mut self) {
        self.remove();
    }
}

enum Resolution {
    Resolved,
    Refused,
    Failed(Error),
}

// Resolves each stop of the rebase whose conflicts all sit in derived files,
// by taking the remote side. Refused leaves the rebase for the caller to
// abort with the conflict it stopped on.
fn take_remote_side(
    repo: &Path,
    config: &[String],
    derived: &Derived,
    taken: &mut Vec<String>,
) -> Resolution {
    let rebasing = || {
        git_dir(repo)
            .is_ok_and(|d| d.join("rebase-merge").exists() || d.join("rebase-apply").exists())
    };
    // A rebase that never started failed for another reason.
    if !rebasing() {
        return Resolution::Refused;
    }
    let mut last = None;
    while rebasing() {
        let paths: Vec<String> =
            git::run_raw(repo, &["diff", "--name-only", "--diff-filter=U", "-z"])
                .unwrap_or_default()
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(String::from)
                .collect();
        if paths.is_empty() {
            return last.map_or(Resolution::Refused, Resolution::Failed);
        }
        if !paths
            .iter()
            .all(|p| (derived.matches)(p) && stages_from_one_path(repo, p) && !renamed(repo, p))
        {
            return Resolution::Refused;
        }
        for path in &paths {
            let step = if stage(repo, path, 2).is_some() {
                git::run(
                    repo,
                    &["--literal-pathspecs", "checkout", "--ours", "--", path],
                )
                .and_then(|_| git::run(repo, &["--literal-pathspecs", "add", "--", path]))
            } else {
                git::run(repo, &["--literal-pathspecs", "rm", "--quiet", "--", path])
            };
            if let Err(e) = step {
                return Resolution::Failed(e);
            }
            taken.push(path.clone());
        }
        let empty = git::run(repo, &["diff", "--cached", "--quiet"]).is_ok();
        let mut next: Vec<&str> = config.iter().map(String::as_str).collect();
        next.extend(["rebase", if empty { "--skip" } else { "--continue" }]);
        // GIT_EDITOR overrides core.editor, so an inherited GIT_EDITOR=false
        // would fail `rebase --continue` unless set in the environment.
        last = git::run_with(repo, &next, &[("GIT_EDITOR", "true")]).err();
        if !rebasing() {
            return last.map_or(Resolution::Resolved, Resolution::Failed);
        }
    }
    Resolution::Resolved
}

// Git can record a rename at the new path, so a stage can hold another
// file's content. Each stage must be what its commit holds at this path:
// the merge base, the remote side, and the commit being applied.
fn stages_from_one_path(repo: &Path, path: &str) -> bool {
    [(1, "REBASE_HEAD^"), (2, "HEAD"), (3, "REBASE_HEAD")]
        .into_iter()
        .all(|(n, commit)| {
            let held = git::run(
                repo,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{commit}:{path}"),
                ],
            )
            .ok();
            stage(repo, path, n) == held
        })
}

// A rename into or out of the path on either side, as the rebase's merge
// sees it from the parent of the commit being applied. Directory renames
// move a stage to a path its commit does not hold, which
// stages_from_one_path catches.
fn renamed(repo: &Path, path: &str) -> bool {
    ["HEAD", "REBASE_HEAD"].into_iter().any(|side| {
        let Ok(changes) = git::run_raw(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--name-status",
                "-M",
                "-l0",
                "-z",
                "REBASE_HEAD^",
                side,
            ],
        ) else {
            return true;
        };
        let mut fields = changes.split('\0').filter(|f| !f.is_empty());
        while let Some(status) = fields.next() {
            if status.starts_with(['R', 'C']) {
                let (from, to) = (fields.next(), fields.next());
                if from == Some(path) || to == Some(path) {
                    return true;
                }
            } else {
                fields.next();
            }
        }
        false
    })
}

fn stage(repo: &Path, path: &str, n: u8) -> Option<String> {
    let listed = git::run_raw(
        repo,
        &["--literal-pathspecs", "ls-files", "-u", "-z", "--", path],
    )
    .ok()?;
    listed.split('\0').find_map(|entry| {
        let (meta, name) = entry.split_once('\t')?;
        let mut fields = meta.split(' ');
        let (_mode, id, number) = (fields.next()?, fields.next()?, fields.next()?);
        (name == path && number == n.to_string()).then(|| id.to_string())
    })
}

// True when a sync of the store has work: HEAD or the remote tip is not the
// tip that the last sync saw. HEAD is read first, so a commit that waits to
// go out costs no connection. The rest costs one `ls-remote` and takes no
// turn, so a wait can look often while other runs sync. A clone with no
// remote, or a remote with no such branch yet, counts as work: only a sync
// tells what is wrong or sends the branch.
pub fn store_has_work(home: &Home) -> Result<bool> {
    let repo = &home.root;
    if !repo.join(".git").exists() || git::origin(repo).is_none() {
        return Ok(true);
    }
    let read = |name: &str| git::run(repo, &["rev-parse", "--verify", "--quiet", name]).ok();
    let Some(seen) = read(&format!("{SEEN}^{{commit}}")) else {
        return Ok(true);
    };
    if read("HEAD^{commit}").as_deref() != Some(seen.as_str()) {
        return Ok(true);
    }
    let branch = git::branch(repo)?;
    Ok(remote_head(repo, &branch)?.as_deref() != Some(seen.as_str()))
}
