use crate::{
    details::{self, git_config_outside},
    setup,
    verdict::{self, EmailFacts, Outside},
};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const NEW_GIT: &str = "install git 2.54 or later, e.g. brew install git";

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

// git's own error when it can't read the config it needs everywhere: then it
// dies (exit 128) whatever it is asked, even its version.
pub fn broken_config() -> Option<String> {
    let out = git_config_outside(&["--list"]).filter(|o| o.status.code() == Some(128))?;
    let error = String::from_utf8_lossy(&out.stderr);
    let error = error.trim().replace('\n', "; ");
    Some(format!(
        "git can't read its own config, so it runs nothing: {}; fix: correct that file",
        details::tilde_within(&error)
    ))
}

// One file's keys and values as git reads them, its includes left out: git
// names the key as it matches (a [hook.Angerona] header too), and a bare key
// has no value.
fn git_file_entries(file: &Path) -> Vec<(String, Option<String>)> {
    let Ok(out) = Command::new("git")
        .args(["config", "--no-includes", "--list", "-z", "--file"])
        .arg(file)
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(|entry| match entry.split_once('\n') {
            Some((key, value)) => (key.to_string(), Some(value.to_string())),
            None => (entry.to_string(), None),
        })
        .collect()
}

// The value of one git config key outside any repo; None when unset or git
// can't run.
fn git_outside(key: &str) -> Option<String> {
    let out = git_config_outside(&["--get", key])?;
    let value = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !value.is_empty()).then_some(value)
}

// A boolean as git reads it outside any repo, with yes, on or 1 for true;
// false when unset.
fn git_outside_true(key: &str) -> bool {
    git_config_outside(&["--type=bool", "--get", key])
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
}

// Checks the git settings that keep your details out of pushes and prints each
// problem with the command that fixes it. Exits 1 when there is a problem;
// notes alone don't fail.
pub fn run() -> i32 {
    // Every other check would ask git, and guess.
    if let Some(problem) = broken_config() {
        println!("angerona: problem: {problem}");
        return 1;
    }
    let mut problems = String::new();
    let mut notes = String::new();
    let machine = details::machine();
    let details = details::discover(&machine);
    let facts = details::email_facts(&details);
    check_gits(&mut problems, &mut notes);
    for file in details::unreadable_configs(&machine.config_files) {
        let file = details::tilde(&file);
        problems += &format!(
            "can't read {file}, a git config file that may hold an email of yours, so the hook refuses every push to a public repo; fix: git config --list --file {file} says why\n"
        );
    }
    check_identity(&facts.outside, &mut problems, &mut notes);
    let found = check_hook(&machine, &mut problems, &mut notes);
    check_signing_key(&machine, &mut problems);
    check_names(&machine, &details, &mut notes);
    report(&problems, &notes, found);
    print_emails(&details, &facts);
    println!(
        "angerona: note: turn on your forge's email privacy setting (GitHub: Keep my email addresses private), since commits made on the website skip the hook"
    );
    println!("angerona: repos already public are not rechecked; run angerona scan in each");
    i32::from(!problems.is_empty())
}

// useConfigOnly, so git never guesses an email; a noreply email outside any
// repo, wherever it is set (the system config too), as the push verdict reads
// it; and an includeIf that gives each host its own.
fn check_identity(outside: &Outside, problems: &mut String, notes: &mut String) {
    if !git_outside_true("user.useConfigOnly") {
        *problems += "user.useConfigOnly is not true, so git guesses an email from your host name; fix: git config set --global user.useConfigOnly true\n";
    }

    for key in ["user.email", "author.email", "committer.email"] {
        if let Some(email) = git_outside(key).filter(|e| !details::is_noreply(e)) {
            *problems += &format!(
                "the {key} {email} is a real address, and git commits with it in any repo that sets none; fix: set it to your noreply form <id>+<user>@users.noreply.github.com (one per host, see includeIf)\n"
            );
        }
    }
    if matches!(outside, Outside::Unset) {
        *notes += "no global user.email: with useConfigOnly, git refuses to commit in a repo that sets none; set one per host in an includeIf file as <id>+<user>@users.noreply.github.com\n";
    }

    let includes = git_config_outside(&["--get-regexp", "^includeif\\."])
        .is_some_and(|o| o.status.success() && !o.stdout.is_empty());
    if !includes {
        *notes += "no includeIf in your global git config; give each host its own email with includeIf \"hasconfig:remote.*.url:git@<host>:*/**\" and a path to a file that sets user.email\n";
    }
}

