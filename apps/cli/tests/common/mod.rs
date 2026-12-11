#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct Sandbox {
    pub root: PathBuf,
}

impl Sandbox {
    pub fn new() -> Sandbox {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("a3t-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::write(
            root.join("gitconfig"),
            format!(
                "[user]\n\tname = t\n\temail = t@example.invalid\n[core]\n\texcludesfile = {}\n[init]\n\tdefaultBranch = main\n",
                root.join("global-ignore").display()
            ),
        )
        .unwrap();
        for remote in ["store.git", "vault.git"] {
            git(
                &root,
                &["init", "--quiet", "--bare", "--initial-branch=main", remote],
            );
        }
        Sandbox { root }
    }

    pub fn remote(&self, name: &str) -> String {
        self.root.join(name).display().to_string()
    }

    pub fn a3t_home(&self, machine: &str) -> PathBuf {
        self.root.join("home").join(format!("a3t-{machine}"))
    }

    pub fn az(&self, machine: &str, cwd: &Path, args: &[&str]) -> Output {
        self.run_as(env!("CARGO_BIN_EXE_az"), machine, cwd, args)
    }

    pub fn run_as(&self, bin: &str, machine: &str, cwd: &Path, args: &[&str]) -> Output {
        self.command(bin, machine, cwd, args).output().unwrap()
    }

    pub fn command(&self, bin: &str, machine: &str, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .current_dir(cwd)
            .env("HOME", self.root.join("home"))
            .env("A3T_HOME", self.a3t_home(machine))
            .env("A3T_MACHINE", machine)
            .env("TMPDIR", self.tmp())
            .env(
                "A3T_CONFIG_DIR",
                self.root.join("home").join(format!("config-{machine}")),
            )
            .env(
                "A3T_RECOVERY_FILE",
                self.root.join("home").join(format!("recovery-{machine}")),
            )
            .env("A3T_IDENTITY_KEYCHAIN_FILE", self.identity_file(machine))
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR");
        for var in REPO_VARS.iter().chain(&AGENT_VARS) {
            cmd.env_remove(var);
        }
        cmd
    }

    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        git_env(&self.root, dir, args)
    }

    pub fn setup(&self, machine: &str) {
        let out = self.az(
            machine,
            &self.root,
            &[
                "setup",
                "--store-remote",
                &self.remote("store.git"),
                "--vault-remote",
                &self.remote("vault.git"),
                "--owner",
                "sam",
                "--hub-namespace",
                "acme",
                "--hub-token",
                "HUB_TOKEN",
            ],
        );
        assert_ok(&out);
    }

    pub fn repo(&self, name: &str, toml: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        git_env(&self.root, &dir, &["init", "--quiet"]);
        std::fs::write(dir.join("az.toml"), toml).unwrap();
        dir
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

// A test may run under a git hook or `rebase --exec`, which export these.
// Inherited, they send the sandbox's git calls to the real repo. The list is
// what `git rev-parse --local-env-vars` prints, plus GIT_NAMESPACE.
pub const REPO_VARS: [&str; 16] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

// A test may run inside an agent shell, which exports these. Inherited, they
// give every reply and record the name of that agent.
pub const AGENT_VARS: [&str; 6] = [
    "A3T_AGENT",
    "CODEX_THREAD_ID",
    "GROK_SESSION_ID",
    "ANTIGRAVITY_CONVERSATION_ID",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDECODE",
];

pub fn git_command() -> Command {
    let mut cmd = Command::new("git");
    for var in REPO_VARS {
        cmd.env_remove(var);
    }
    // A test commit must not need the git identity of the machine it runs on.
    for who in ["AUTHOR", "COMMITTER"] {
        cmd.env(format!("GIT_{who}_NAME"), "t");
        cmd.env(format!("GIT_{who}_EMAIL"), "t@example.invalid");
    }
    cmd
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_command()
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn git_env(sandbox_root: &Path, dir: &Path, args: &[&str]) -> String {
    let out = git_command()
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", sandbox_root.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn assert_ok(out: &Output) {
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

pub fn which(name: &str) -> Result<PathBuf, ()> {
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|p| p.join(name))
                .find(|p| p.is_file())
        })
        .ok_or(())
}

pub fn page_of(s: &Sandbox, machine: &str, path: &str) -> String {
    let (status, body) = served(s, machine, path);
    assert_eq!(status, 200, "{path}: {body}");
    body
}

