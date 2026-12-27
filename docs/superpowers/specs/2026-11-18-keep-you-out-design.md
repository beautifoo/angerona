# angerona: keep you out of what you publish

Design, 2026-11-18. Replaces the old scope (a private list of work terms kept out of commits, pushes and MCP calls), which gitleaks now covers for the owner.

## Intent

angerona keeps the person behind the code out of what they publish with git. Not secrets (gitleaks and friends do those) but **personal details**: your emails, your home path, your login name, your machine's name.

The owner already commits with his GitHub noreply address so his personal email stays private. angerona makes sure nothing slips past that habit: a commit made before the alias was set, a cherry-pick or `git am` from a work clone that keeps the work email, a `Co-authored-by` trailer, an agent writing `/Users/<login>/...` into `.mcp.json`, a terminal prompt `login@host` pasted into a README.

It must be useful to other developers, not only the owner. The first version protects **one developer, on their own machine**.

## Goals

- Zero setup for what counts as you: everything is found on the machine.
- Check emails only in what goes to a **public repo**, or to one angerona can't show is private (no terminal to ask on, or the host didn't answer). Pushes to private repos (work, personal) are checked only for the home path, login and machine name, which make sense on this machine alone.
- One hook, at push time, the last local point before publishing. No commit hook: personal details rarely change, and a push check catches both carried-over commits and file contents.
- A one-off `scan` for an existing repo before making it public.
- A `doctor` that checks the git settings that prevent most leaks in the first place.

## Non-goals (first version)

- CI checks for other projects, and a GitHub Action. (An Action comes later.)
- Windows paths and builds.
- A hand-written list of extra details (old usernames, other emails). The old angerona was that list. Emails come from git config.
- Release files and tarballs, paths inside shipped binaries.
- Agent and MCP checks.
- Rewriting history. `scan` reports; `git filter-repo` fixes.
- Secrets of any kind.

## Anti-goals

- **Prompt fatigue.** If the hook asks on ordinary pushes (fork syncs, patches from others), people learn to answer y without reading, and the tool is worse than nothing. Every rule below that narrows what is flagged exists for this.
- **Failing open by accident.** An error while walking or reading must never read as "nothing to check". The one deliberate pass-through is a push where the hook can't find angerona on the PATH git gives it: a machine without angerona, or an app that doesn't get the shell's PATH, such as Xcode. The hook prints a note on each such push, which an app may not show.
- **Leaking through angerona itself.** Lines it writes to the global config (often in a public dotfiles repo) hold no home path; its public check sends no credentials anywhere.
- **Editing the user's config beyond what was asked.** Only `setup` writes the global config; the hook writes no config.

## Language

See `GLOSSARY.md`: **personal detail**, **outgoing commit**, **unpublished commit**, **public repo**, **noreply address**.

## What counts as you

