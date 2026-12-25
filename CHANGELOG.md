# Changelog

## v0.1.3

The pre-push hook and `angerona scan`:

- They refuse a repo with a symlink below `.git/refs`, which angerona
  can't read as a ref, and name the symlink. Before, the hook could
  miss a leak in a push to a private remote, and `scan` could report a
  clean repo.
- They read a relative `files://` ref store from the common git dir, as
  git does, also in a linked worktree.

`angerona scan`:

- It reads the refs and the HEAD of every worktree. Before, it missed a
  commit that only another worktree's detached HEAD or own ref reaches.
- It reads every ref when `GIT_NAMESPACE` is set.
- An error for a ref or a HEAD that it can't read names the git folder.

## v0.1.2

Security updates:

- gix 0.91 fixes four gitoxide advisories, one of them high
  (GHSA-4c7q-gfc8-47vh). A build from source now needs Rust 1.95.
- The Linux binaries hold OpenSSL 4.0.4 in place of 3.6.3, which
  OpenSSL no longer supports, and the zlib of libz-sys 1.1.33
  (RUSTSEC-2026-0544).

The pre-push hook and `angerona scan`:

- They read `GIT_REF_STORAGE_FORMAT`, the name git 2.98 gives
  `GIT_REFERENCE_BACKEND`. A git before 2.98 reads only the old name,
  so a repo passes only when both name the files store of its git
  folder.

## v0.1.1

The pre-push hook:

- A tag counts like a commit. A stranger's tag on a commit that a
  remote-tracking branch already holds goes through, so a fork sync
  that sends upstream's tags is no longer refused.
- Your full git name counts. An author, committer or tagger under one
  of your names (`user.name`, two words or more) with an email that no
  config holds is refused, also when a remote already has it. This
  catches old commits and release tags under an email you no longer
  use, and a repo that moves from a private remote to a public one. A
  merged signed tag counts the same way. A one-word name is left out,
  since an upstream stranger may have it too; `angerona doctor` notes
  it.
- A tag message is checked after its signature too, and its line
  numbers match the tag.
- angerona reads the system config that the git on your PATH reads.
  Homebrew's git, for example, reads no /etc/gitconfig.
- The note for a private remote shows your home folder as ~ and hides
  the remote's user and password. The question for a remote that
  angerona can't probe does the same.
- A login that is too short or too common, such as `root`, is no
  longer matched as `~<login>/` either, as the other login rules
  already did.

`angerona doctor`:

- It reads the system, XDG and global config with their includes, as
  a push does, and checks the email that git uses outside any repo.
- It asks git which hook command a push runs, and names the file that
  sets another one. A different command in an `includeIf` file is a
  note.
- It names a file that switches the hook off with a false
  `hook.angerona.enabled` or `hook.pre-push.enabled`.
- It says so when it finds no email to keep out of pushes.

`angerona scan`:

- It marks a commit that a remote already has as `(pushed)` and gives
  it a fix that needs no rewrite. It tells you to fetch first when it
  advises a rewrite.
- It reports an old email under your full git name.
- It prints one line per email, in any letter case, with its newest
  and oldest commit.

The release:

- Each Linux archive is about 1 MB smaller: the binaries have no
  symbols.
- The archives hold the Rust standard library's notices.
- `brew test angerona` runs `angerona --version`.

## v0.1.0

The first release. angerona is a git pre-push hook. It keeps
your emails, home path, login and machine name out of what you
push.

After you install it:

1. Run `angerona setup`. It writes the pre-push hook into your
   global git config.
2. Run `angerona doctor`. It checks your git settings and prints
   a fix for each problem.
3. Before you make a repo public, run `angerona scan` in it.

The README says what it checks and what it won't catch.