pub fn served(s: &Sandbox, machine: &str, path: &str) -> (u16, String) {
    use std::io::BufRead;
    let mut child = s
        .command(
            env!("CARGO_BIN_EXE_az"),
            machine,
            &s.root,
            &["serve", "--listen", "127.0.0.1:0"],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let addr = line
        .trim()
        .strip_prefix("listening on ")
        .unwrap()
        .to_string();
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut resp = agent.get(&format!("http://{addr}{path}")).call().unwrap();
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    let _ = child.kill();
    let _ = child.wait();
    (status, body)
}

pub fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Sandbox {
    pub fn az_input(&self, machine: &str, cwd: &Path, args: &[&str], input: &str) -> Output {
        use std::io::Write;
        let mut child = self
            .command(env!("CARGO_BIN_EXE_az"), machine, cwd, args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    pub fn tmp(&self) -> PathBuf {
        let dir = self.root.join("tmp");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn config_dir(&self, machine: &str) -> PathBuf {
        self.root.join("home").join(format!("config-{machine}"))
    }

    // Stands in for the keychain item that holds the machine key.
    pub fn identity_file(&self, machine: &str) -> PathBuf {
        self.root
            .join("home")
            .join(format!("keychain-identity-{machine}"))
    }

    pub fn machine(&self, machine: &str) -> PathBuf {
        self.setup(machine);
        assert_ok(&self.az(machine, &self.root, &["key", "init"]));
        self.repo(&format!("app-{machine}"), "[project]\nname = \"app\"\n")
    }
}

// A `git` in front of the real one that logs each command that opens a
// connection to the remote. With BEFORE_FIRST_PUSH it runs that script one
// time, right before the first push.
pub fn counting_git(s: &Sandbox) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let real = which("git").unwrap();
    let bin = s.root.join("counting-bin");
    let log = s.root.join("network.log");
    write(
        &bin.join("git"),
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in ls-remote|fetch|push) echo \"$a\" >> \"{log}\"; if [ \"$a\" = push ] && [ -n \"$BEFORE_FIRST_PUSH\" ] && [ ! -e \"{log}.raced\" ]; then : > \"{log}.raced\"; sh \"$BEFORE_FIRST_PUSH\"; fi; break;; esac; done\nexec \"{real}\" \"$@\"\n",
            log = log.display(),
            real = real.display(),
        ),
    );
    std::fs::set_permissions(bin.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

pub fn path_with(bin: &Path) -> std::ffi::OsString {
    std::env::join_paths(
        std::iter::once(bin.to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap()
}

// A `gh` that serves `release download` from <root>/releases/<tag>/, where
// <root>/releases/latest names the latest tag. It logs each call, and the
// mode of each --dir in <root>/gh-dirs.log. With FAKE_GH_NO_LOGIN, `auth
// status` and each download fail. FAKE_GH_DURING_ARCHIVE names a script that
// it runs before it serves an archive.
pub fn fake_gh(s: &Sandbox) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let bin = s.root.join("gh-bin");
    let log = s.root.join("gh.log");
    write(
        &bin.join("gh"),
        &format!(
            r#"#!/bin/sh
echo "$*" >> "{log}"
if [ "$1 $2" = "auth status" ]; then
  [ -z "$FAKE_GH_NO_LOGIN" ] || {{ echo "You are not logged into any GitHub hosts." >&2; exit 1; }}
  exit 0
fi
[ "$1 $2" = "release download" ] || {{ echo "fake gh: unknown command: $*" >&2; exit 2; }}
[ -z "$FAKE_GH_NO_LOGIN" ] || {{ echo "HTTP 404: Not Found" >&2; exit 1; }}
shift 2
tag= pattern= dir=.
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) shift ;;
    --pattern) pattern=$2; shift ;;
    --dir) dir=$2; shift ;;
    -*) echo "fake gh: unknown flag $1" >&2; exit 2 ;;
    *) tag=$1 ;;
  esac
  shift
done
[ -n "$tag" ] || tag=$(cat "{releases}/latest")
[ -d "{releases}/$tag" ] || {{ echo "release not found" >&2; exit 1; }}
mkdir -p "$dir"
{{ stat -c %a "$dir" 2>/dev/null || stat -f %Lp "$dir"; }} >> "{dirs}"
case "$pattern" in
  *.tar.gz) [ -z "$FAKE_GH_DURING_ARCHIVE" ] || sh "$FAKE_GH_DURING_ARCHIVE" || exit 1 ;;
esac
found=
for f in "{releases}/$tag"/$pattern; do
  [ -e "$f" ] || continue
  cp "$f" "$dir/" || exit 1
  found=1
done
[ -n "$found" ] || {{ echo "no assets match the file pattern" >&2; exit 1; }}
"#,
            log = log.display(),
            dirs = s.root.join("gh-dirs.log").display(),
            releases = s.root.join("releases").display(),
        ),
    );
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

pub fn release_target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        other => panic!("no release build for {other:?}"),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// Release v<version>: an `az` script that leaves <root>/ran-<version> and
// prints `prints`, packed with tar,
// and a checksum file in the form of sha256sum, with a line for the other
// target first.
pub fn release(s: &Sandbox, version: &str, prints: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = s.root.join("releases").join(format!("v{version}"));
    let staging = s.root.join("staging").join(version);
    write(
        &staging.join("az"),
        &format!(
            "#!/bin/sh\n: > \"{}\"\necho \"{prints}\"\n",
            s.root.join(format!("ran-{version}")).display()
        ),
    );
    std::fs::set_permissions(staging.join("az"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let archive = format!("az-{}.tar.gz", release_target());
    let out = Command::new("tar")
        .arg("-czf")
        .arg(dir.join(&archive))
        .arg("-C")
        .arg(&staging)
        .arg("az")
        .output()
        .unwrap();
    assert_ok(&out);
    let other = if release_target() == "aarch64-apple-darwin" {
        "x86_64-unknown-linux-gnu"
    } else {
        "aarch64-apple-darwin"
    };
    let hash = sha256_hex(&std::fs::read(dir.join(&archive)).unwrap());
    std::fs::write(
        dir.join(format!("az_{version}_checksums.txt")),
        format!("{}  az-{other}.tar.gz\n{hash}  {archive}\n", "1".repeat(64)),
    )
    .unwrap();
    dir
}

pub fn latest(s: &Sandbox, version: &str) {
    write(&s.root.join("releases/latest"), &format!("v{version}\n"));
}
