use crate::verdict::{EmailFacts, Outside};
use gix::config::path::interpolate::{Context, home_for_user};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, Output},
};

// Logins and host names too common to mean you; matching them would flag
// strangers' text.
const GENERIC_LOGINS: &[&str] = &[
    "root",
    "admin",
    "administrator",
    "user",
    "dev",
    "test",
    "pi",
    "ubuntu",
    "debian",
    "runner",
    "vagrant",
    "ec2-user",
    "git",
    "guest",
];
const GENERIC_HOSTS: &[&str] = &[
    "mac",
    "macbook",
    "macbook-pro",
    "macbook-air",
    "imac",
    "mac-mini",
    "ubuntu",
    "debian",
    "raspberrypi",
    "linux",
    "localhost",
    "computer",
];

// What this machine says about you, read raw; discover turns it into Details.
pub struct Machine {
    pub home: Option<PathBuf>,
    pub login: Option<String>,
    pub hosts: Vec<String>,
    pub env_emails: Vec<String>,
    pub env_names: Vec<String>,
    pub config_files: Vec<PathBuf>,
}

// What counts as you, ready to build a matcher from.
pub struct Details {
    pub emails: Vec<(String, String)>,
    pub names: Vec<String>,
    pub home: Option<String>,
    pub raw_login: Option<String>,
    pub login: Option<String>,
    pub hosts: Vec<String>,
    pub weak: Vec<String>,
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

// The path with the home folder written as ~, so what angerona prints about
// your setup can be pasted somewhere public.
pub fn tilde(path: &str) -> String {
    let home = env::var("HOME").unwrap_or_default();
    let home = home.trim_end_matches('/');
    match path
        .strip_prefix(home)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => path.to_string(),
    }
}

// The remote with the home folder written as ~ where a path starts with it:
// at the start, after a colon (an scp host, a <helper>::) or a space (an
// ext:: command), or after a URL's host, where git reads /~/ as the home
// folder.
pub fn tilde_within(text: &str) -> String {
    let home = env::var("HOME").unwrap_or_default();
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return text.to_string();
    }
    let url_path = text
        .find("://")
        .and_then(|i| text[i + 3..].find('/').map(|j| i + 3 + j));
    let (mut out, mut last) = (String::new(), 0);
    for (i, _) in text.match_indices(home) {
        let after = &text[i + home.len()..];
        let starts = i == 0 || Some(i) == url_path || text[..i].ends_with([':', ' ', '\t']);
        if starts && (after.is_empty() || after.starts_with('/')) {
            out.push_str(&text[last..i]);
            out.push_str(if Some(i) == url_path { "/~" } else { "~" });
            last = i + home.len();
        }
    }
    out + &text[last..]
}

// $XDG_CONFIG_HOME when absolute, else ~/.config, as git does.
fn config_home() -> Option<PathBuf> {
    match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(x) if x.is_absolute() => Some(x),
        _ => home_dir().map(|h| h.join(".config")),
    }
}

fn command_line(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    let line = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !line.is_empty()).then_some(line)
}

// An environment boolean as git reads it; unset is false.
fn env_true(name: &str) -> bool {
    env::var(name).is_ok_and(|v| git_bool(&v))
}

// A boolean as git reads one, false when git refuses it.
fn git_bool(value: &str) -> bool {
    git_boolean(value) == Some(true)
}

// A boolean as git reads one: true, yes, on, or a non-zero number in git's
// form (0x hex, a leading 0 for octal, a k, m or g suffix); empty, false, no,
// off or a zero is false. None for anything else, which git refuses.
pub fn git_boolean(value: &str) -> Option<bool> {
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "true" | "yes" | "on" => return Some(true),
        "false" | "no" | "off" | "" => return Some(false),
        _ => {}
    }
    let number = value.strip_suffix(['k', 'm', 'g']).unwrap_or(&value);
    let digits = number.trim_start_matches(['-', '+']);
    let parsed = match digits.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16),
        None if digits.len() > 1 && digits.starts_with('0') => i64::from_str_radix(digits, 8),
        None => digits.parse::<i64>(),
    };
    parsed.ok().map(|n| n != 0)
}