// The hook lines setup writes, and angerona where the hook line looks for it.
// Returns where this shell finds angerona.
pub fn check_hook(
    machine: &details::Machine,
    problems: &mut String,
    notes: &mut String,
) -> Option<String> {
    let file = |origin: &str| details::tilde(origin.strip_prefix("file:").unwrap_or(origin));
    // git itself says which command it runs, and from which file, for every
    // repo outside an includeIf's folders: from / no includeIf applies.
    let used = git_config_outside(&["--show-origin", "-z", "--get", "hook.angerona.command"])
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    // The event takes several values, each with the file it is in here, and an
    // empty one clears those before it.
    let events = git_config_outside(&["--show-origin", "-z", "--get-all", "hook.angerona.event"])
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut cleared_in = None;
    let mut on_push = false;
    let mut fields = events.split('\0');
    while let (Some(origin), Some(event)) = (fields.next(), fields.next()) {
        if event.is_empty() {
            cleared_in = Some(origin);
            on_push = false;
        } else if event == "pre-push" {
            cleared_in = None;
            on_push = true;
        }
    }
    match used.as_deref().and_then(|out| out.split_once('\0')) {
        Some((origin, value)) if on_push => {
            if value.trim_end_matches('\0') != setup::hook_command() {
                *problems += &format!(
                    "hook.angerona.command in {} is not the line angerona setup writes, so a push may go unchecked; fix: remove it there, then angerona setup\n",
                    file(origin)
                );
            }
        }
        _ => match cleared_in {
            Some(origin) => {
                *problems += &format!(
                    "hook.angerona.event is empty in {}, which clears pre-push, so git skips the hook; fix: remove that line there, then angerona setup\n",
                    file(origin)
                );
            }
            None => {
                *problems += "the pre-push hook is missing (hook.angerona.command, hook.angerona.event); fix: angerona setup\n"
            }
        },
    }
    // Every file git may read, includeIf ones too.
    for (file, conditional) in &details::files_once(&machine.config_files) {
        let entries = git_file_entries(file);
        let values = |key: &'static str| {
            entries
                .iter()
                .filter(move |(k, _)| k == key)
                .map(|(_, v)| v.as_deref())
        };
        let shown = details::tilde(&file.display().to_string());
        // git skips the hook when either key is false, in any file it reads,
        // and skips a value it can't read as a boolean. A bare key stops
        // every commit and push with git's own error, so it is left to git.
        // shortcut: each value is judged alone, so a later `= true` that
        // turns the hook back on is still flagged; read git's last value if
        // that misleads.
        for key in ["hook.angerona.enabled", "hook.pre-push.enabled"] {
            for value in values(key).flatten() {
                if details::git_boolean(value) == Some(false) {
                    let value = if value.is_empty() { "empty" } else { value };
                    *problems += &format!(
                        "{key} is {value} in {shown}, so git never runs the hook; fix: remove that line\n"
                    );
                }
            }
        }
        // Which line wins inside an includeIf's folders, only those repos
        // tell.
        if !conditional {
            continue;
        }
        if values("hook.angerona.command").any(|v| v != Some(setup::hook_command().as_str())) {
            *notes += &format!(
                "hook.angerona.command in {shown}, which an includeIf applies to some repos only, is not the line angerona setup writes: pushes from those repos may go unchecked unless a later line overrides it\n"
            );
        }
        let events: Vec<&str> = values("hook.angerona.event").flatten().collect();
        if events
            .iter()
            .rposition(|e| e.is_empty())
            .is_some_and(|i| !events[i..].contains(&"pre-push"))
        {
            *notes += &format!(
                "hook.angerona.event in {shown}, which an includeIf applies to some repos only, clears pre-push: git skips the hook in those repos unless a later line adds it back\n"
            );
        }
    }

    // The hook line's own lookup, under the PATH this shell gives it. From /,
    // as no repo's top: the hook runs from each repo's, where a relative
    // PATH entry finds angerona only by chance.
    let found = Command::new("/bin/sh")
        .args(["-c", "command -v angerona"])
        .current_dir("/")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty());
    if found.is_none() {
        *notes += "angerona is not on your PATH, so the hook checks no push from this shell; fix: add the folder that holds angerona to your PATH\n";
    }
    found
}

// A per-host includeIf file is where a signing key usually lives. A
// key:: value is an SSH public key in full, whose user@host comment an
// SSH signature doesn't carry.
fn check_signing_key(machine: &details::Machine, problems: &mut String) {
    for (key, file) in details::config_values(&machine.config_files, "user.signingkey") {
        if key.contains('@') && !key.starts_with("key::") {
            *problems += &format!(
                "user.signingkey in {} looks like an email, which signs commits with it as the key name; fix: set it to the key fingerprint\n",
                details::tilde(&file)
            );
        }
    }
}

// A login or machine name too common to check, or no machine name at all.
fn check_names(machine: &details::Machine, details: &details::Details, notes: &mut String) {
    for line in &details.weak {
        *notes += line;
        if cfg!(target_os = "macos") && line.starts_with("host ") {
            *notes += "; fix: sudo scutil --set HostName <name>";
        }
        *notes += "\n";
    }
    if machine.hosts.is_empty() {
        *notes += "no machine name found, so it is not checked\n";
    }
}

