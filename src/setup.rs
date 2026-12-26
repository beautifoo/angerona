use crate::{details, doctor};
use std::process::Command;

// Git appends "$@" to a config hook's command, so the trailing f gets the
// remote and URL. Without angerona on the PATH git gives the hook, the push goes
// through unchecked, with a note: an app that doesn't get the shell's PATH, such
// as Xcode, can still push.
pub fn hook_command() -> String {
    "f() { if command -v angerona >/dev/null 2>&1; then angerona check-push \"$@\"; else echo 'angerona not found, push not checked: put it on the PATH git gives this hook' >&2; fi; }; f".to_string()
}

// Sets one global config key, in place of every value it has there; git
// follows a symlinked config file.
fn git_set(key: &str, value: &str) -> Result<(), String> {
    let out = Command::new("git")
        .args(["config", "set", "--all", "--global", key, value])
        .output()
        .map_err(|e| format!("can't run git ({e})"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

// Writes the pre-push hook into the global git config. Exits 1, writing
// nothing, when git would never run the hook, or when it could not be written;
// also when it is written and doctor still finds a problem with it.
pub fn run() -> i32 {
    if let Some(problem) = doctor::broken_config() {
        eprintln!("angerona: {problem}");
        return 1;
    }
    if let Some(why) = doctor::git_skips_hooks() {
        eprintln!(
            "angerona: {why}, so git would never run the hook; run angerona doctor for the fix"
        );
        return 1;
    }
    let set = git_set("hook.angerona.event", "pre-push")
        .and_then(|_| git_set("hook.angerona.command", &hook_command()));
    if let Err(e) = set {
        eprintln!("angerona: could not write the hook: {e}");
        return 1;
    }
    println!(
        "angerona: set hook.angerona.event and hook.angerona.command in your global git config"
    );
    // Another line or file may still switch the hook off.
    let mut problems = String::new();
    doctor::check_hook(&details::machine(), &mut problems, &mut String::new());
    for line in problems.lines() {
        eprintln!("angerona: problem: {line}");
    }
    i32::from(!problems.is_empty())
}
