use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
}

// The shell code that `ag shell <shell>` prints. It defines a function with
// the command's own name, so that `ag worktree cd` (or `ag wt cd`) changes
// the shell's directory, and it loads completion for every command.
// `w3` adds a `w3` function that runs `ag worktree`, for hands used to w3.
pub fn script(shell: Shell, name: &str, exe: &Path, w3: bool) -> String {
    match shell {
        Shell::Zsh => {
            let exe = posix_quote(exe);
            posix_script(
                name,
                &exe,
                &format!("if (( $+functions[compdef] )); then eval \"$(COMPLETE=zsh {exe})\"; fi"),
                w3,
            )
        }
        Shell::Bash => {
            let exe = posix_quote(exe);
            posix_script(name, &exe, &format!("eval \"$(COMPLETE=bash {exe})\""), w3)
        }
        Shell::Fish => fish_script(name, &fish_quote(exe), w3),
    }
}

fn posix_script(name: &str, exe: &str, completion: &str, w3: bool) -> String {
    let alias = if w3 {
        format!("w3() {{\n    {name} worktree \"$@\"\n}}\n")
    } else {
        String::new()
    };
    format!(
        "{name}() {{\n\
        \x20   if [ \"$1\" != \"worktree\" ] && [ \"$1\" != \"wt\" ] || [ \"$2\" != \"cd\" ]; then\n\
        \x20       {exe} \"$@\"\n\
        \x20       return\n\
        \x20   fi\n\
        \x20   local target result\n\
        \x20   target=\"$({exe} \"$@\")\" && result=0 || result=$?\n\
        \x20   if [ \"$result\" -ne 0 ]; then\n\
        \x20       [ -z \"$target\" ] || printf '%s\\n' \"$target\"\n\
        \x20       return \"$result\"\n\
        \x20   fi\n\
        \x20   if [ -d \"$target\" ]; then\n\
        \x20       builtin cd -- \"$target\"\n\
        \x20   else\n\
        \x20       printf '%s\\n' \"$target\"\n\
        \x20   fi\n\
        }}\n\
        {alias}\
        {completion}\n"
    )
}

fn fish_script(name: &str, exe: &str, w3: bool) -> String {
    let alias = if w3 {
        format!("function w3\n    {name} worktree $argv\nend\n")
    } else {
        String::new()
    };
    format!(
        "function {name}\n\
        \x20   if not contains -- \"$argv[1]\" worktree wt; or test \"$argv[2]\" != cd\n\
        \x20       {exe} $argv\n\
        \x20       return\n\
        \x20   end\n\
        \x20   set -l target ({exe} $argv)\n\
        \x20   set -l result $status\n\
        \x20   if test $result -ne 0\n\
        \x20       if test (count $target) -gt 0\n\
        \x20           printf '%s\\n' $target\n\
        \x20       end\n\
        \x20       return $result\n\
        \x20   end\n\
        \x20   if test -d \"$target\"\n\
        \x20       cd \"$target\"\n\
        \x20   else\n\
        \x20       printf '%s\\n' $target\n\
        \x20   end\n\
        end\n\
        {alias}\
        COMPLETE=fish {exe} | source\n"
    )
}

fn posix_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn fish_quote(path: &Path) -> String {
    format!(
        "'{}'",
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const EXE: &str = "/opt/ag/bin/ag";

    #[test]
    fn every_shell_calls_the_binary_by_its_absolute_path() {
        for shell in [Shell::Zsh, Shell::Bash, Shell::Fish] {
            let script = script(shell, "ag", Path::new(EXE), false);
            assert!(script.contains("'/opt/ag/bin/ag'"), "{script}");
            assert!(!script.contains("command ag"), "{script}");
        }
    }

    #[test]
    fn the_scripts_end_in_the_completion_line_of_their_shell() {
        let zsh = script(Shell::Zsh, "ag", Path::new(EXE), false);
        assert!(
            zsh.trim_end().ends_with(
                "if (( $+functions[compdef] )); then eval \"$(COMPLETE=zsh '/opt/ag/bin/ag')\"; fi"
            ),
            "{zsh}"
        );
        let bash = script(Shell::Bash, "ag", Path::new(EXE), false);
        assert!(
            bash.trim_end()
                .ends_with("eval \"$(COMPLETE=bash '/opt/ag/bin/ag')\""),
            "{bash}"
        );
        let fish = script(Shell::Fish, "ag", Path::new(EXE), false);
        assert!(
            fish.trim_end()
                .ends_with("COMPLETE=fish '/opt/ag/bin/ag' | source"),
            "{fish}"
        );
    }

    #[test]
    fn a_quote_in_the_path_is_escaped_for_each_shell() {
        let exe = Path::new("/opt/it's/ag");
        assert!(
            script(Shell::Zsh, "ag", exe, false).contains("'/opt/it'\\''s/ag'"),
            "{}",
            script(Shell::Zsh, "ag", exe, false)
        );
        assert!(
            script(Shell::Fish, "ag", exe, false).contains("'/opt/it\\'s/ag'"),
            "{}",
            script(Shell::Fish, "ag", exe, false)
        );
    }

    #[test]
    fn shell_names_round_trip_through_clap() {
        use clap::ValueEnum;

        assert_eq!(Shell::from_str("zsh", true), Ok(Shell::Zsh));
        assert_eq!(Shell::from_str("bash", true), Ok(Shell::Bash));
        assert_eq!(Shell::from_str("fish", true), Ok(Shell::Fish));
        assert!(Shell::from_str("elvish", true).is_err());
    }

    #[test]
    fn the_function_takes_the_command_name_and_intercepts_worktree_cd() {
        for shell in [Shell::Zsh, Shell::Bash, Shell::Fish] {
            let ag = script(shell, "ag", Path::new(EXE), false);
            assert!(
                ag.starts_with("ag()") || ag.starts_with("function ag\n"),
                "{ag}"
            );
            assert!(
                ag.contains("worktree") && ag.contains("wt") && ag.contains("cd"),
                "{ag}"
            );
            assert!(!ag.contains("w3"), "{ag}");
            let az = script(shell, "az", Path::new(EXE), false);
            assert!(
                az.starts_with("az()") || az.starts_with("function az\n"),
                "{az}"
            );
        }
    }

    #[test]
    fn the_w3_function_runs_ag_worktree() {
        let zsh = script(Shell::Zsh, "ag", Path::new(EXE), true);
        assert!(zsh.contains("w3() {\n    ag worktree \"$@\"\n}\n"), "{zsh}");
        let fish = script(Shell::Fish, "ag", Path::new(EXE), true);
        assert!(
            fish.contains("function w3\n    ag worktree $argv\nend\n"),
            "{fish}"
        );
    }
}