- **Emails:** every `user.email`, `author.email` and `committer.email` in every git config file: system, global, and every file reached through `include` and `includeIf`, *whatever the condition* (so the work email set only under `~/Developer/work/` is known from a personal repo too), following nested includes, relative paths resolved from the including file. Plus the `EMAIL`, `GIT_AUTHOR_EMAIL` and `GIT_COMMITTER_EMAIL` environment variables. The emails come from git config and these variables only: no GitHub lookup and no emails file. A real personal email that no git config on this machine holds is caught only as the committer of an unpublished commit or the tagger of a tag on one. Noreply addresses are never personal details. **The repo's own email**, the email git uses in this repo, when it differs from the one git uses outside any repo, is never reported in that repo, by any rule, in the hook or in `scan`. The first is `git config --get user.email` in the repo, with every `includeIf` resolved by git; the second is the same command run from `/` with `GIT_DIR` and `GIT_WORK_TREE` removed, so the system, global and XDG files and every plain `include` count while no `includeIf` on a gitdir or branch matches (one on `hasconfig:remote.*.url` still does when the global config itself names a matching remote). They are compared case-insensitively. A repo that sets none gets the email git uses outside any repo, which is never skipped, so a real global address, even one in an included file, is still caught everywhere; every other email of yours still is, so a work email in a personal repo whose own email is a noreply address is still caught. When no email is set outside any repo (git exits 1 and prints nothing), any email the repo sets differs from it. If either git call fails in any other way, nothing is left out.
- **Home path:** `realpath($HOME)` and the `/Users/<login>` or `/home/<login>` forms, matched case-insensitively and in escaped forms: `\/` (JSON), `\` and `\\`, `%2F`, `file:///`, `~<login>/`. No full decoding step: one pattern.
- **Login name:** only right after a home root (`Users`, `home`, `~`), in the `<login>.xcuserdatad` form, in `<login>@<hostname>` text (with or without a domain, the macOS shell prompt form), and **as a branch-name prefix** (`<login>/feature`): the owner decided this is a leak. Never as a bare word or a lone path part (`/dev/null` must not match a `dev` login). Logins shorter than 3 characters or generic (root, admin, user, dev, test, pi, ubuntu, runner, and the like) get the same floor as machine names: not matched by the login rules (the home path itself still is, except its `~<login>/` form), and `doctor` says so.
- **Machine name:** the kernel's name, read with `uname(2)` (what `hostname` prints, with no program: Arch base and Fedora ship no `hostname`), plus on macOS `scutil` HostName and LocalHostName, case-insensitive, `.local` and domain stripped. ComputerName is skipped (spaces, full name). Matched only as `<login>@<host>` or as the full domain label after `@` (`x@host.local`), never as any label of any domain. Names shorter than 4 characters, `localhost`, and generic names (Mac, ubuntu, raspberrypi, and the like) are not matched; `doctor` says so and suggests setting a unique name.
- **Not your full name:** it is on every commit anyway, so it is never flagged. angerona reads every `user.name`, `author.name` and `committer.name` in the same files as the emails, the one git uses in the repo, and `GIT_AUTHOR_NAME` and `GIT_COMMITTER_NAME`, only to tell an old commit or tag of yours from someone else's, in the author, committer and tagger fields (see the email rule). Only a name of two words or more counts: a one-word one (Alex, dev) may be an upstream stranger's too, and would block a fork sync that no rewrite can fix. doctor notes a one-word name.

### Noreply addresses

An address is noreply when its local part is `noreply` or `no-reply`, or its domain starts with `noreply.` or `users.noreply.` (GitHub `<id>+<user>@users.noreply.github.com`, GitLab `users.noreply.<host>`, Forgejo `noreply.<domain>`, bot addresses like `noreply@anthropic.com`). This is a heuristic, on purpose: no fixed domain list can cover self-hosted forges. The noreply test runs on the whole address first, and no login or hostname matching runs inside a noreply address.

## The pieces

### `angerona setup`

Writes the pre-push hook into the global git config (git ≥ 2.54 config-based hooks: `hook.angerona.event = pre-push`, `hook.angerona.command = …`). The command line holds no home path: it runs bare `angerona`. When `angerona` is not on the PATH git gives the hook (from a terminal or an app), the line prints `angerona not found, push not checked: …` and lets the push through (decided 2026-12-14; from 2026-11-24 it refused the push). On macOS, an app started from the Dock gets launchd's PATH, not the shell's, unless it loads the shell's environment itself (VS Code does, Xcode doesn't), so a push from such an app goes out unchecked.

Setup never sets `parallel = true`. If the global config file is a symlink (dotfiles), setup writes through it rather than replacing it. If the first git on the PATH is older than 2.54 (or there is none), git would never run the hook, so setup writes nothing, says so, points at `angerona doctor` for the fix, and exits 1. Each key gets one value in the global file, in place of all it had there. After writing, setup runs `doctor`'s hook check: when another line or file still switches the hook off, for some repos or for all, it prints each problem and exits 1 (2026-12-26). It used to report success then, and `doctor` sent the user back to setup.

### Pre-push hook