// The system config file git itself reads. Its build picks the place
// (Homebrew's git reads /opt/homebrew/etc/gitconfig), and GIT_CONFIG_SYSTEM
// moves it. None when git names none: the file is missing or empty.
fn git_system_config() -> Option<PathBuf> {
    let out = Command::new("git")
        .args([
            "config",
            "--system",
            "--list",
            "--show-origin",
            "--name-only",
            "-z",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let origin = text.split('\0').next()?;
    origin
        .strip_prefix("file:")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

// Reads the machine's home, login, host names, emails and git config paths.
// ComputerName is never read: it is often a plain name or phrase.
pub fn machine() -> Machine {
    let home = home_dir().and_then(|h| fs::canonicalize(h).ok());
    let login = env::var("USER")
        .ok()
        .filter(|l| !l.is_empty())
        .or_else(|| env::var("LOGNAME").ok().filter(|l| !l.is_empty()))
        .or_else(|| {
            let name = home.as_ref()?.file_name()?;
            Some(name.to_string_lossy().into_owned())
        });

    let test_hosts = env::var("ANGERONA_TEST_HOSTS").ok();
    let hosts: Vec<String> = match test_hosts {
        Some(t) if cfg!(debug_assertions) => t
            .split(',')
            .filter(|h| !h.is_empty())
            .map(str::to_string)
            .collect(),
        _ => {
            // The name hostname prints, read with no program: Arch base and
            // Fedora ship no hostname.
            let node = rustix::system::uname()
                .nodename()
                .to_string_lossy()
                .into_owned();
            let mut hosts: Vec<String> = Some(node).filter(|n| !n.is_empty()).into_iter().collect();
            if cfg!(target_os = "macos") {
                for key in ["HostName", "LocalHostName"] {
                    hosts.extend(command_line("scutil", &["--get", key]));
                }
            }
            hosts
        }
    };

    let env_emails = ["EMAIL", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"]
        .iter()
        .filter_map(|k| env::var(k).ok())
        .filter(|e| !e.is_empty())
        .collect();
    let env_names = ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"]
        .iter()
        .filter_map(|k| env::var(k).ok())
        .collect();

    let mut config_files = Vec::new();
    if !env_true("GIT_CONFIG_NOSYSTEM") {
        let system = git_system_config().unwrap_or_else(|| {
            env::var_os("GIT_CONFIG_SYSTEM").map_or(PathBuf::from("/etc/gitconfig"), PathBuf::from)
        });
        config_files.push(system);
    }
    if let Some(global) = env::var_os("GIT_CONFIG_GLOBAL") {
        config_files.push(PathBuf::from(global));
    } else {
        config_files.extend(config_home().map(|c| c.join("git").join("config")));
        config_files.extend(home_dir().map(|h| h.join(".gitconfig")));
    }

    Machine {
        home,
        login,
        hosts,
        env_emails,
        env_names,
        config_files,
    }
}

// Noreply addresses carry nothing personal, so they are not worth hiding.
pub fn is_noreply(email: &str) -> bool {
    let email = email.to_lowercase();
    let (local, domain) = email.rsplit_once('@').unwrap_or((&email, ""));
    local == "noreply"
        || local == "no-reply"
        || domain.starts_with("noreply.")
        || domain.starts_with("users.noreply.")
}

// Lowercases a host and cuts it to its first label; None when what is left
// is too short or too common to mean you.
pub fn normalize_host(h: &str) -> Option<String> {
    let h = h.trim().to_lowercase();
    let h = h.split('.').next().unwrap_or(&h);
    (h.chars().count() >= 4 && !GENERIC_HOSTS.contains(&h)).then(|| h.to_string())
}

// A name of two words or more: a one-word one (Alex, dev) may be an upstream
// stranger's too, and would block a fork sync no rewrite can fix.
fn full_name(name: &str) -> bool {
    name.split_whitespace().nth(1).is_some()
}

// A login this short or common would match strangers' text, whatever its case.
pub fn weak_login(l: &str) -> bool {
    l.chars().count() < 3 || GENERIC_LOGINS.contains(&l.to_lowercase().as_str())
}

// Each config file git may read that is there but can't be read, once: an email
// in it would go unchecked, and git itself stops at it only in the repos it
// applies to.
pub fn unreadable_configs(files: &[PathBuf]) -> Vec<String> {
    let mut once: Vec<String> = Vec::new();
    for path in reached_files(files).unreadable {
        let path = path.display().to_string();
        if !once.contains(&path) {
            once.push(path);
        }
    }
    once
}

// Every value of the key in the files and in everything they include, with
// the file it is in, whatever the includeIf condition: a user.email set under
// any of them may be one you commit with.
pub fn config_values(files: &[PathBuf], key: &str) -> Vec<(String, String)> {
    files_once(files)
        .into_iter()
        .filter_map(|(path, _)| {
            gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::User)
                .ok()
                .map(|config| (config, path))
        })
        .flat_map(|(config, path)| {
            let file = path.display().to_string();
            config
                .strings(key)
                .unwrap_or_default()
                .into_iter()
                .map(move |value| (value.to_string(), file.clone()))
        })
        .collect()
}

// Each file git may read from these and from what they include, once, by the
// real file a path names (a symlink, a ../ path): conditional when any way to
// it goes through an includeIf, so that only some repos read it.
pub fn files_once(files: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let mut once: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for (path, conditional) in reached_files(files).read {
        let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        match once.iter_mut().find(|(r, _, _)| *r == real) {
            Some((_, _, c)) => *c |= conditional,
            None => once.push((real, path, conditional)),
        }
    }
    once.into_iter().map(|(_, path, c)| (path, c)).collect()
}

// The files the include walk came to: each one read, with whether an includeIf
// is on the way, and each one that is there but can't be read.
#[derive(Default)]
struct Reached {
    read: Vec<(PathBuf, bool)>,
    unreadable: Vec<PathBuf>,
}

// A file included twice comes twice, as git reads it twice. The include chain
// ends loops, and git stops at the same depth.
fn reached_files(files: &[PathBuf]) -> Reached {
    let mut found = Reached::default();
    for file in files {
        reach(file, false, &mut Vec::new(), &mut found);
    }
    found
}

fn reach(path: &Path, conditional: bool, chain: &mut Vec<PathBuf>, found: &mut Reached) {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if chain.contains(&real) || chain.len() > 10 {
        return;
    }
    // git goes on without a file that isn't there.
    if fs::metadata(path)
        .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
    {
        return;
    }
    let Ok(config) =
        gix::config::File::from_path_no_includes(path.to_path_buf(), gix::config::Source::User)
    else {
        found.unreadable.push(path.to_path_buf());
        return;
    };
    found.read.push((path.to_path_buf(), conditional));
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let home = home_dir();
    chain.push(real);
    for (name, under_if) in [("include", false), ("includeIf", true)] {
        for section in config.sections_by_name(name).into_iter().flatten() {
            for value in section.values("path") {
                let written = dir.join(value.to_string());
                // As git expands it, ~user/ too. No such user is an error in
                // git as well.
                // shortcut: so is %(prefix)/ here, the folder git was built
                // for; ask git for it if someone includes a file from there.
                let expanded = gix::config::Path::from(value).interpolate(Context {
                    git_install_dir: None,
                    home_dir: home.as_deref(),
                    home_for_user: Some(home_for_user),
                });
                match expanded {
                    Ok(p) => reach(&dir.join(p), conditional || under_if, chain, found),
                    Err(_) => found.unreadable.push(written),
                }
            }
        }
    }
    chain.pop();
}

// git config on the system, XDG and global files and what they include, read
// as git reads them outside any repo: from / with no GIT_DIR, so a plain
// include counts and no includeIf on a gitdir or branch matches. Not
// --global: with ~/.gitconfig there, git reads only that file for it. None
// when git can't run.
pub fn git_config_outside(args: &[&str]) -> Option<Output> {
    Command::new("git")
        .args(["config", "--includes"])
        .args(args)
        .current_dir("/")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()
}

// Your emails and raw login from d, and the user.email git uses in the repo it
// runs in, with every includeIf resolved there, and the one it uses outside
// any repo. The verdict decides.
pub fn email_facts(d: &Details) -> EmailFacts {
    let outside = git_config_outside(&["--get", "user.email"])
        .and_then(|out| {
            let line = String::from_utf8(out.stdout).ok()?.trim().to_lowercase();
            match out.status.code() {
                Some(0) if !line.is_empty() => Some(Outside::Set(line)),
                Some(1) if line.is_empty() => Some(Outside::Unset),
                _ => None,
            }
        })
        .unwrap_or(Outside::GitFailed);
    EmailFacts {
        own: d.emails.iter().map(|(e, _)| e.clone()).collect(),
        // The name git uses here too: one only this repo sets is yours, and
        // with no user.name git commits under the account's own name. git
        // var fails when useConfigOnly finds no email; the config then still
        // has the name. A full name only, as in discover.
        names: d
            .names
            .iter()
            .cloned()
            .chain(
                command_line("git", &["var", "GIT_COMMITTER_IDENT"])
                    .and_then(|ident| ident.rsplit_once('<').map(|(name, _)| name.to_string()))
                    .or_else(|| command_line("git", &["config", "--get", "user.name"]))
                    .map(|n| n.trim().to_lowercase())
                    .filter(|n| full_name(n) && !d.names.contains(n)),
            )
            .collect(),
        repo_email: command_line("git", &["config", "--get", "user.email"])
            .map(|e| e.to_lowercase()),
        outside,
        login: d.raw_login.clone(),
    }
}

// Text shaped like an address: something, an @, then something.
pub fn is_address(text: &str) -> bool {
    text.rsplit_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty())
}

// Every email or name in the files that git may commit with: an author or
// committer one goes before user's.
fn identity_values(m: &Machine, name: &str) -> Vec<(String, String)> {
    ["user", "author", "committer"]
        .iter()
        .flat_map(|section| config_values(&m.config_files, &format!("{section}.{name}")))
        .collect()
}

// Gathers every email, the home path, login and host names, and says in weak
// which login or host was left out for being too common.
pub fn discover(m: &Machine) -> Details {
    let mut found: Vec<(String, String)> = m
        .env_emails
        .iter()
        .map(|e| (e.clone(), "environment".to_string()))
        .collect();
    found.extend(identity_values(m, "email"));
    let mut emails: Vec<(String, String)> = Vec::new();
    for (email, place) in found {
        let email = email.trim().to_lowercase();
        if !email.is_empty() && !is_noreply(&email) && !emails.iter().any(|(e, _)| *e == email) {
            emails.push((email, place));
        }
    }
    // Your names, for the author, committer and tagger fields: an old commit
    // or tag of yours may carry an email no config holds any more. Only full
    // names: a one-word one may be an upstream stranger's too.
    let mut weak = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let config_names = identity_values(m, "name");
    for name in m
        .env_names
        .iter()
        .chain(config_names.iter().map(|(n, _)| n))
    {
        let shown = name.trim();
        let name = shown.to_lowercase();
        if name.is_empty() || names.contains(&name) {
            continue;
        }
        if full_name(&name) {
            names.push(name);
        } else {
            let line = format!(
                "name {shown} is one word, too common to tell your old commits and tags by"
            );
            if !weak.contains(&line) {
                weak.push(line);
            }
        }
    }

    let login = match &m.login {
        Some(l) if weak_login(l) => {
            weak.push(format!("login {l} is too common to match"));
            None
        }
        other => other.clone(),
    };
    let mut hosts: Vec<String> = Vec::new();
    for h in &m.hosts {
        match normalize_host(h) {
            Some(n) if !hosts.contains(&n) => hosts.push(n),
            Some(_) => {}
            None => {
                // Hostname, HostName and LocalHostName often differ only in case.
                let first = h.trim().to_lowercase();
                let line = format!(
                    "host {} is too short or common to match",
                    first.split('.').next().unwrap_or(&first)
                );
                if !weak.contains(&line) {
                    weak.push(line);
                }
            }
        }
    }

    Details {
        emails,
        names,
        home: m.home.as_ref().map(|h| h.display().to_string()),
        raw_login: m.login.clone(),
        login,
        hosts,
        weak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // A fresh temp dir for one test; the test removes it at the end.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("angerona-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn machine_with_configs(files: Vec<PathBuf>) -> Machine {
        Machine {
            home: None,
            login: None,
            hosts: vec![],
            env_emails: vec![],
            env_names: vec![],
            config_files: files,
        }
    }

    #[test]
    fn noreply_addresses() {
        for e in [
            "123+me@users.noreply.github.com",
            "me@users.noreply.gitlab.example",
            "me@noreply.codeberg.org",
            "noreply@anthropic.com",
            "NO-REPLY@x.io",
        ] {
            assert!(is_noreply(e), "{e}");
        }
        for e in ["x.noreply@gmail.com", "me@example.com", "noreplyfan@x.io"] {
            assert!(!is_noreply(e), "{e}");
        }
    }

    #[test]
    fn follows_includes_whatever_the_condition() {
        let dir = temp("includes");
        let global = dir.join("global");
        let work = dir.join("work.inc");
        let nested = dir.join("nested.inc");
        fs::write(
            &global,
            "[user]\n\temail = 1+me@users.noreply.github.com\n[includeIf \"gitdir:~/work/\"]\n\tpath = work.inc\n",
        )
        .unwrap();
        fs::write(
            &work,
            "[user]\n\temail = Me@Work.Example\n[include]\n\tpath = nested.inc\n",
        )
        .unwrap();
        fs::write(&nested, "[user]\n\temail = other@corp.example\n").unwrap();
        let d = discover(&machine_with_configs(vec![global]));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            d.emails,
            vec![
                ("me@work.example".to_string(), work.display().to_string()),
                (
                    "other@corp.example".to_string(),
                    nested.display().to_string()
                ),
            ]
        );
    }

    #[test]
    fn include_loops_end() {
        let dir = temp("loops");
        let a = dir.join("a");
        let b = dir.join("b");
        fs::write(&a, "[user]\n\temail = a@x.example\n[include]\n\tpath = b\n").unwrap();
        fs::write(&b, "[user]\n\temail = b@x.example\n[include]\n\tpath = a\n").unwrap();
        let found = config_values(&[a], "user.email");
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn git_reads_these_as_true() {
        assert_eq!(
            ["1", "true", "Yes", "on", "0x1", "010", "1k", "-1", "+2"].map(git_bool),
            [true; 9]
        );
    }

    #[test]
    fn git_reads_these_as_false() {
        assert_eq!(
            ["0", "", "false", "no", "OFF", "0x0", "00", "0k", "nonsense"].map(git_bool),
            [false; 9]
        );
    }

    #[test]
    fn env_emails_count() {
        let mut m = machine_with_configs(vec![]);
        m.env_emails = vec!["Mine@Home.Example".to_string()];
        let d = discover(&m);
        assert_eq!(d.emails[0].0, "mine@home.example");
    }

    #[test]
    fn hosts_are_normalized_and_floored() {
        assert_eq!(
            normalize_host("Jdoes-Laptop.local"),
            Some("jdoes-laptop".to_string())
        );
        assert_eq!(normalize_host("box.lan"), None);
        assert_eq!(normalize_host("MacBook-Pro"), None);
        assert_eq!(normalize_host("localhost"), None);
    }

    #[test]
    fn weak_logins_are_left_out() {
        let mut m = machine_with_configs(vec![]);
        m.login = Some("dev".to_string());
        let d = discover(&m);
        assert!(d.login.is_none() && d.weak.len() == 1 && d.weak[0].contains("dev"));
        m.login = Some("jdoe".to_string());
        assert_eq!(discover(&m).login, Some("jdoe".to_string()));
    }

    #[test]
    fn only_a_full_name_tells_your_commits() {
        let mut m = machine_with_configs(vec![]);
        m.env_names = vec!["Jane  Doe ".to_string(), " Alex".to_string(), String::new()];
        let d = discover(&m);
        assert_eq!(
            (d.names, d.weak),
            (
                vec!["jane  doe".to_string()],
                vec![
                    "name Alex is one word, too common to tell your old commits and tags by"
                        .to_string()
                ]
            )
        );
    }

    #[test]
    fn weak_lines_are_not_repeated_and_the_floor_ignores_case() {
        let mut m = machine_with_configs(vec![]);
        m.login = Some("Root".to_string());
        m.hosts = vec![
            "MacBook-Pro.local".to_string(),
            "macbook-pro".to_string(),
            "MACBOOK-PRO".to_string(),
        ];
        let d = discover(&m);
        assert_eq!(d.weak.len(), 2);
    }
    #[test]
    fn discovers_nothing_without_home_or_config() {
        let d = discover(&machine_with_configs(vec![]));
        assert!(
            d.emails.is_empty()
                && d.home.is_none()
                && d.raw_login.is_none()
                && d.login.is_none()
                && d.hosts.is_empty()
                && d.weak.is_empty()
        );
    }
}
