use std::fmt;

// How to take a personal detail out: every fix the hook and scan print for a
// finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    File,
    Author,
    Committer,
    Message,
    Header,
    Tag,
    TagName,
    Branch,
    // The rest are scan's own. A file of HEAD, whole.
    Current,
    // Offline, scan can't tell which tags a remote has, so one fix covers both.
    ScannedTag,
    // In a commit a remote has: a file, then all that a new commit can't
    // change (author, committer, message, other headers).
    PushedCommit,
    PushedHistory,
    // A remote has the branch: rename it there, pushing the remote's own branch
    // to the new name and deleting the old one, so none of its commits is lost.
    PushedBranch,
}

impl Fix {
    // The fix for a detail in the full name of a ref no remote is known to have.
    pub fn of_ref(name: &str) -> Fix {
        if name.starts_with("refs/tags/") {
            Fix::TagName
        } else {
            Fix::Branch
        }
    }

    // Whether it rewrites commits, so git filter-repo helps when there are many.
    // No `_` arm: a new fix has to choose.
    pub fn rewrites_history(self) -> bool {
        match self {
            Fix::File | Fix::Author | Fix::Committer | Fix::Message | Fix::Header => true,
            Fix::Tag
            | Fix::TagName
            | Fix::Branch
            | Fix::Current
            | Fix::ScannedTag
            | Fix::PushedCommit
            | Fix::PushedHistory
            | Fix::PushedBranch => false,
        }
    }
}

impl fmt::Display for Fix {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fix::File => "edit the file, then amend or rebase",
            Fix::Author => {
                "git rebase -i <base> --exec 'git commit --amend --no-edit --reset-author'"
            }
            Fix::Committer => {
                "with the right user.email set, git rebase -i <base> --exec 'git commit --amend --no-edit' (keeps the author)"
            }
            Fix::Message => "git rebase -i, reword",
            Fix::Header => {
                "make the commit again; for a merged signed tag, merge <tag>^{commit} instead"
            }
            Fix::Tag => {
                "re-create the tag, with the right user.email set: git tag -d <name> && git tag -a <name> <commit>"
            }
            // ^{} is what the tag names in the end: a tag made on an annotated
            // tag itself would send that one too, with its old name.
            Fix::TagName => {
                "make the tag again under another name: git tag -a <new> '<name>^{}' && git tag -d <name> (no -a for a lightweight tag); if a remote has it, delete it there too: git push <remote> :refs/tags/<name>"
            }
            Fix::Branch => "push under another name: git push <remote> HEAD:refs/heads/<name>",
            Fix::Current => "edit the file and commit",
            Fix::ScannedTag => {
                "re-create the tag (git tag -d <name> && git tag -a <name> <commit>); if a remote has it, make a new tag instead: a plain git fetch never moves a tag a clone has"
            }
            Fix::PushedCommit => {
                "already pushed: fix it in a new commit; a rewrite needs a force push, and everyone who has the old commits must re-clone or rebase onto the new ones, never merge them back"
            }
            Fix::PushedHistory => {
                "already pushed: a new commit can't change this, only a rewrite with a force push; pull requests, forks and clones keep the old commits, and everyone who has them must re-clone or rebase onto the new ones, never merge them back"
            }
            Fix::PushedBranch => {
                "a remote has this name: fetch, then rename it there: git push <remote> <remote>/<name>:refs/heads/<new> :refs/heads/<name>"
            }
        })
    }
}

// The line for each fix, once, in the order they first come.
pub fn lines(fixes: impl Iterator<Item = Fix>) -> String {
    let mut once = Vec::new();
    for fix in fixes {
        if !once.contains(&fix) {
            once.push(fix);
        }
    }
    once.iter().map(|fix| format!("fix: {fix}\n")).collect()
}