**1. Is the target public?** Judge the URL git passes as the hook's second argument (it already has `pushurl` and `pushInsteadOf` applied; git runs the hook once per push URL). Take its https form: SSH forms are mapped by resolving the host with `ssh -G <host>` (stdin closed) and reading `hostname`, dropping the SSH port, mapping `ssh.github.com` to `github.com`. Then make **one plain HTTP GET** of `<https-url>/info/refs?service=git-upload-pack`, with no credentials of any kind (user and password stripped from the URL; no netrc, no git credential helpers, no `insteadOf`; not through `git ls-remote`, which was shown to send `GIT_ASKPASS`, netrc and URL-scoped header credentials, and to follow `insteadOf` to SSH), following redirects, `--connect-timeout 3 --max-time 5` or equivalent.

- **Public:** final 200 with content type `application/x-git-upload-pack-advertisement`.
- **Private:** final 401, 403 or 404, or a local path or `file://` URL (your own disk). The push is checked for the home path, login and machine name only: no emails, yours or others'.
- **Can never be probed** (a steady answer that isn't git's): an SSH host with no https mapping, connection refused, a sign-in or other HTML page, a 200 with another content type, a TLS certificate error (self-signed internal host).
- **Passing failure:** timeout, DNS failure, 5xx, 429.

For a URL that can never be probed: ask on `/dev/tty` on every push, `Treat <url> as public? [Y/n]`, and save nothing. With no terminal: check as public. After a passing failure, **never ask**: check the push as public. A URL answered as private is checked as private (above).

The response body of the public check is the remote's ref list, so it also gives what the remote already has (step 2) with no extra request. When a public push has no such list (a passing failure, or a URL answered or assumed public), list the remote's refs over the push transport itself, with the user's normal credentials, as `git push` does (today's `push::held`); if that fails too, use that remote's remote-tracking refs. A private push never opens the transport, which could ask for a password or hang: it uses that remote's remote-tracking refs, and with none, scans each pushed ref's whole history. The no-credentials rule is for deciding public or private; this listing goes to the place the push goes anyway.

**2. What goes out.** The remote's refs from step 1, kept only where the object exists locally, are what the remote has. Outgoing commits are the commits reachable from the pushed local shas and not from those. Remote shas from the hook's stdin are only a hint; a remote sha missing locally is ignored, never an error. Of those, the **unpublished commits** are the ones no remote-tracking ref of any remote reaches; a tag shares the status of the commit it ends at. Annotated tags in the push are read directly as objects (also when they point at a commit the remote already has, or at a blob or tree). Partial clones: set `GIT_NO_LAZY_FETCH=1` or the gix equivalent, and treat a missing parent blob as "every line is new". Any other object a partial clone lacks refuses the push, and the hook never fetches it (owner's choice, 2026-11-25): the refusal says to fetch only what the push sends, `git backfill --no-sparse <remote>/<branch>..<commit>` (git 2.55 or later; a plain `git backfill` fetches the whole history HEAD reaches, and misses a fork sync whose commits HEAD doesn't reach).

**3. What is checked, per outgoing commit:**