// Problems, then notes, then where this shell finds angerona.
fn report(problems: &str, notes: &str, found: Option<String>) {
    for line in problems.lines() {
        println!("angerona: problem: {line}");
    }
    for line in notes.lines() {
        println!("angerona: note: {line}");
    }
    if problems.is_empty() {
        println!("angerona: no problems found");
    }
    // Only this shell's PATH is checked here: an app started from the macOS
    // Dock that doesn't load the shell's environment, such as Xcode, gets
    // launchd's, so its pushes aren't checked (see the README).
    if let Some(path) = found {
        println!(
            "angerona: pushes from this shell find angerona at {}",
            details::tilde(&path)
        );
    }
}

// The repo's own email is never reported here, not even as a committer, so
// the list says so, and adds it when only the repo sets it. A noreply one
// is left out, as the list leaves out every noreply address.
fn print_emails(details: &details::Details, facts: &EmailFacts) {
    const OWN_HERE: &str = "this repo's own, never reported here";
    let own_here = verdict::repo_own_email(facts).filter(|e| !details::is_noreply(e));
    let only_here = own_here
        .clone()
        .filter(|e| !details.emails.iter().any(|(x, _)| x == e));
    if details.emails.is_empty() && only_here.is_none() {
        println!(
            "angerona: no email of yours found to keep out of pushes (noreply ones never are)"
        );
        return;
    }
    println!("angerona: emails kept out of pushes:");
    for (email, place) in &details.emails {
        let place = details::tilde(place);
        if own_here.as_ref() == Some(email) {
            println!("  {email} ({place}; {OWN_HERE})");
        } else {
            println!("  {email} ({place})");
        }
    }
    if let Some(e) = only_here {
        println!("  {e} ({OWN_HERE})");
    }
}

// A git before 2.54, or one that can't run, skips config hooks without a
// word. The first git on PATH is the one that runs them here, so it adds to
// problems; another adds only to notes, since an app may still commit with
// it.
fn check_gits(problems: &mut String, notes: &mut String) {
    let gits = gits_on_path();
    let Some(first) = gits.first() else {
        *problems += &format!("no git on PATH; fix: {NEW_GIT}\n");
        return;
    };

    let mut good = None;
    let mut bad = Vec::new();
    for g in &gits {
        let version = version_line(g);
        if new_enough(&version) {
            if good.is_none() {
                good = Some(g);
            }
        } else {
            bad.push((g, version));
        }
    }

    let dir = |g: &Path| shown(g.parent().unwrap_or(g));
    for (g, version) in bad {
        let fix = match good {
            None => NEW_GIT.to_string(),
            Some(good) if g == first => format!("put {} before {} on PATH", dir(good), dir(g)),
            Some(good) => format!("point any app that uses it at {}", shown(good)),
        };
        let msg = format!(
            "{} ({version}) skips config hooks, so a commit or push made with it is not checked; fix: {fix}\n",
            shown(g)
        );
        if g == first {
            *problems += &msg;
        } else {
            *notes += &msg;
        }
    }
}

// Every git on PATH, each once, in PATH order.
fn gits_on_path() -> Vec<PathBuf> {
    let mut gits: Vec<PathBuf> = Vec::new();
    let path = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&path).filter(|d| !d.as_os_str().is_empty()) {
        let g = dir.join("git");
        if executable(&g) && !gits.contains(&g) {
            gits.push(g);
        }
    }
    gits
}

// A git or folder path as doctor prints it, with the home folder as ~.
fn shown(path: &Path) -> String {
    details::tilde(&path.display().to_string())
}

// Why the first git on PATH, the one that runs config hooks here, can't run
// the hook; None when it can.
pub fn git_skips_hooks() -> Option<String> {
    let Some(first) = gits_on_path().into_iter().next() else {
        return Some("there is no git on PATH".to_string());
    };
    let version = version_line(&first);
    (!new_enough(&version)).then(|| format!("{} ({version}) skips config hooks", shown(&first)))
}

// The first line git --version prints on stdout, past any warning, or on
// stderr when there is none; nothing when it can't run.
fn version_line(git: &Path) -> String {
    let Ok(out) = Command::new(git).arg("--version").output() else {
        return String::new();
    };
    let first_line = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    };
    let line = first_line(&out.stdout);
    if line.is_empty() {
        first_line(&out.stderr)
    } else {
        line
    }
}

// Whether a "git version 2.54.0" line names 2.54 or later.
fn new_enough(version: &str) -> bool {
    let parts: Vec<&str> = version.split([' ', '.']).collect();
    let number = |i: usize| -> u32 {
        let part = parts.get(i).copied().unwrap_or("");
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().unwrap_or(0)
    };
    let major = number(2);
    let minor = number(3);
    major > 2 || (major == 2 && minor >= 54)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_git_version_as_2_54_or_later() {
        for v in [
            "git version 2.54.0",
            "git version 2.56.1",
            "git version 3.0.0",
            "git version 2.54.0.windows.1",
        ] {
            assert!(new_enough(v), "{v}");
        }
        for v in [
            "git version 2.53.0",
            "git version 2.39.5 (Apple Git-154)",
            "warning: x",
            "",
        ] {
            assert!(!new_enough(v), "{v}");
        }
    }
}
