# angerona

Keeps you out of what you publish with git. Before a push, it checks that
nothing in it names you: your emails (when the repo is public), your home
path, your login name or your machine's name.

Secrets are for gitleaks and friends. angerona covers the details that point
back at you, such as a work email on a cherry-picked commit, a `Co-authored-by`
trailer, `/Users/<login>/...` in an agent's `.mcp.json`, or a `login@host`
prompt pasted into a README.

Angerona was the Roman goddess shown with her mouth sealed, who kept the secret
name of Rome.

## Requirements

git 2.54 or later, on macOS or Linux. An older git skips config-based hooks
without a word. `angerona doctor` names each git on your PATH that would.

## Install

With Homebrew, on an Apple silicon Mac or Linux (on an Intel Mac, install
from source):

```sh
brew install beautifoo/tap/angerona
```

Or from source, with Rust 1.95 or later. On Linux this also needs a C
compiler, make and perl, to build curl and OpenSSL into the binary.

```sh
cargo install --locked --git https://github.com/beautifoo/angerona --tag v0.1.4
```

cargo puts angerona in `~/.cargo/bin`. If that folder is not on your PATH,
add it, or your shell and the hook can't find angerona.

## Set up

```sh
angerona setup
```

This writes one pre-push hook into your global git config
(`hook.angerona.event` and `hook.angerona.command`). The hook line holds no
home path, so it is safe in a public dotfiles repo. It runs `angerona` from
the PATH git gives the hook. Where angerona isn't on that PATH, as on a
machine without it, the hook lets the push through unchecked, with a note.
On macOS, some apps started from the Dock, such as Xcode, don't get your
shell's PATH, so their pushes aren't checked. Others, such as VS Code, load
your shell's environment and are checked.

Then check your git settings:

```sh
angerona doctor
```

`doctor` prints problems, each with its fix, and notes. It checks
`user.useConfigOnly`, a noreply `user.email`, `author.email` and
`committer.email` outside any repo (the system config counts too), an identity
per host with `includeIf`, the hook, that angerona can be found on your PATH, a
signing key that is an email, a machine name missing or too short or generic to
match, a config file it can't read, and your git version.
It reads your system, XDG and global git config with every file they
include, from outside any repo, so a hook or email kept in an included
dotfiles file counts, and one an `includeIf` sets only for some folders or
branches doesn't. For the hook it also reads every file an `includeIf` brings
in: it names a file that switches the hook off, and the file of the hook
command git uses when it isn't setup's line. A different hook command in an
`includeIf` file, or one that clears the hook's events there, is a note: only
the repos that file applies to show which line wins.
It exits 1 when it finds a problem; notes alone don't fail.
It lists the emails it keeps out of pushes and where it found each. In a repo
with its own email, it marks that email, or adds it when only the repo sets it:
that email is never reported in that repo.

## Uninstall

Remove the hook from your global git config, then angerona:

```sh
git config unset --global hook.angerona.command
git config unset --global hook.angerona.event
brew uninstall angerona
```

For a cargo install, run `cargo uninstall angerona` instead of
the last line. If you keep the hook in an included dotfiles
file, remove the two `hook.angerona` lines there.

## What counts as you

All of it is found on the machine, with nothing to list by hand.

- **Emails:** every `user.email`, `author.email` and `committer.email` in every
  git config file, including each `include` and `includeIf` whatever its
  condition, plus `EMAIL`, `GIT_AUTHOR_EMAIL` and `GIT_COMMITTER_EMAIL`. A
  noreply address (GitHub's `<id>+<user>@users.noreply.github.com` and the
  like) is safe to publish and never counts. An email set in no git config on
  this machine is caught only as the committer of an unpublished commit, the
  tagger of a tag on one, or in an author, committer or tagger field under one
  of your full git names (`user.name`, `author.name` or `committer.name`, two
  words or more).
  The repo's own email, the `user.email` git uses in this repo, when it differs
  from the one git uses outside any repo, is never reported in that repo: it is
  the identity the repo is meant to carry. A repo that sets none gets the one
  git uses outside any repo, which is still reported. Your other emails still
  are.
- **Home path:** your home directory, `/Users/<login>` and `/home/<login>`,
  also in escaped forms such as JSON's `\/`, `%2F` or `file:///`.
- **Login name:** after a home path, in `<login>@<host>`, as
  `<login>.xcuserdatad`, and as a branch or tag prefix (`<login>/feature`).
- **Machine name:** in `<login>@<host>` and as the domain after an `@`.

Your full name doesn't count: it is on every commit anyway. A login or machine
name that is short or generic, such as `dev` or `Mac`, is skipped, and
`doctor` says so.

## The hook

On `git push`, the hook first asks whether the repo you push to is public. It
makes one plain request, with no credentials, to the repo's address. A repo
anyone can read is public. A private repo, a local path or a `file://` URL is
private.