- **Added lines:** lines in each changed file that are not in that file's version in *any* parent (set difference, not a diff algorithm; covers merge-conflict edits without re-reporting the merged-in side). A blob that already exists in a parent's tree adds nothing (a pure rename or move). A renamed and edited file is compared with its rename source (gix rename tracking). A root commit or a missing parent: every line is new.
- **File paths** of every added or renamed file.
- **Binary blobs** (as git decides binary): read as their readable runs of 6 or more characters, in ASCII and in UTF-16 at both byte alignments; a blob that starts with a UTF-16 byte-order mark is decoded whole.
- **Identities and trailers:** author, committer, tagger, and every `Name <email>` trailer (`Co-authored-by`, `Signed-off-by`, `Reported-by`, `Reviewed-by`, `Helped-by`, …), read from the raw object, never through mailmap-aware formats.
- **Commit and tag messages**, signatures stripped.
- **The remote ref name**, only when the push creates the ref (the hook's remote sha is all zeros): a name the remote already has is there already, and the local name never reaches the remote.
- **The name in a tag object**, by the rule for ref names: an annotated tag keeps the name it was made with, whatever ref it is pushed to, and so does a signed tag a merge commit holds.

**Email rule:** your emails are flagged anywhere in any outgoing commit: identities, trailers, messages, lines, paths, binaries. Any other non-noreply email is flagged **only as the committer of an unpublished commit or the tagger of a tag on one**, the fields that say who ran git (a tag on a tag counts by the object the chain ends at; one on a tree or blob counts as unpublished). An author, committer or tagger under one of your names counts whatever a remote holds, a merged tag's tagger too: an old commit or tag of yours may carry an email no config holds any more, the remote that has it may be private, and fixing only the committer keeps the author. A stranger's merged tag never counts, since merging upstream's signed release is common. So fork syncs and other people's already-public commits stay quiet, and so do their tags on commits a remote-tracking branch reaches; a patch you apply (`git am`, a cherry-pick of a contributor's branch) has you as committer and the contributor as author, and stays quiet; a commit made on another machine under a personal email set nowhere on this one is still caught. Other people's emails in authors, trailers and content are never flagged. The repo's own email is skipped only when it is shaped like an address (text, `@`, text): a `user.email` of `jdoe` would otherwise hide a `jdoe/` branch or a login finding. Home path, login and machine-name rules apply to all outgoing content, in private repos too. The email rule applies only to a public repo.

**4. On a finding:** list each finding (commit or tag, where, what), newest commit or tag first as in `scan` (2026-12-26), and each fix once; then with a terminal (`/dev/tty` opens) ask `Push anyway? [y/N]`, default No. Never read the answer from stdin (it holds the ref lines). Without a terminal: block, leading with the fix and leaving the bypass to a person: `fix the lines above and push again; only a person should push past this, with git push --no-verify (it also skips every other pre-push hook)`. The prompt mentions that other hooks may still refuse the push. Any internal error blocks.

### `angerona scan`

Run by hand in an existing repo, typically before making it public. Checks every commit in the history (all refs) with the same per-commit rules, treating every commit as unpublished, plus every file in the current tree, binaries included. Another person's non-noreply author email is reported only under one of your names, and a committer or tagger email only then or when it looks machine-guessed (its domain ends in `.local`, `.lan`, `.localdomain` or `.(none)`, or has no dot: git's `login@host` fallback) and its local part is your login, case-insensitively: your own old machine. A colleague's guessed address never shows. An empty address is never reported. `angerona scan --all-emails` reports every one. The push hook is unchanged and still flags them all. Output is grouped: first every home path, login and machine-name finding, one line per place; then one line per email address (yours first, then by count, highest first) with the fields it appears in, how many commits or tags (each counted once per field), how many of them are pushed, and the newest and oldest (first, last); commits are listed newest first, as git log does; then each fix hint once. Reports only, with fix hints: `git filter-repo` for history (with the mailmap kept outside the repo, since a committed `.mailmap` would publish the old address), edits for current files. A finding in a commit a remote-tracking branch already reaches is marked `(pushed)` and gets `already pushed: fix it in a new commit; a rewrite needs a force push, and everyone who has the old commits must re-clone or rebase onto the new ones, never merge them back` instead of a rewrite when it is in a file. In the author, committer, message or another header it gets `already pushed: a new commit can't change this, only a rewrite with a force push; pull requests, forks and clones keep the old commits, and everyone who has them must re-clone or rebase onto the new ones, never merge them back`. An email line with both pushed and unpushed objects keeps both fixes. Everything a tag holds gets one hint: re-create the tag, or make a new one if a remote has it, since a plain git fetch never moves a tag a clone has (offline, scan can't tell which tags a remote has). A login-named branch a remote-tracking branch also has gets `a remote has this name: fetch, then rename it there: git push <remote> <remote>/<name>:refs/heads/<new> :refs/heads/<name>`, once, under its local name when it has one; a name only a remote-tracking ref has is reported too, with the remote taken as the longest configured remote name that fits, since a remote name may hold a slash. A current file gets `edit the file and commit`. The filter-repo line shows only when some commit finding still needs a rewrite: ref names, tags and current files never bring it in. With it, when the repo has a remote, scan notes that a commit counts as pushed only when a remote-tracking branch of this clone reaches it, and to run `git fetch --all` first. Warns loudly on a shallow clone ("fetch --unshallow first") and on a partial clone ("git backfill --no-sparse --all first"; scan fails at the first object it lacks). Prints progress after about 2 s.

### `angerona doctor`

Checks and prints what to fix. It reads the system, XDG and global config with every plain `include`, from `/` with no `GIT_DIR`, as a push does, so no `includeIf` on a gitdir or branch matches (one on `hasconfig:remote.*.url` only when those files themselves name a matching remote):

- git can read its own config. When it can't, git runs nothing, not even `git --version`, so `doctor` prints git's error as its one problem and stops, and `setup` prints it and writes nothing (2026-12-26).
- Every config file, `includeIf` ones too, can be read.
- `user.useConfigOnly = true` (stops git guessing `login@host`).
- An identity per host via `includeIf` (gitdir or `hasconfig:remote.*.url`).
- The `user.email`, `author.email` and `committer.email` git uses outside any repo (system and global config, with their includes) are noreply addresses, where set; lists every email angerona found and where, or says it found none.
- In a repo with its own email, marks it in that list as never reported there (see the repo's own email under Emails); one set only in the repo's own config is added to the list with that mark, unless it is a noreply address.
- The hook is installed in the system, XDG or global config or a file they include, and no file sets `hook.angerona.enabled` or `hook.pre-push.enabled` to false; git is ≥ 2.54. Missing says to run `angerona setup`; when an empty `hook.angerona.event` clears pre-push, the file that holds it is named, to remove it there. git names the `hook.angerona.command` it uses outside any repo and its file (`--show-origin`); when that isn't setup's line, the file is named, to remove it there, since setup writes only the global file. A different command in an `includeIf` file is a note: which line wins there depends on the repo. `hook.angerona.event` may hold several values (an empty one clears those before it); pre-push must be among them, and an `includeIf` file that clears it is a note. Each file is read through `git config --file <f> --list`, so git decides how a key reads; a bare enabled key, which git refuses with its own error, is left to git.
- angerona is on the PATH doctor runs with (the PATH the hook gets for pushes from that shell); missing is a note.
- `user.signingkey` (or gpg's default key) is not an email address (a GPG key given as an email embeds that email in every signature); suggest the fingerprint.
- A machine name was found and is unique enough to match (see above); none found is a note.
- A reminder to turn on the forge's email privacy setting (GitHub "Keep my email addresses private"), since commits made on the website never pass through the hook.
- One closing line: repos already public are not rechecked; run `angerona scan` in each.

## Constraints

- Rust, gix 0.90, on top of the current `main`. No new dependency for the HTTP check: the curl crate is already in the tree through gix's transport.
- macOS and Linux. Release builds for Linux (static) are added to `dist-workspace.toml`; today it builds `aarch64-apple-darwin` only.
- git ≥ 2.54 for config-based hooks (Apple git 2.54 also runs them).
- Many users keep their global git config in a public dotfiles repo.
- angerona's own CI stays: `test.yml`, the cargo-dist release, attestations, the Homebrew tap. `HOMEBREW_TAP_TOKEN` must be renewed before 2027-11-19.

## Approaches

- **A. Build on `main`, read git in-process with gix. Picked.** Keep the 43 published commits; delete the old guard's modules; reuse the push walk (`push.rs`: ref listing, outgoing commits, headers), the binary/UTF-16 text-run reader (`scan.rs`) and parts of `doctor.rs`. Added lines by set difference against each parent, which needs no diff algorithm and covers merges (gix-diff 0.70 has no combined diff). Fast (the current walk takes about 0.03 s on an 8 MB repo) and no parsing of git's text output.
- **B. Build on `main`, run `git log -p --cc --no-mailmap …`.** Exact git semantics for merges and binaries, less code of our own, but parses git's text output and was slow on big histories (about 12 s and 375 MB of output for a 14k-commit repo). Not picked.
- **C. Fresh history, force-push over `main`.** Clean story, but rewrites 43 public commits for tidiness only; the old guard is already public and the history explains the pivot. Not picked.

## Decided by the owner

- The new scope, and that the first version protects one developer on their own machine.
- Three pieces: `doctor`, pre-push hook, `scan`; plus `setup` to write the hook.
- No commit hook. Emails checked only for public repos; private is fine for them, and `scan` covers a repo going public later.
- "Can't tell" → ask on every push, only for hosts that can never be probed, default Y: the stricter check, so answering by habit stays safe; no terminal → check as public.
- Your emails flagged anywhere in any outgoing commit; others' non-noreply emails only in commit identities, and only as committer of an unpublished commit or tagger of a tag on one, or as author, committer or tagger under one of your names (so applied patches and upstream tags stay quiet). Same in `scan`, except that `scan` reports another person's email only under one of your names or when it looks machine-guessed from your login (see `angerona scan`).
- `scan` groups its output and skips other people's chosen emails (2026-11-19): on a team repo, thousands of committer and tagger emails drowned the few real findings. The hook is unchanged.
- The hook also checks pushes to private repos, for the home path, login and machine name only (2026-11-19): a `/Users/<you>` path only makes sense on your machine, so it is wrong in any shared repo, private or not. Emails are still checked only for public repos.
- The repo's own email is never reported in that repo (2026-11-19): a work repo rarely goes public, and if it does, its work email is the right identity for it. Only when the repo's email differs from the one git uses outside any repo: a repo with no email of its own gets that one, and a real global address must still be caught. Comparing with the top-level global value alone (2026-11-19) missed an email set in a plain include or the system config, and so skipped it in every repo.
- Other people's machine-guessed emails are skipped by `scan` unless their local part is your login (2026-11-19): a colleague's guessed address (like `pat@pats-laptop.local`) names their machine, not you.
- No way to allow a home path, login or machine name on purpose in a repo: only added lines are checked, so answering y is enough. The one email never reported in a repo is its own (above).
- Superseded by the next line: your real emails come from your GitHub account (`gh api user/emails`), read once by `setup` into a private file; the owner adds the read-only `user:email` scope to gh himself when setup asks (GitHub's `X-Accepted-OAuth-Scopes` for `/user/emails` is `user, user:email`, checked 2026-11-18). (Reopened 2026-11-18 after the email rule narrowed: without it a personal email set in no git config would pass as an author, in trailers and in files.)
- By default your emails come from git config only (every `user.email` and the environment variables); the GitHub-account lookup is kept behind `--features github-emails`, off by default (2026-11-19). A saved file goes stale, an API call per push is not wanted, gh's cache can't be located without the token, and a privacy tool must not keep emails as plain text; the follow-up redoes the storage.
  Consequence: an email set in no git config on this machine is caught only as the committer of an unpublished commit, or the tagger of a tag on one, or in an author, committer or tagger field under one of your names.
- The GitHub-account lookup is removed (2026-12-14): a safe rework needs hashed storage and a refresh prompt, too much for the small gap it closes.
- The login as a branch prefix is a personal detail.
- Added lines only in the hook; whole history and files in `scan`.
- On a finding: `Push anyway? [y/N]`; without a terminal, block, say to fix the lines and push again, and that only a person should push past it with `--no-verify` (2026-11-19).
- Superseded by the next line: missing binary, refuse the push (2026-11-24; it used to warn and push).
- Missing binary: let the push through unchecked, with a note (2026-12-14). Refusing it stopped every push from an app that doesn't get the shell's PATH, such as Xcode, and the launchd fix (`sudo launchctl config user path` and a restart) is reported not to work on macOS 26 and later.
- A repo that keeps its refs as reftable, or anywhere but the files store of its git folder, is refused by the hook and by `scan` (2026-12-14): gix 0.90 reads only that store, so it saw no remote-tracking refs, or a decoy file as a ref, and gave wrong answers. Like git, angerona reads `extensions.refStorage` from the repo's own config only, takes `GIT_REFERENCE_BACKEND` over it and, as git 2.98 does, `GIT_REF_STORAGE_FORMAT` over both (2026-12-25: since a git before 2.98 reads only the old name, both readings must name the files store), and refuses any value but `files` or a `files://` path to the common dir (a relative one read from there, as git does, also in a linked worktree), URI forms such as `reftable://<path>` included.
- A symlink below the refs folder, or below the refs folder of any worktree (2026-12-26), is refused by the hook and by `scan` (2026-12-25): git follows it and gix 0.91 skips it without an error. `scan` passed a repo as clean with a branch behind one unread, and the hook took an old value in `packed-refs` as what the remote holds.
- A repo with grafts, an `info/grafts` file or `GIT_GRAFT_FILE`, is refused by the hook and by `scan` (2026-12-26): git gives a commit the parents its graft names, also in a push, and gix ignores it. `scan` passed a repo as clean though a push would send a commit it never read. Any such file or variable counts, an empty one too, since git is removing grafts.
- The name in a tag object is checked like a ref name, in the hook and in `scan` (2026-12-26): `git push <remote> <login>/v2:refs/tags/v2` passed, and the tag on the remote still named the login. Pushing such a tag under its own name gives two lines, one for the ref and one for the object. The fix makes the tag again under another name.
- `author.email` and `committer.email` in git config count as yours like `user.email`, and `author.name` and `committer.name` like `user.name` (2026-12-26): git commits with them before the `user` ones. The repo's own email stays the one from `user.email`, so a repo that is meant to carry an address sets that key.
- A git config file that is there but can't be read (a syntax error, no permission, an include path that names no user) refuses a push to a public repo and stops `scan`, both naming the file, and is a problem in `doctor` (2026-12-26): an email in it would go unchecked, and git itself stops at it only in the repos it applies to. A private push goes through, since no email is checked there. A missing file is skipped, as in git.
- `scan` ties each fix to what it is for (2026-12-14): in a run with pushed and unpushed commits nothing said which fix went with which commit, a mixed email group dropped the pushed fix, and tags and ref names a remote had kept rewrite advice. Pushed commits are marked and counted, a mixed group keeps both fixes, tags and ref names get fixes of their own without filter-repo, and a rewrite comes with a note to fetch first.
- Generic machine name: `doctor` tells you.
- `doctor` does not search the disk for public repos; one closing line instead.
- `scan` reports only.
- macOS and Linux; no CI checks, Windows, extras list, release files or agent checks in this version.
- Keep angerona's own CI, release pipeline and tap.
- Approach A.
- The old local branches `bash-main` and `feat/rust-rewrite` are deleted (done 2026-11-18).

## Calls made in design (owner can override)

- The public check is a plain HTTP GET, not `git ls-remote` (credential leaks shown in testing).
- Matching forms for home path, login and machine name above, and the noreply heuristic.
- Fail closed on every internal error; the one fail-open is angerona missing from the hook's PATH (2026-12-14).
- Identities read from raw objects (mailmap would hide real emails).
- `scan` applies the unpublished-commit rule for other people's emails to every commit and tag, since going public publishes them all; a commit a remote-tracking ref reaches only gets another fix hint.
- The public-check outcome table (public, private, can never be probed, passing failure) above.
- With no ref list from the public check, list refs over the push transport (public pushes only), then fall back to remote-tracking refs.
- Pure renames add nothing; renamed and edited files compare with their source.
- Short and generic logins get the machine-name floor.
- No migration from the old hooks: nothing was released, and no machine runs them.
- `doctor` reads the global config with its includes, from outside any repo (2026-11-25): it reported a hook kept in an included dotfiles file as missing, passed a real email set there, and read `useConfigOnly` with the `includeIf` of the repo it ran in.
- Accepted and documented gaps: "internal" enterprise repos count as private, so emails pushed there are not checked; so does a public repo whose server answers the plain request with 401, 403 or 404, such as Gerrit's authenticated `/a/` URLs (`https://chromium.googlesource.com/a/chromium/src` answers 401); LFS content, compressed files (zip, gzip, images) and commits made on the forge's website are not checked; a commit already on a private remote and pushed to a public one is checked for your emails and paths but not for others' emails; a push from an app that doesn't get the shell's PATH, such as Xcode, or from a machine without angerona, is not checked.
- ADR 0001 (one hook name per event) no longer applies: there is one hook. Mark it superseded.

## Left to the builder

- Module layout, function names, output wording and colours.
- How the hook command line guards a missing binary (an `sh` one-liner or similar).
- Test layout (unit tests plus bats, as today) and fixture design.
- The order of commits on `main`, as long as each one builds and passes tests.
- README, `Cargo.toml` description, and the GitHub description and topics for the new scope (changing GitHub needs the owner's yes).