It checks only what the push sends that the remote doesn't have yet: added
lines, file names, binary files, authors, committers, taggers, trailers such
as `Co-authored-by`, commit and tag messages, the name inside an annotated
tag, and the remote branch or tag name.

- Home path, login and machine name are flagged everywhere, in private repos
  too: they only make sense on your machine.
- For a public repo, your emails are flagged anywhere in that.
- For a public repo, another person's email is flagged only as the committer
  of an unpublished commit, or the tagger of a tag on one. A fork sync or a
  patch you apply stays quiet, and so do upstream's tags on commits an
  upstream branch holds. A commit or tag under your full git name counts even when
  a remote has it, a private one too: an old one of yours may carry an email
  you no longer use. A merged signed tag counts only under your name.

It lists each finding with where it is, then each fix once. Then, with a
terminal, it asks:

```
Push anyway? [y/N]
```

The default is No. Without a terminal the push is blocked, with:

```
angerona: fix the lines above and push again; only a person should push past this, with git push --no-verify (it also skips every other pre-push hook)
```

If it can't tell whether a host is public (an SSH host with no web address, a
self-signed certificate), it asks on every push:

```
Treat <url> as public? [Y/n]
```

and saves nothing. Answering n treats the repo as private. With no terminal to
ask on, it checks the push as public. When the host can't be found, doesn't
answer in time, or answers with a server error or 429, it never asks: it checks
the push as public. Any error while reading the push blocks it. A partial
clone (`--filter=blob:none`) may lack what the push sends, and the hook never
downloads it: fetch only that first, with git 2.55 or later,
`git backfill --no-sparse <remote>/<branch>..<commit>`. A plain
`git backfill` fetches the whole history.

To push once past the hook:

```sh
git push --no-verify
```

That also skips every other pre-push hook.

## Before making a repo public

```sh
angerona scan
```

Run it in the repo. It checks every commit on every ref and every file in the
current tree, and checks every commit as unpublished, since going public
publishes them all. Your details are listed first, one line per place, then one
line per email address, in any letter case, with how often it appears and its
newest and oldest commit (first, last). Other emails are reported only under
your git name, or when they look machine-guessed from your login, as an old machine of yours would make them (`<login>@host`,
`<login>@host.local`); `angerona scan --all-emails` lists them all. It changes nothing:
it reports, and tells you how to fix it. History is fixed with `git filter-repo`, keeping its mailmap file
outside the repo so the old address isn't published. A commit a remote already
has is marked `(pushed)`. A file in it is fixed in a new commit instead, since
a rewrite needs a force push, and everyone who has the old commits must
re-clone or rebase onto the new ones. An author, committer or message can only
be fixed with that rewrite, and pull requests, forks and clones keep the old
commits. scan counts a commit as pushed only when a remote-tracking
branch of this clone reaches it, so it says to run `git fetch --all` first
when it advises a rewrite.
A current file is edited and committed. A shallow clone gets a
warning to fetch the full history first, and a partial clone one to fetch what
it lacks with `git backfill --no-sparse --all`.

Exit 0 means nothing found, 1 means findings or an error.

## What it won't catch

- "Internal" repos of an enterprise host count as private, so emails pushed
  there aren't checked.
- A public repo whose server refuses the plain request (401, 403 or 404),
  such as a Gerrit `/a/` URL, counts as private too.
- LFS content and compressed files (zip, gzip, images) aren't read.
- Commits made on the forge's website skip the hook. Turn on the forge's email
  privacy setting (GitHub: Keep my email addresses private).
- Other people's emails in authors, trailers and file content aren't flagged.
- A commit already on a private remote and pushed to a public one is checked
  for your emails and paths, not for others' emails.
- Repos already public aren't rechecked. Run `angerona scan` in each.
- Anything that skips the hook: `--no-verify`, a git older than 2.54, a
  config that switches the hook off, or any tool that writes to the remote
  without git.
- A push from an app that doesn't get your shell's PATH, such as Xcode, or
  from a machine without angerona: the hook lets it through unchecked.
- A repo that keeps its refs as reftable (`git init --ref-format=reftable`)
  or outside its git folder: angerona can't read its refs, so the hook
  refuses its pushes and `scan` stops.
- A repo with a symlink below `.git/refs` or the refs of any worktree, such as
  one made with `core.preferSymlinkRefs`: angerona can't read that ref, so the
  hook refuses its pushes and `scan` stops.
- A repo with grafts (`.git/info/grafts` or `GIT_GRAFT_FILE`): angerona would
  miss the commits they add, so the hook refuses its pushes and `scan` stops.
- A git config file that is there but can't be read, such as one with a syntax
  error: it may hold an email of yours, so the hook refuses every push to a
  public repo and `scan` stops, until you fix it. `angerona doctor` names it.

## Tests

```sh
cargo test && cargo build && bats test/
```

## License

MIT
