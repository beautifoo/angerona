#!/usr/bin/env bats
# angerona against throwaway repos. Run: bats test/

# For run --separate-stderr.
bats_require_minimum_version 1.5.0

setup() {
	AG=${AG:-$BATS_TEST_DIRNAME/../target/debug/angerona}
	export XDG_CONFIG_HOME=$BATS_TEST_TMPDIR/config HOME=$BATS_TEST_TMPDIR/home
	mkdir -p "$HOME"
	# Keep the user's git config (signing, aliases, colours) out of the tests.
	export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=$BATS_TEST_TMPDIR/gitconfig
	unset EMAIL GIT_AUTHOR_EMAIL GIT_COMMITTER_EMAIL
	git config --global user.name 'Tess Tester'
	git config --global user.email 1+tester@users.noreply.github.com
	git config --global init.defaultBranch main
	# An email set only under a condition that never holds is still yours.
	git config --global includeIf.gitdir:/nonexistent/.path "$BATS_TEST_TMPDIR/work.gitconfig"
	git config --file "$BATS_TEST_TMPDIR/work.gitconfig" user.email me@home.example
	export USER=jdoe ANGERONA_TEST_HOSTS=jdoes-laptop ANGERONA_TEST_VISIBILITY=public
	export TMPDIR=$BATS_TEST_TMPDIR/tmp
	mkdir "$TMPDIR"
	# No test may ask the terminal it runs in; with_tty gives one of its own.
	export TERM=dumb
}

teardown() {
	# angerona leaves nothing in TMPDIR.
	[ -z "$(ls -A "$TMPDIR")" ]
}

# Assertions on $output. bash 3.2 lets a failing [[ ]] through unless it is a
# test's last command, so these are plain commands.
has() { [[ $output == *"$1"* ]] || { echo "output lacks: $1"; return 1; }; }
lacks() { [[ $output != *"$1"* ]] || { echo "output has: $1"; return 1; }; }

# A repo r with the hook, pushing to the bare origin.git.
repo() {
	git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
	git init -q "$BATS_TEST_TMPDIR/r"
	cd "$BATS_TEST_TMPDIR/r"
	git remote add origin "$BATS_TEST_TMPDIR/origin.git"
	git config hook.angerona.event pre-push
	git config hook.angerona.command "$AG check-push"
}

# Writes the file with the text, then commits it.
commit() {
	mkdir -p "$(dirname "$1")"
	printf '%s\n' "$2" >"$1"
	git add "$1"
	git commit -qm "add $1"
}

# Pushes without the hook, to give the remote a history.
push_unchecked() {
	git push --no-verify -q origin "$@"
}

@test "usage on an unknown command" {
	run "$AG" nonsense
	[ "$status" -eq 2 ]
	has "usage:"
}

@test "--help prints the usage on stdout and succeeds" {
	run --separate-stderr "$AG" --help
	[ "$status" -eq 0 ]
	[ -z "$stderr" ]
	has "usage: angerona"
}

@test "-h is --help" {
	run --separate-stderr "$AG" -h
	[ "$status" -eq 0 ]
	has "usage: angerona"
}

@test "--version prints the version" {
	run "$AG" --version
	[ "$status" -eq 0 ]
	grep -Eq '^angerona [0-9]+\.[0-9]+\.[0-9]+$' <<<"$output"
}

@test "-V is --version" {
	run "$AG" -V
	[ "$status" -eq 0 ]
	grep -Eq '^angerona [0-9]+\.[0-9]+\.[0-9]+$' <<<"$output"
}

@test "setup with a stray argument writes nothing" {
	run "$AG" setup --help
	[ "$status" -eq 2 ]
	run git config --global --get hook.angerona.command
	[ "$status" -eq 1 ]
}

@test "a clean push passes" {
	repo
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "a home path in a new file blocks" {
	repo
	commit a.txt /Users/jdoe/x
	run git push origin main
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "an old home path in an edited file passes" {
	repo
	commit a.txt /Users/jdoe/x
	push_unchecked main
	printf 'more\n' >>a.txt
	git commit -qam more
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "a line added then removed in the same push still blocks" {
	repo
	commit a.txt /Users/jdoe/x
	commit a.txt clean
	run git push origin main
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "a merge conflict edit is checked" {
	repo
	commit a.txt one
	git switch -q -c side
	commit a.txt side
	git switch -q main
	commit a.txt main
	git merge -q side || true
	printf '/Users/jdoe/x\n' >a.txt
	git commit -qam merge
	push_unchecked side
	run git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1"
}

@test "a merged-in side is not re-reported" {
	repo
	commit a.txt one
	push_unchecked main
	git switch -q -c side
	commit b.txt /Users/jdoe/x
	push_unchecked side
	git switch -q main
	commit c.txt two
	git merge -q --no-edit side
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "a pure rename passes" {
	repo
	commit a.txt /Users/jdoe/x
	push_unchecked main
	git mv a.txt b.txt
	git commit -qm rename
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "a renamed and edited file reports only the new line" {
	repo
	printf 'one\ntwo\nthree\n/Users/jdoe/old\n' >a.txt
	git add a.txt
	git commit -qm a
	push_unchecked main
	git mv a.txt b.txt
	printf '/Users/jdoe/new\n' >>b.txt
	git commit -qam rename
	run git push origin main
	[ "$status" -eq 1 ]
	has "b.txt:5"
	lacks "b.txt:4"
}

@test "a binary file with a home path blocks" {
	repo
	printf 'x\0\1\2 path=/Users/jdoe/projects/x \0' >bin.dat
	git add bin.dat
	git commit -qm bin
	run git push origin main
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "a UTF-16 file with a home path blocks" {
	repo
	{ printf '\377\376'; printf '/Users/jdoe/x\n' | iconv -f UTF-8 -t UTF-16LE; } >u.txt
	git add u.txt
	git commit -qm utf16
	run git push origin main
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "a file path with the login blocks" {
	repo
	mkdir -p x/jdoe.xcuserdatad
	printf 'hello\n' >x/jdoe.xcuserdatad/y
	git add x
	git commit -qm hello
	run git push origin main
	[ "$status" -eq 1 ]
	has "file x/jdoe.xcuserdatad/y"
}

@test "my email as author blocks" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git -c user.email=me@home.example commit -qm a
	run git push origin main
	[ "$status" -eq 1 ]
	has "author  email me@home.example"
}

@test "the repo's own email is not reported" {
	repo
	git config user.email me@home.example
	commit a.txt "mail me@home.example"
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "another own email is still reported in that repo" {
	repo
	git config user.email work@corp.example
	commit a.txt "mail me@home.example"
	run git push origin main
	has "a.txt:1  email me@home.example"
}

@test "a repo email that is not an address skips nothing" {
	repo
	git config --local user.email jdoe
	git switch -q -c jdoe/fix
	commit a.txt /Users/jdoe/x
	run git push origin jdoe/fix
	has "refs/heads/jdoe/fix  login jdoe"
}

# git commits with these before user.email.
@test "an email set only as author.email or committer.email is found" {
	git config --file "$BATS_TEST_TMPDIR/work.gitconfig" author.email me@author.example
	git config --file "$BATS_TEST_TMPDIR/work.gitconfig" committer.email me@committer.example
	repo
	commit a.txt "me@author.example, me@committer.example"
	run git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1  email me@author.example"
	has "a.txt:1  email me@committer.example"
}

@test "a commit under a name set only as author.name is yours" {
	git config --file "$BATS_TEST_TMPDIR/work.gitconfig" author.name 'Jane Q Public'
	repo
	GIT_AUTHOR_NAME='Jane Q Public' GIT_AUTHOR_EMAIL=old@gone.example commit a.txt hello
	run git push origin main
	[ "$status" -eq 1 ]
	has "author  email old@gone.example"
}

# git stops at such a file only in the repos its includeIf applies to.
@test "a public push is refused when a config file can't be read" {
	repo
	commit a.txt me@home.example
	printf '[user\n\temail = me@home.example\n' >"$BATS_TEST_TMPDIR/work.gitconfig"
	run git push origin main
	[ "$status" -eq 1 ]
	has "can't read $BATS_TEST_TMPDIR/work.gitconfig, a git config file that may hold an email of yours"
}

@test "a private push goes through when a config file can't be read" {
	repo
	commit a.txt me@home.example
	printf '[user\n' >"$BATS_TEST_TMPDIR/work.gitconfig"
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	[ "$status" -eq 0 ]
}

@test "scan stops when a config file can't be read" {
	repo
	commit a.txt hello
	chmod 000 "$BATS_TEST_TMPDIR/work.gitconfig"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "can't read $BATS_TEST_TMPDIR/work.gitconfig"
}

@test "an include that isn't there refuses nothing" {
	rm "$BATS_TEST_TMPDIR/work.gitconfig"
	repo
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 0 ]
}

# From the real home folder up to / and down again: no test writes in there.
@test "an email in a ~user/ include is found" {
	mv "$BATS_TEST_TMPDIR/work.gitconfig" "$BATS_TEST_TMPDIR/mine.gitconfig"
	git config --global includeIf.gitdir:/nonexistent/.path \
		"~$(id -un)/../../../../../../..$BATS_TEST_TMPDIR/mine.gitconfig"
	repo
	commit a.txt "mail me@home.example"
	run git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1  email me@home.example"
}

@test "a repo email set by includeIf is not reported" {
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/r/.path" "$BATS_TEST_TMPDIR/corp.gitconfig"
	git config --file "$BATS_TEST_TMPDIR/corp.gitconfig" user.email work@corp.example
	repo
	commit a.txt "mail work@corp.example"
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "a repo email is skipped when no email is set outside any repo" {
	git config --global --unset user.email
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/r/.path" "$BATS_TEST_TMPDIR/corp.gitconfig"
	git config --file "$BATS_TEST_TMPDIR/corp.gitconfig" user.email work@corp.example
	repo
	commit a.txt "mail work@corp.example"
	run git push origin main
	[ "$status" -eq 0 ]
	run "$AG" scan
	lacks "work@corp.example"
}

@test "a real global email is reported in a repo that sets none" {
	git config --global user.email me@home.example
	repo
	commit a.txt "mail me@home.example"
	run git push origin main
	has "a.txt:1  email me@home.example"
}

@test "a global email in a plain include is still reported" {
	git config --global --unset user.email
	git config --global include.path identity
	git config --file "$BATS_TEST_TMPDIR/identity" user.email me@home.example
	repo
	commit a.txt "mail me@home.example"
	run git push origin main
	has "a.txt:1  email me@home.example"
}

@test "my email in a Co-authored-by trailer blocks" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git commit -qm a -m "Co-authored-by: Me <me@home.example>"
	run git push origin main
	[ "$status" -eq 1 ]
	has me@home.example
}

@test "an unknown committer email on a new commit blocks" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=bob@corp.example git commit -qm a
	run git push origin main
	[ "$status" -eq 1 ]
	has bob@corp.example
}

# A line of the message is never the commit's own field, in any letter case.
@test "a stranger's committer: line in a message passes" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git commit -qm a -m "committer: Bob <bob@corp.example>" -m "tagger: Bob <bob@corp.example>"
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "my email in a committer: line of a message blocks" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git commit -qm a -m "committer: Me <me@home.example>"
	run git push origin main
	[ "$status" -eq 1 ]
	has "message line 3  email me@home.example"
}

@test "an unknown author email on an applied patch passes" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git commit -qm a --author "Bob <bob@corp.example>"
	run git push origin main
	[ "$status" -eq 0 ]
}

@test "an upstream contributor's email on a fork sync passes" {
	repo
	commit a.txt one
	push_unchecked main
	git init -q --bare "$BATS_TEST_TMPDIR/upstream.git"
	git clone -q "$BATS_TEST_TMPDIR/origin.git" "$BATS_TEST_TMPDIR/up"
	(
		cd "$BATS_TEST_TMPDIR/up"
		printf 'two\n' >>a.txt
		git -c user.name=Bob -c user.email=bob@corp.example commit -qam two
		git push -q "$BATS_TEST_TMPDIR/upstream.git" main
	)
	git remote add upstream "$BATS_TEST_TMPDIR/upstream.git"
	git fetch -q upstream
	git merge -q --ff-only upstream/main
	run git push origin main
	[ "$status" -eq 0 ]
}

# A fork sync sends upstream's tags on published commits: their tagger is
# judged like a committer.
@test "a stranger's tag on a pushed commit passes" {
	repo
	commit a.txt hello
	git push -q origin main
	GIT_COMMITTER_NAME=Bob GIT_COMMITTER_EMAIL=bob@corp.example git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 0 ]
}

@test "a stranger's tag on an unpushed commit is checked" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=bob@corp.example git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 1 ]
	has bob@corp.example
}

# The usual unknown email of yours is the one git guesses: login@machine.
@test "your tag on a pushed commit under a guessed email is checked" {
	repo
	commit a.txt hello
	git push -q origin main
	GIT_COMMITTER_EMAIL=jdoe@jdoes-laptop.local git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 1 ]
}

# An old release tag under a personal email no config holds any more: the
# tagger's name is still yours.
@test "your old-email tag on a pushed commit is checked" {
	repo
	commit a.txt hello
	git push -q origin main
	GIT_COMMITTER_EMAIL=me@old-personal.example git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 1 ]
	has me@old-personal.example
}

# A name only this repo sets is yours too.
@test "your old-email tag under the repo's own name is checked" {
	repo
	git config user.name 'JD Alias'
	commit a.txt hello
	git push -q origin main
	GIT_COMMITTER_EMAIL=jd@old-personal.example git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 1 ]
}

# A tag on a tag is judged by the commit at the end of the chain.
@test "a stranger's tag on a tag of a pushed commit passes" {
	repo
	commit a.txt hello
	git push -q origin main
	git tag -a v1 -m v1
	GIT_COMMITTER_NAME=Bob GIT_COMMITTER_EMAIL=bob@corp.example git tag -a v1-outer -m outer v1
	run git push origin v1-outer
	[ "$status" -eq 0 ]
}

@test "a merged signed tag's tagger is checked" {
	repo
	commit a.txt hello
	head=$(git rev-parse HEAD)
	me='Tester <1+tester@users.noreply.github.com> 1 +0000'
	printf '%s\n' "tree $(git rev-parse 'HEAD^{tree}')" "parent $head" "author $me" "committer $me" \
		"mergetag object $head" ' type commit' ' tag v1' ' tagger W <me@home.example> 1 +0000' ' ' \
		' v1' ' -----BEGIN PGP SIGNATURE-----' ' ' ' iQEzBAABCAAd' ' -----END PGP SIGNATURE-----' \
		'' 'Merge tag v1' >"$BATS_TEST_TMPDIR/merge"
	git update-ref refs/heads/main "$(git hash-object -t commit -w "$BATS_TEST_TMPDIR/merge")"
	run git push origin main
	[ "$status" -eq 1 ]
	has "header  email me@home.example"
}

# Merges a hand-made signed tag whose tagger is $1, named $2 or v1, into main.
merge_tag() {
	head=$(git rev-parse HEAD)
	me='Tester <1+tester@users.noreply.github.com> 1 +0000'
	printf '%s\n' "tree $(git rev-parse 'HEAD^{tree}')" "parent $head" "author $me" "committer $me" \
		"mergetag object $head" ' type commit' " tag ${2-v1}" " tagger $1 1 +0000" ' ' \
		' v1' ' -----BEGIN PGP SIGNATURE-----' ' ' ' iQEzBAABCAAd' ' -----END PGP SIGNATURE-----' \
		'' 'Merge tag v1' >"$BATS_TEST_TMPDIR/merge"
	git update-ref refs/heads/main "$(git hash-object -t commit -w "$BATS_TEST_TMPDIR/merge")"
}

@test "your merged tag under an old email is checked" {
	repo
	commit a.txt hello
	git push -q origin main
	merge_tag 'Tess Tester <me@old-personal.example>'
	run git push origin main
	[ "$status" -eq 1 ]
	has "mergetag tagger  email me@old-personal.example"
}

# With no -----END line it is no signature, as in a tag of its own.
@test "a path after a signature start with no end in a merged tag is found" {
	repo
	commit a.txt hello
	head=$(git rev-parse HEAD)
	me='Tester <1+tester@users.noreply.github.com> 1 +0000'
	printf '%s\n' "tree $(git rev-parse 'HEAD^{tree}')" "parent $head" "author $me" "committer $me" \
		"mergetag object $head" ' type commit' ' tag v1' " tagger $me" ' ' \
		' v1' ' -----BEGIN PGP SIGNATURE-----' ' /Users/jdoe' \
		'' 'Merge tag v1' >"$BATS_TEST_TMPDIR/merge"
	git update-ref refs/heads/main "$(git hash-object -t commit -w "$BATS_TEST_TMPDIR/merge")"
	run git push origin main
	[ "$status" -eq 1 ]
	has "header  home path /Users/jdoe"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "header  home path /Users/jdoe"
}

# Merging upstream's signed release stays quiet.
@test "a stranger's merged tag passes" {
	repo
	commit a.txt hello
	git push -q origin main
	merge_tag 'Bob <bob@corp.example>'
	run git push origin main
	[ "$status" -eq 0 ]
}

# The committer fix (--amend --no-edit) keeps the author.
@test "your old email left in the author is checked" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	GIT_AUTHOR_EMAIL=me@old-personal.example GIT_COMMITTER_EMAIL=me@old-personal.example git commit -qm a
	git commit -q --amend --no-edit
	run git push origin main
	[ "$status" -eq 1 ]
	has "author  email me@old-personal.example"
	has "reset-author"
}

# With no user.name, git commits under the account's own name.
@test "your old-email commit under git's fallback name is checked" {
	repo
	git config --global --unset user.name
	# git falls back to the account's full name; a CI account may have none.
	name=$(git var GIT_COMMITTER_IDENT 2>/dev/null | sed 's/ <.*//') || true
	[ "$(printf '%s\n' "$name" | wc -w)" -ge 2 ] || skip "the account gives git no full name"
	printf 'hello\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=me@old-personal.example git commit -qm a
	ANGERONA_TEST_VISIBILITY=private git push -q origin main
	git init -q --bare "$BATS_TEST_TMPDIR/public.git"
	git remote add public "$BATS_TEST_TMPDIR/public.git"
	run git push public main
	[ "$status" -eq 1 ]
}

# A one-word name may be an upstream stranger's too.
@test "a one-word name of yours never matches a stranger's tag" {
	repo
	git config --global user.name Alex
	commit a.txt hello
	git push -q origin main
	GIT_COMMITTER_NAME=Alex GIT_COMMITTER_EMAIL=alex@upstream.example git tag -a v1 -m v1
	run git push origin v1
	[ "$status" -eq 0 ]
}

@test "doctor notes a one-word name" {
	only_git
	good_setup
	git config --global user.name Alex
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "note: name Alex is one word, too common to tell your old commits and tags by"
}

# Published counts a private remote too; a public one may still lack it.
@test "your old-email commit a private remote has is checked on a public one" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=me@old-personal.example git commit -qm a
	ANGERONA_TEST_VISIBILITY=private git push -q origin main
	git init -q --bare "$BATS_TEST_TMPDIR/public.git"
	git remote add public "$BATS_TEST_TMPDIR/public.git"
	run git push public main
	[ "$status" -eq 1 ]
	has me@old-personal.example
}

@test "a tag on a tree is checked" {
	repo
	commit a.txt hello
	commit d/b.txt /Users/jdoe/x
	git tag -a t -m t 'HEAD^{tree}'
	run git push origin t
	[ "$status" -eq 1 ]
	has "d/b.txt:1"
}

# The fix, followed as printed, sends the tag and makes no branch.
@test "a tag named after my login gets the fix for a tag's name" {
	repo
	commit a.txt hello
	git push -q origin main
	git tag -a jdoe/v1 -m release
	run git push origin jdoe/v1
	[ "$status" -eq 1 ]
	has "ref refs/tags/jdoe/v1  login jdoe"
	has "fix: make the tag again under another name: git tag -a <new> '<name>^{}' && git tag -d <name>"
	lacks "refs/heads/"
	git tag -a v1 -m release 'jdoe/v1^{}' && git tag -d jdoe/v1
	run git push origin v1
	[ "$status" -eq 0 ]
	[ "$(git ls-remote --refs origin | cut -f2)" = $'refs/heads/main\nrefs/tags/v1' ]
}

# The tag object holds the name the tag was made with.
@test "a login in the name inside a tag object is found" {
	repo
	commit a.txt hello
	git push -q origin main
	git tag -a jdoe/v1 -m release
	name="tag $(git rev-parse --short=7 jdoe/v1) name  login jdoe"
	run git push origin jdoe/v1:refs/tags/v1
	[ "$status" -eq 1 ]
	has "$name"
	has "fix: make the tag again under another name"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "$name"
	has "fix: make the tag again under another name"
	lacks "re-create the tag"
}

@test "a login in the name of a merged tag is found" {
	repo
	commit a.txt hello
	git push -q origin main
	merge_tag 'Tester <1+tester@users.noreply.github.com>' jdoe/v1
	run git push origin main
	[ "$status" -eq 1 ]
	has "mergetag name  login jdoe"
	has "merge <tag>^{commit} instead"
}

# There is no commit to amend: only the tag names the file.
@test "a file that a tag names gets the fix for a tag" {
	repo
	commit a.txt hello
	blob=$(printf '/Users/jdoe/x\n' | git hash-object -w --stdin)
	git tag -a filetag -m release "$blob"
	git tag light "$blob"
	for tag in filetag light; do
		run git push origin "$tag"
		[ "$status" -eq 1 ]
		has "home path /Users/jdoe"
		has "fix: re-create the tag"
		lacks "amend or rebase"
	done
}

@test "a branch named after my login blocks" {
	repo
	git switch -q -c jdoe/fix
	commit a.txt hello
	run git push origin jdoe/fix
	[ "$status" -eq 1 ]
	has refs/heads/jdoe/fix
}

@test "the local branch name is not checked" {
	repo
	git switch -q -c jdoe/fix
	commit a.txt hello
	run git push origin jdoe/fix:refs/heads/fix
	[ "$status" -eq 0 ]
}

@test "a branch name the remote already has is not checked again" {
	repo
	git switch -q -c jdoe/fix
	commit a.txt hello
	push_unchecked jdoe/fix
	commit b.txt more
	run git push origin jdoe/fix
	[ "$status" -eq 0 ]
}

# Only a branch's own name is checked as a branch name, as before.
@test "a push to a login-named ref under refs/remotes passes" {
	repo
	commit a.txt hello
	run git push origin HEAD:refs/remotes/upstream/jdoe/fix
	[ "$status" -eq 0 ]
}

@test "a home path to a private remote blocks" {
	repo
	commit a.txt /Users/jdoe/x
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1  home path /Users/jdoe"
}

# A forge lists what a public repo has, so only what is new to it is checked.
@test "a public push checks only what the forge doesn't list" {
	repo
	commit a.txt /Users/jdoe/x
	listed=$(git rev-parse HEAD)
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 1 ]
	ANGERONA_TEST_VISIBILITY=public:$listed run git push origin main
	[ "$status" -eq 0 ]
	lacks "scanning the whole history"
}

@test "a private push asks the remote nothing" {
	repo
	commit a.txt /Users/jdoe/x
	# Opening the push transport, or asking for a password, runs this.
	printf '#!/bin/sh\ntouch "%s/asked"\nexit 1\n' "$BATS_TEST_TMPDIR" >"$BATS_TEST_TMPDIR/ask"
	chmod +x "$BATS_TEST_TMPDIR/ask"
	export GIT_SSH_COMMAND=$BATS_TEST_TMPDIR/ask GIT_ASKPASS=$BATS_TEST_TMPDIR/ask
	printf 'refs/heads/main %s refs/heads/main %040d\n' "$(git rev-parse HEAD)" 0 >"$BATS_TEST_TMPDIR/refs"
	ANGERONA_TEST_VISIBILITY=private run "$AG" check-push origin ssh://git@127.0.0.1:9/r.git <"$BATS_TEST_TMPDIR/refs"
	[ ! -e "$BATS_TEST_TMPDIR/asked" ]
	has "a.txt:1  home path /Users/jdoe"
}

@test "a private first push says it does not ask" {
	repo
	commit a.txt hello
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	has "note: not asking private $BATS_TEST_TMPDIR/origin.git what it holds"
}

@test "the private-push note shows a remote under home as ~" {
	repo
	git init -q --bare "$HOME/origin.git"
	git remote set-url origin "$HOME/origin.git"
	commit a.txt hello
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	has "note: not asking private ~/origin.git what it holds"
}

@test "the private-push note shows a file:// remote under home as ~" {
	repo
	git init -q --bare "$HOME/origin.git"
	git remote set-url origin "file://$HOME/origin.git"
	commit a.txt hello
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	has "note: not asking private file://~/origin.git what it holds"
}

# git ignores the host of a file:// URL, so the push works.
@test "the private-push note shows a file:// remote with a host as ~" {
	repo
	git init -q --bare "$HOME/origin.git"
	git remote set-url origin "file://localhost$HOME/origin.git"
	commit a.txt hello
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	has "note: not asking private file://localhost~/origin.git what it holds"
}

# git ignores the user and password of a file:// URL, so the push works.
@test "the private-push note drops a file:// remote's user and password" {
	repo
	git init -q --bare "$HOME/origin.git"
	git remote set-url origin "file://me:secret@localhost$HOME/origin.git"
	commit a.txt hello
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	has "note: not asking private file://localhost~/origin.git what it holds"
	lacks "secret"
}

# A remote's path can hold the home folder after a host too.
@test "the private-push note shows a home path after a host as ~" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "localhost:$HOME/origin.git" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	has "note: not asking private localhost:~/origin.git what it holds"
}

# Only a path that starts with the home folder is under it.
@test "the private-push note keeps a home path deeper in a path" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "/mnt/old$HOME/origin.git" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	has "note: not asking private /mnt/old$HOME/origin.git what it holds"
}

# git reads /~/ after a URL's host as the home folder.
@test "the private-push note keeps the slash after a URL's host" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "ssh://localhost$HOME/origin.git" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	has "note: not asking private ssh://localhost/~/origin.git what it holds"
}

# git gives the hook a <helper>::<address> remote whole.
@test "the private-push note shows a helper remote's home path as ~" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "gcrypt::$HOME/backup" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	has "note: not asking private gcrypt::~/backup what it holds"
}

@test "the private-push note shows a home path in an ext command as ~" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "ext::ssh host %S $HOME/r.git" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	has "note: not asking private ext::ssh host %S ~/r.git what it holds"
}

@test "the private-push note drops the user of an scp URL with an IPv6 host" {
	repo
	commit a.txt hello
	sha=$(git rev-parse HEAD)
	run env ANGERONA_TEST_VISIBILITY=private "$AG" check-push origin "jdoe@[::1]:$HOME/origin.git" <<<"refs/heads/main $sha refs/heads/main 0000000000000000000000000000000000000000"
	lacks "jdoe@"
}

@test "my email to a private remote passes" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	git -c user.email=me@home.example commit -qm a
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	[ "$status" -eq 0 ]
}

@test "an unknown committer email to a private remote passes" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=bob@corp.example git commit -qm a
	ANGERONA_TEST_VISIBILITY=private run git push origin main
	[ "$status" -eq 0 ]
}

# A repo r that keeps its refs as reftable, which gix can't read.
reftable_repo() {
	git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
	git init -q --ref-format=reftable "$BATS_TEST_TMPDIR/r"
	cd "$BATS_TEST_TMPDIR/r"
	git remote add origin "$BATS_TEST_TMPDIR/origin.git"
	git config hook.angerona.event pre-push
	git config hook.angerona.command "$AG check-push"
	commit a.txt hello
}

@test "a push from a reftable repo is refused" {
	reftable_repo
	run git push origin main
	[ "$status" -ne 0 ]
	has "this repo keeps its refs as reftable or outside its git folder, which angerona can't read"
}

@test "scan of a reftable repo says it can't read it" {
	reftable_repo
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "this repo keeps its refs as reftable or outside its git folder, which angerona can't read"
}

# git writes the URI form when GIT_REFERENCE_BACKEND names a place.
@test "a push from a repo with reftable refs elsewhere is refused" {
	git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
	mkdir "$BATS_TEST_TMPDIR/refs"
	GIT_REFERENCE_BACKEND="reftable://$BATS_TEST_TMPDIR/refs" git init -q "$BATS_TEST_TMPDIR/r"
	cd "$BATS_TEST_TMPDIR/r"
	git remote add origin "$BATS_TEST_TMPDIR/origin.git"
	git config hook.angerona.event pre-push
	git config hook.angerona.command "$AG check-push"
	commit a.txt hello
	run git push origin main
	[ "$status" -ne 0 ]
	has "which angerona can't read"
}

# Since git 2.98 GIT_REF_STORAGE_FORMAT is the name, GIT_REFERENCE_BACKEND
# the old one. angerona runs by hand here, since an older git ignores it.
@test "scan refuses a repo that GIT_REF_STORAGE_FORMAT points at reftable" {
	repo
	commit a.txt hello
	GIT_REF_STORAGE_FORMAT=reftable run "$AG" scan
	[ "$status" -eq 1 ]
	has "which angerona can't read"
}

# A git before 2.98 reads only the old name, whatever the new one says.
@test "scan refuses when GIT_REFERENCE_BACKEND alone points at reftable" {
	repo
	commit a.txt hello
	GIT_REF_STORAGE_FORMAT=files GIT_REFERENCE_BACKEND=reftable run "$AG" scan
	[ "$status" -eq 1 ]
	has "which angerona can't read"
}

# A git before 2.98 ignores GIT_REF_STORAGE_FORMAT and reads the repo's
# reftable store.
@test "GIT_REF_STORAGE_FORMAT=files doesn't let a reftable repo through" {
	reftable_repo
	GIT_REF_STORAGE_FORMAT=files run "$AG" scan
	[ "$status" -eq 1 ]
	has "which angerona can't read"
}

# git reads extensions only from the repo's own config.
@test "a global extensions.refStorage doesn't refuse a files repo" {
	repo
	git config --global extensions.refStorage reftable
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 0 ]
}

# git reads extensions without following the repo config's includes.
@test "an extensions.refStorage in an include doesn't refuse a files repo" {
	repo
	git config core.repositoryformatversion 1
	git config --file "$BATS_TEST_TMPDIR/inc.gitconfig" extensions.refStorage reftable
	git config include.path "$BATS_TEST_TMPDIR/inc.gitconfig"
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 0 ]
}

# files:// with no path names the repo's own files store.
@test "a files:// ref store in the git folder passes" {
	repo
	git config core.repositoryformatversion 1
	git config extensions.refStorage files://
	commit a.txt hello
	run git push origin main
	[ "$status" -eq 0 ]
}

# A linked worktree wt of repo r, as the cwd.
worktree() {
	repo
	commit a.txt hello
	git worktree add -q "$BATS_TEST_TMPDIR/wt" -b wt
	cd "$BATS_TEST_TMPDIR/wt"
}

# git reads a relative files:// path from the common dir, and a linked
# worktree's own refs from worktrees/<id> below it.
@test "in a linked worktree, files:// naming the common dir passes" {
	worktree
	GIT_REFERENCE_BACKEND=files://. run "$AG" scan
	[ "$status" -eq 0 ]
}

@test "in a linked worktree, files:// naming its git dir is refused" {
	worktree
	GIT_REFERENCE_BACKEND="files://$(git rev-parse --absolute-git-dir)" run "$AG" scan
	[ "$status" -eq 1 ]
	has "which angerona can't read"
}

@test "in a linked worktree, a relative files:// path is read from the common dir" {
	worktree
	GIT_REFERENCE_BACKEND=files://../.. run "$AG" scan
	[ "$status" -eq 1 ]
	has "which angerona can't read"
}

@test "a deletion-only push passes" {
	repo
	commit a.txt /Users/jdoe/x
	push_unchecked main main:other
	run git push origin :other
	[ "$status" -eq 0 ]
}

@test "a Latin-1 message still matches" {
	repo
	printf 'hello\n' >a.txt
	git add a.txt
	printf 'caf\351 /Users/jdoe\n' >"$BATS_TEST_TMPDIR/msg"
	git commit -q -F "$BATS_TEST_TMPDIR/msg"
	run git push origin main
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "the hook works from a linked worktree" {
	repo
	commit a.txt hello
	git worktree add -q "$BATS_TEST_TMPDIR/wt" -b wt
	cd "$BATS_TEST_TMPDIR/wt"
	commit b.txt /Users/jdoe/x
	run git push origin wt
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "an unreadable object refuses the push" {
	repo
	commit a.txt hello
	blob=$(git rev-parse HEAD:a.txt)
	object=.git/objects/${blob:0:2}/${blob:2}
	chmod u+w "$object"
	printf 'garbage' >"$object"
	run git push origin main
	[ "$status" -eq 1 ]
	has "refusing to push"
}

# A fork sync from a blobless clone: the fork has upstream's first commit, and
# upstream's new blob, which names you, was never fetched here.
blobless_fork_sync() {
	git init -q --bare "$BATS_TEST_TMPDIR/upstream.git"
	git -C "$BATS_TEST_TMPDIR/upstream.git" config uploadpack.allowFilter true
	git init -q --bare "$BATS_TEST_TMPDIR/fork.git"
	git clone -q "$BATS_TEST_TMPDIR/upstream.git" "$BATS_TEST_TMPDIR/up" 2>/dev/null
	cd "$BATS_TEST_TMPDIR/up"
	commit a.txt one
	git push -q origin main
	git push -q "$BATS_TEST_TMPDIR/fork.git" main
	git clone -q --filter=blob:none "file://$BATS_TEST_TMPDIR/upstream.git" "$BATS_TEST_TMPDIR/r"
	commit b.txt /Users/jdoe/x
	git push -q origin main
	cd "$BATS_TEST_TMPDIR/r"
	git fetch -q origin
	git remote add fork "$BATS_TEST_TMPDIR/fork.git"
	git fetch -q fork
	git config hook.angerona.event pre-push
	git config hook.angerona.command "$AG check-push"
}

@test "a blobless clone says how to fetch what a push lacks" {
	blobless_fork_sync
	run git push fork origin/main:refs/heads/main
	[ "$status" -eq 1 ]
	has "git backfill --no-sparse <remote>/<branch>..<commit>"
}

@test "a blobless clone checks a push once that fetch has run" {
	git backfill -h 2>&1 | grep -q revision-range || skip "git backfill takes a range from git 2.55"
	blobless_fork_sync
	git backfill --no-sparse fork/main..origin/main
	run git push fork origin/main:refs/heads/main
	[ "$status" -eq 1 ]
	has "b.txt:1  home path /Users/jdoe"
}

# Runs the command with a terminal that answers with INPUT, as the hook's /dev/tty.
with_tty() {
	local input=$1
	shift
	export TERM=xterm
	if [[ $(uname) == Darwin ]]; then
		{ printf '%s' "$input"; sleep 1; } | script -q /dev/null "$@"
	else
		{ printf '%s' "$input"; sleep 1; } | script -qec "$(printf '%q ' "$@")" /dev/null
	fi
}

@test "answering y pushes past a finding" {
	repo
	commit a.txt /Users/jdoe/x
	run with_tty $'y\n' git push origin main
	[ "$status" -eq 0 ]
	has "Push anyway?"
}

@test "the default is no" {
	repo
	commit a.txt /Users/jdoe/x
	run with_tty $'\n' git push origin main
	[ "$status" -eq 1 ]
	has "other hooks may still refuse this push"
	has "Push anyway?"
	lacks "--no-verify"
}

@test "without a terminal a finding blocks and names --no-verify" {
	repo
	commit a.txt /Users/jdoe/x
	run git push origin main
	[ "$status" -eq 1 ]
	has "fix the lines above and push again"
	has "--no-verify"
}

@test "an unprobeable URL asks on every push and saves nothing" {
	repo
	commit a.txt me@home.example
	export ANGERONA_TEST_VISIBILITY=unprobeable
	run with_tty $'n\n' git push origin main
	[ "$status" -eq 0 ]
	commit b.txt me@home.example
	run with_tty $'n\n' git push origin main
	[ "$status" -eq 0 ]
	has "Treat"
	run git config --local --get-regexp '^angerona\.'
	[ "$status" -eq 1 ]
}

@test "a home path to a URL answered private blocks" {
	repo
	commit a.txt /Users/jdoe/x
	export ANGERONA_TEST_VISIBILITY=unprobeable
	run with_tty $'n\nn\n' git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1  home path /Users/jdoe"
}

@test "an unprobeable URL answered yes is checked as public" {
	repo
	commit a.txt me@home.example
	export ANGERONA_TEST_VISIBILITY=unprobeable
	run with_tty $'y\nn\n' git push origin main
	[ "$status" -eq 1 ]
	has "email me@home.example"
}

@test "an unprobeable URL with no terminal is checked as public" {
	repo
	export ANGERONA_TEST_VISIBILITY=unprobeable
	commit a.txt me@home.example
	run git push origin main      # TERM=dumb: no terminal
	[ "$status" -eq 1 ]
	has "email me@home.example"
	lacks "Treat"
}

@test "a passing failure is checked as public without asking" {
	repo
	commit a.txt me@home.example
	export ANGERONA_TEST_VISIBILITY=passing
	run with_tty $'n\n' git push origin main
	[ "$status" -eq 1 ]
	has "email me@home.example"
	lacks "Treat"
}

# A shell line that runs the hook as git would for a push of HEAD to main at a
# URL with a user and token, the refs on its stdin.
token_push() {
	printf 'refs/heads/main %s refs/heads/main %040d\n' "$(git rev-parse HEAD)" 0 >"$BATS_TEST_TMPDIR/refs"
	echo "'$AG' check-push origin https://me:token@example.invalid/r.git <'$BATS_TEST_TMPDIR/refs'"
}

@test "the unprobeable-URL question hides the URL's credentials" {
	repo
	commit a.txt hello
	export ANGERONA_TEST_VISIBILITY=unprobeable
	run with_tty $'n\n' sh -c "$(token_push)"
	has "Treat https://example.invalid/r.git as public?"
	lacks token
}

@test "the unprobeable-URL question shows a home path as ~" {
	repo
	commit a.txt hello
	export ANGERONA_TEST_VISIBILITY=unprobeable
	printf 'refs/heads/main %s refs/heads/main %040d\n' "$(git rev-parse HEAD)" 0 >"$BATS_TEST_TMPDIR/refs"
	run with_tty $'n\n' sh -c "'$AG' check-push origin 'localhost:$HOME/r.git' <'$BATS_TEST_TMPDIR/refs'"
	has "Treat localhost:~/r.git as public?"
}

# A bin dir holding only git.
only_git() {
	mkdir -p "$BATS_TEST_TMPDIR/bin"
	ln -sf "$(command -v git)" "$BATS_TEST_TMPDIR/bin/git"
}

# A repo r pushing to origin.git, with only the global hook from setup.
global_repo() {
	git init -q --bare "$BATS_TEST_TMPDIR/origin.git"
	git init -q "$BATS_TEST_TMPDIR/r"
	cd "$BATS_TEST_TMPDIR/r"
	git remote add origin "$BATS_TEST_TMPDIR/origin.git"
}

HOOK='f() { if command -v angerona >/dev/null 2>&1; then angerona check-push "$@"; else echo '\''angerona not found, push not checked: put it on the PATH git gives this hook'\'' >&2; fi; }; f'

@test "setup writes the hook into the global config" {
	only_git
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 0 ]
	[ "$(git config --global hook.angerona.command)" = "$HOOK" ]
}

@test "setup refuses a git that skips config hooks" {
	mkdir -p "$BATS_TEST_TMPDIR/oldbin"
	printf '#!/bin/sh\necho "git version 2.39.5"\n' >"$BATS_TEST_TMPDIR/oldbin/git"
	chmod +x "$BATS_TEST_TMPDIR/oldbin/git"
	PATH=$BATS_TEST_TMPDIR/oldbin:$PATH run "$AG" setup
	[ "$status" -eq 1 ]
	has "skips config hooks"
	run git config --global --get hook.angerona.command
	[ "$status" -eq 1 ]
}

@test "setup sets the pre-push event" {
	only_git
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$(git config --global hook.angerona.event)" = pre-push ]
}

@test "setup keeps the home path out of the global config" {
	only_git
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	run grep -e /Users/ -e "$HOME" "$GIT_CONFIG_GLOBAL"
	[ "$status" -eq 1 ]
}

@test "setup writes through a symlinked config" {
	only_git
	printf '' >"$BATS_TEST_TMPDIR/real"
	ln -s "$BATS_TEST_TMPDIR/real" "$BATS_TEST_TMPDIR/link"
	export GIT_CONFIG_GLOBAL=$BATS_TEST_TMPDIR/link
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ -L "$BATS_TEST_TMPDIR/link" ]
	grep -q 'event = pre-push' "$BATS_TEST_TMPDIR/real"
}

@test "the hook line runs angerona from PATH" {
	only_git
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	mkdir "$BATS_TEST_TMPDIR/ag"
	ln -s "$AG" "$BATS_TEST_TMPDIR/ag/angerona"
	global_repo
	commit a.txt /Users/jdoe/x
	PATH=$BATS_TEST_TMPDIR/ag:$BATS_TEST_TMPDIR/bin:/bin run git push origin main
	[ "$status" -eq 1 ]
	has "this push names you"
}

@test "without angerona the push goes through unchecked, with a note" {
	only_git
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	global_repo
	commit a.txt /Users/jdoe/x
	PATH=$BATS_TEST_TMPDIR/bin:/bin run git push origin main
	[ "$status" -eq 0 ]
	has "angerona not found, push not checked: put it on the PATH git gives this hook"
	[ "$(git --git-dir="$BATS_TEST_TMPDIR/origin.git" rev-parse main)" = "$(git rev-parse HEAD)" ]
}

@test "scan of a clean repo passes" {
	repo
	commit a.txt hello
	run "$AG" scan
	[ "$status" -eq 0 ]
}

@test "scan reports an old home path deleted since" {
	repo
	commit a.txt /Users/jdoe/x
	git rm -q a.txt
	git commit -qm remove
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "scan reports a current file" {
	repo
	commit a.txt /Users/jdoe/x
	run "$AG" scan
	has "current a.txt:1"
}

@test "scan reports your own email written with %40" {
	repo
	commit a.txt 'see https://x.example/?to=me%40home.example'
	run "$AG" scan
	has "current a.txt:1  email me%40home.example"
}

@test "scan says to fix a pushed file in a new commit" {
	repo
	commit a.txt /Users/jdoe/x
	push_unchecked main
	run "$AG" scan
	has "already pushed: fix it in a new commit; a rewrite needs a force push, and everyone who has the old commits must re-clone or rebase onto the new ones, never merge them back"
	lacks "a new commit can't change this"
	lacks "filter-repo"
	lacks "amend or rebase"
}

@test "scan keeps rewrite hints for unpushed commits" {
	repo
	commit a.txt /Users/jdoe/x
	run "$AG" scan
	has "amend or rebase"
	has "filter-repo"
}

# Offline, scan can't tell which tags a remote has, so one hint covers both.
@test "scan gives every tag one hint, with no filter-repo" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git tag -a v1 -m release
	run "$AG" scan
	has "fix: re-create the tag (git tag -d <name> && git tag -a <name> <commit>); if a remote has it, make a new tag instead: a plain git fetch never moves a tag a clone has"
	lacks "filter-repo"
}

@test "scan gives a tag on a file the tag hint" {
	repo
	commit a.txt hello
	blob=$(printf '/Users/jdoe/x\n' | git hash-object -w --stdin)
	git tag -a filetag -m release "$blob"
	run "$AG" scan
	has "if a remote has it, make a new tag instead"
	lacks "amend or rebase"
	lacks "filter-repo"
	[ "$(grep -c /Users/jdoe <<<"$output")" -eq 1 ]
}

@test "scan reads a file that a lightweight tag names" {
	repo
	commit a.txt hello
	git tag filetag "$(printf '/Users/jdoe/x\n' | git hash-object -w --stdin)"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
	has "if a remote has it, make a new tag instead"
	lacks "filter-repo"
}

@test "scan marks a pushed commit in a mixed run" {
	repo
	commit a.txt /Users/jdoe/x
	push_unchecked main
	commit b.txt /Users/jdoe/y
	run "$AG" scan
	has "a.txt:1 (pushed)  home path"
	lacks "b.txt:1 (pushed)"
}

@test "scan says only a rewrite takes out a pushed email" {
	repo
	printf 'one\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git commit -qm a
	push_unchecked main
	run "$AG" scan
	has "email jdoe@old-mac.local: committer in 1 commit (1 pushed)"
	has "already pushed: a new commit can't change this, only a rewrite with a force push; pull requests, forks and clones keep the old commits, and everyone who has them must re-clone or rebase onto the new ones, never merge them back"
	lacks "fix it in a new commit"
	lacks "rebase -i"
	lacks "filter-repo"
}

@test "scan says only a rewrite takes out a detail in a pushed message" {
	repo
	printf 'one\n' >a.txt
	git add a.txt
	git commit -qm 'see /Users/jdoe/x'
	push_unchecked main
	run "$AG" scan
	has "(pushed)  home path"
	has "only a rewrite with a force push"
	lacks "fix it in a new commit"
}

@test "scan keeps both fixes for a mixed email group" {
	repo
	printf 'one\n' >a.txt
	git add a.txt
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git commit -qm a
	push_unchecked main
	printf 'two\n' >b.txt
	git add b.txt
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git commit -qm b
	run "$AG" scan
	has "email jdoe@old-mac.local: committer in 2 commits (1 pushed)"
	has "already pushed"
	has "rebase -i"
}

# The committer's name holds the address too: still one commit.
@test "scan counts a commit once per field" {
	repo
	printf 'one\n' >a.txt
	git add a.txt
	GIT_COMMITTER_NAME=me@home.example GIT_COMMITTER_EMAIL=me@home.example git commit -qm a
	push_unchecked main
	run "$AG" scan
	has "email me@home.example: committer in 1 commit (1 pushed)"
}

@test "scan reports a login-named branch only a remote doesn't have" {
	repo
	commit a.txt hello
	git branch jdoe/x
	run "$AG" scan
	has "ref refs/heads/jdoe/x  login jdoe"
	has "push under another name"
	lacks "filter-repo"
	lacks "git fetch --all"
}

@test "scan gives a login-named tag the fix for a tag's name" {
	repo
	commit a.txt hello
	git tag jdoe/v1
	run "$AG" scan
	has "ref refs/tags/jdoe/v1  login jdoe"
	has "fix: make the tag again under another name"
	lacks "refs/heads/"
	lacks "filter-repo"
}

@test "scan says a remote already has a login-named branch, once" {
	repo
	commit a.txt hello
	git branch jdoe/x
	push_unchecked main jdoe/x
	run "$AG" scan
	has "ref refs/heads/jdoe/x  login jdoe"
	lacks "ref refs/remotes/origin/jdoe/x"
	has "fix: a remote has this name: fetch, then rename it there: git push <remote> <remote>/<name>:refs/heads/<new> :refs/heads/<name>"
	lacks "push under another name"
	lacks "filter-repo"
}

@test "scan reports a login-named branch only a remote has" {
	repo
	commit a.txt hello
	git branch jdoe/x
	push_unchecked main jdoe/x
	git branch -q -D jdoe/x
	run "$AG" scan
	has "ref refs/remotes/origin/jdoe/x  login jdoe"
	has "a remote has this name"
}

# gix trusts the repo's own config less when core.worktree names a folder
# another user owns, here root's /usr; git still reads its remotes.
@test "scan reads the remotes when core.worktree is another user's folder" {
	repo
	commit a.txt hello
	git branch jdoe/x
	push_unchecked main jdoe/x
	git branch -q -D jdoe/x
	git config core.worktree /usr
	run "$AG" scan
	has "ref refs/remotes/origin/jdoe/x  login jdoe"
}

# The hint renames what the remote has, even when the local branch moved.
@test "scan's rename hint keeps the remote's commits" {
	repo
	commit a.txt hello
	git switch -q -c jdoe/x
	commit b.txt pushed
	push_unchecked main jdoe/x
	pushed=$(git rev-parse HEAD)
	git switch -q main
	git branch -q -f jdoe/x main
	run "$AG" scan
	has "rename it there: git push <remote> <remote>/<name>:refs/heads/<new> :refs/heads/<name>"
	git push --no-verify -q origin origin/jdoe/x:refs/heads/renamed :refs/heads/jdoe/x
	[ "$(git --git-dir="$BATS_TEST_TMPDIR/origin.git" rev-parse renamed)" = "$pushed" ]
}

# git allows a slash in a remote name.
@test "scan reads a remote name that holds a slash and the login" {
	repo
	commit a.txt hello
	git init -q --bare "$BATS_TEST_TMPDIR/fork.git"
	git remote add fork/jdoe "$BATS_TEST_TMPDIR/fork.git"
	git push --no-verify -q fork/jdoe main
	run "$AG" scan
	lacks "login jdoe"
}

@test "scan matches a pushed branch to a remote name with a slash" {
	repo
	commit a.txt hello
	git branch jdoe/y
	git init -q --bare "$BATS_TEST_TMPDIR/team.git"
	git remote add team/up "$BATS_TEST_TMPDIR/team.git"
	git push --no-verify -q team/up main jdoe/y
	run "$AG" scan
	has "ref refs/heads/jdoe/y  login jdoe"
	has "a remote has this name"
}

@test "scan says to fetch first when it advises a rewrite" {
	repo
	commit a.txt /Users/jdoe/x
	run "$AG" scan
	has "angerona: scan counts a commit as pushed only when a remote-tracking branch of this clone reaches it; run git fetch --all first if a remote may have more"
}

@test "scan says nothing about fetching in a repo with no remote" {
	git init -q "$BATS_TEST_TMPDIR/r"
	cd "$BATS_TEST_TMPDIR/r"
	commit a.txt /Users/jdoe/x
	run "$AG" scan
	has "filter-repo"
	lacks "git fetch --all"
}

@test "scan lists commits newest first, as git log does" {
	repo
	export GIT_COMMITTER_DATE="978307200 +0000"
	commit a.txt /Users/jdoe/a
	git switch -q -c side
	export GIT_COMMITTER_DATE="1041379200 +0000"
	commit b.txt /Users/jdoe/b
	git switch -q main
	export GIT_COMMITTER_DATE="1009843200 +0000"
	commit c.txt /Users/jdoe/c
	run "$AG" scan
	commits=$(grep "^commit" <<<"$output" | sed "s/^commit [0-9a-f]* //; s/:.*//" | tr "\n" " ")
	[ "$commits" = "b.txt c.txt a.txt " ]
}

@test "a push lists commits newest first, as git log does" {
	repo
	export GIT_COMMITTER_DATE="946684800 +0000"
	commit r.txt /Users/jdoe/r
	git switch -q -c side
	export GIT_COMMITTER_DATE="978307200 +0000"
	commit b.txt /Users/jdoe/b
	git switch -q main
	export GIT_COMMITTER_DATE="1009843200 +0000"
	commit c.txt /Users/jdoe/c
	run git push origin main side
	commits=$(grep "^commit" <<<"$output" | sed "s/^commit [0-9a-f]* //; s/:.*//" | tr "\n" " ")
	[ "$commits" = "c.txt b.txt r.txt " ]
}

@test "a push lists tags between its commits, newest first" {
	repo
	export GIT_COMMITTER_DATE="946684800 +0000"
	commit a.txt /Users/jdoe/a
	export GIT_COMMITTER_DATE="978307200 +0000"
	git tag -a v1 -m "from /Users/jdoe/t"
	export GIT_COMMITTER_DATE="1009843200 +0000"
	commit b.txt /Users/jdoe/b
	run git push origin main v1
	places=$(grep "home path" <<<"$output" | sed "s/ [0-9a-f]* / /; s/[: ][0-9].*//" | tr "\n" ",")
	[ "$places" = "commit b.txt,tag message line,commit a.txt," ]
}

@test "scan says to edit a current file" {
	repo
	commit a.txt /Users/jdoe/x
	run "$AG" scan
	has "edit the file and commit"
}

@test "scan skips a colleague's machine-guessed email" {
	repo
	commit a.txt hello
	GIT_COMMITTER_NAME=Pat GIT_COMMITTER_EMAIL=pat@pats-laptop.local git commit -q --amend --no-edit --allow-empty
	run "$AG" scan
	[ "$status" -eq 0 ]
}

@test "scan reports my own machine-guessed email" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git commit -q --amend --no-edit --allow-empty
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "email jdoe@old-mac.local: committer in 1 commit"
}

@test "scan skips others' chosen emails" {
	repo
	commit a.txt hello
	GIT_COMMITTER_NAME=Bob GIT_COMMITTER_EMAIL=bob@corp.example git commit -q --amend --no-edit --allow-empty
	run "$AG" scan
	[ "$status" -eq 0 ]
	lacks bob@corp.example
}

# Before a repo goes public: an old email of yours no config holds any more.
@test "scan reports an old email under your name" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=me@old-personal.example git commit -q --amend --no-edit --allow-empty
	run "$AG" scan
	[ "$status" -eq 1 ]
	has me@old-personal.example
}

@test "scan reports every email with --all-emails" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=bob@corp.example git commit -q --amend --no-edit --allow-empty
	run "$AG" scan --all-emails
	[ "$status" -eq 1 ]
	has "email bob@corp.example: committer in 1 commit"
}

@test "scan never reports an empty email" {
	repo
	commit a.txt hello
	tree=$(git rev-parse 'HEAD^{tree}')
	obj=$(printf 'tree %s\nauthor A <1+a@users.noreply.github.com> 1 +0000\ncommitter Name <> 1 +0000\n\nm\n' "$tree" | git hash-object -t commit -w --stdin)
	git update-ref refs/heads/empty "$obj"
	run "$AG" scan --all-emails
	[ "$status" -eq 0 ]
	lacks "email"
}

@test "a push never reports an empty email" {
	repo
	commit a.txt hello
	tree=$(git rev-parse 'HEAD^{tree}')
	obj=$(printf 'tree %s\nauthor A <1+a@users.noreply.github.com> 1 +0000\ncommitter Name <> 1 +0000\n\nm\n' "$tree" | git hash-object -t commit -w --stdin)
	git update-ref refs/heads/main "$obj"
	run git push -q origin main
	[ "$status" -eq 0 ]
}

@test "scan does not report the repo's own email" {
	repo
	git config user.email me@home.example
	commit a.txt hello
	run "$AG" scan
	[ "$status" -eq 0 ]
}

@test "scan groups an email into one line" {
	repo
	export GIT_AUTHOR_EMAIL=me@home.example
	commit a.txt one
	commit b.txt two
	export GIT_COMMITTER_EMAIL=me@home.example
	commit c.txt three
	run "$AG" scan
	[ "$status" -eq 1 ]
	[ "$(grep -c '^email me@home.example:' <<<"$output")" -eq 1 ]
	has "email me@home.example: author in 3 commits, committer in 1 commit (first "
}

@test "scan keeps the place of an email in a merged tag" {
	repo
	commit a.txt hello
	head=$(git rev-parse HEAD)
	me='Tester <1+tester@users.noreply.github.com> 1 +0000'
	printf '%s\n' "tree $(git rev-parse 'HEAD^{tree}')" "parent $head" "author $me" "committer $me" \
		"mergetag object $head" ' type commit' ' tag v1' ' tagger W <me@home.example> 1 +0000' ' ' \
		' v1' '' 'Merge tag v1' >"$BATS_TEST_TMPDIR/merge"
	git update-ref refs/heads/main "$(git hash-object -t commit -w "$BATS_TEST_TMPDIR/merge")"
	run "$AG" scan
	has "header  email me@home.example"
}

@test "scan lists home paths before emails" {
	repo
	commit a.txt /Users/jdoe/x
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git commit -q --amend --no-edit
	run "$AG" scan
	[[ $output == *$'\n'"current a.txt:1"*$'\n'"email jdoe@old-mac.local:"* ]]
}

@test "scan warns on a shallow clone" {
	repo
	commit a.txt one
	commit b.txt two
	git clone -q --depth 1 "file://$PWD" "$BATS_TEST_TMPDIR/s"
	cd "$BATS_TEST_TMPDIR/s"
	run "$AG" scan
	has "this clone is shallow; run git fetch --unshallow"
}

@test "scan says how to fetch what a partial clone lacks" {
	blobless_fork_sync
	run "$AG" scan
	has "run git backfill --no-sparse --all first"
}

# A git built with its own system file (Homebrew's, nix's) reads it where
# /etc/gitconfig isn't; the wrapper stands in for such a git.
@test "scan reads the system config the git on PATH reads" {
	repo
	commit a.txt hello
	printf '[remote "origin"]\n\tpromisor = true\n' >"$BATS_TEST_TMPDIR/sys.gitconfig"
	mkdir -p "$BATS_TEST_TMPDIR/wrap"
	printf '#!/bin/sh\nGIT_CONFIG_NOSYSTEM=0 GIT_CONFIG_SYSTEM=%s exec %s "$@"\n' "$BATS_TEST_TMPDIR/sys.gitconfig" "$(command -v git)" >"$BATS_TEST_TMPDIR/wrap/git"
	chmod +x "$BATS_TEST_TMPDIR/wrap/git"
	PATH=$BATS_TEST_TMPDIR/wrap:$PATH run env -u GIT_CONFIG_NOSYSTEM "$AG" scan
	has "this clone is partial"
}

@test "scan never changes the repo" {
	repo
	commit a.txt /Users/jdoe/x
	before=$(git rev-parse --all; git status --porcelain)
	run "$AG" scan
	[ "$(git rev-parse --all; git status --porcelain)" = "$before" ]
}

@test "scan reads history only a detached HEAD reaches" {
	repo
	commit a.txt /Users/jdoe/x
	git rm -q a.txt
	git commit -qm remove
	git checkout -q --detach
	git branch -D main -q
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "scan reads history only another worktree's detached HEAD reaches" {
	repo
	commit a.txt hello
	git worktree add -q --detach "$BATS_TEST_TMPDIR/wt"
	cd "$BATS_TEST_TMPDIR/wt"
	commit b.txt /Users/jdoe/x
	cd "$BATS_TEST_TMPDIR/r"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "scan in a linked worktree reads the main one's detached HEAD" {
	repo
	commit a.txt hello
	git worktree add -q "$BATS_TEST_TMPDIR/wt" -b wt
	git switch -q --detach
	commit b.txt /Users/jdoe/x
	cd "$BATS_TEST_TMPDIR/wt"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

# git keeps refs/worktree/* and refs/bisect/* per worktree, and shows a
# worktree only its own.
@test "scan reads the refs only another worktree has" {
	repo
	commit a.txt hello
	git worktree add -q --detach "$BATS_TEST_TMPDIR/wt"
	cd "$BATS_TEST_TMPDIR/wt"
	commit b.txt /Users/jdoe/x
	git update-ref refs/worktree/x HEAD
	git switch -q --detach main
	cd "$BATS_TEST_TMPDIR/r"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

@test "scan names the worktree whose HEAD it can't read" {
	repo
	commit a.txt hello
	git worktree add -q --detach "$BATS_TEST_TMPDIR/wt"
	echo garbage >.git/worktrees/wt/HEAD
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "/r/.git/worktrees/wt: The reference at \"HEAD\" could not be decoded"
}

# A home path only the branch side reaches, with a clean main checked out.
side_branch() {
	repo
	commit a.txt hello
	git switch -q -c side
	commit b.txt /Users/jdoe/x
	git switch -q main
}

# git reads GIT_NAMESPACE only to serve a repo. This one has a HEAD of its
# own, so a scan of its refs alone finds no error.
@test "scan reads every branch when GIT_NAMESPACE is set" {
	side_branch
	git update-ref refs/namespaces/foo/refs/heads/main main
	git symbolic-ref refs/namespaces/foo/HEAD refs/namespaces/foo/refs/heads/main
	GIT_NAMESPACE=foo run "$AG" scan
	[ "$status" -eq 1 ]
	has /Users/jdoe
}

# git follows a symlink below refs/, and gix skips it without an error.
@test "scan refuses a branch whose ref file is a symlink" {
	side_branch
	mv .git/refs/heads/side "$BATS_TEST_TMPDIR/side"
	ln -s "$BATS_TEST_TMPDIR/side" .git/refs/heads/side
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "refs/heads/side is a symlink, which angerona can't read as a ref"
}

# The remote no longer holds side: only packed-refs still says it does, under
# a newer value that gix skips.
@test "a push is refused when a remote-tracking ref is a symlink" {
	side_branch
	git update-ref refs/remotes/origin/main side
	git pack-refs --all
	mkdir -p .git/refs/remotes/origin
	git rev-parse main >"$BATS_TEST_TMPDIR/newer"
	ln -s "$BATS_TEST_TMPDIR/newer" .git/refs/remotes/origin/main
	ANGERONA_TEST_VISIBILITY=private run git push origin side
	[ "$status" -eq 1 ]
	has "refs/remotes/origin/main is a symlink, which angerona can't read as a ref, refusing to push"
}

# A repo whose graft gives main a parent that holds my home path. git push
# sends that commit too, and gix sees only main's own parents.
grafted_repo() {
	side_branch
	echo "$(git rev-parse main) $(git rev-parse side)" >.git/info/grafts
	git branch -qD side
}

@test "scan refuses a repo with grafts" {
	grafted_repo
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "this repo has grafts, which gix ignores"
}

@test "scan refuses a repo whose grafts GIT_GRAFT_FILE names" {
	grafted_repo
	mv .git/info/grafts "$BATS_TEST_TMPDIR/grafts"
	GIT_GRAFT_FILE=$BATS_TEST_TMPDIR/grafts run "$AG" scan
	[ "$status" -eq 1 ]
	has "this repo has grafts, which gix ignores"
}

@test "a push from a repo with grafts is refused" {
	grafted_repo
	run git push origin main
	[ "$status" -eq 1 ]
	has "this repo has grafts, which gix ignores, refusing to push"
}

# Nothing the hook reads, but it opens a repo by scan's rule. The file beside
# the worktree, such as Finder's .DS_Store, is none.
@test "a push is refused when only another worktree's ref is a symlink" {
	repo
	commit a.txt hello
	git worktree add -q "$BATS_TEST_TMPDIR/wt" -b wt
	touch .git/worktrees/.DS_Store
	git push -q origin main
	git -C "$BATS_TEST_TMPDIR/wt" update-ref refs/worktree/keep HEAD
	mv .git/worktrees/wt/refs/worktree/keep "$BATS_TEST_TMPDIR/keep"
	ln -s "$BATS_TEST_TMPDIR/keep" .git/worktrees/wt/refs/worktree/keep
	run git push origin main:side
	[ "$status" -eq 1 ]
	has "refs/worktree/keep is a symlink, which angerona can't read as a ref, refusing to push"
}

@test "scan refuses a symlinked folder of refs, from a linked worktree too" {
	side_branch
	mkdir "$BATS_TEST_TMPDIR/team"
	mv .git/refs/heads/side "$BATS_TEST_TMPDIR/team/side"
	ln -s "$BATS_TEST_TMPDIR/team" .git/refs/heads/team
	git worktree add -q "$BATS_TEST_TMPDIR/wt" -b wt
	cd "$BATS_TEST_TMPDIR/wt"
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "refs/heads/team is a symlink, which angerona can't read as a ref"
}

@test "scan reports my own machine-guessed tagger email" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=jdoe@old-mac.local git tag -a v1 -m release
	run "$AG" scan
	[ "$status" -eq 1 ]
	has "email jdoe@old-mac.local: tagger in 1 tag "
}

@test "scan reports any tagger email with --all-emails" {
	repo
	commit a.txt hello
	GIT_COMMITTER_EMAIL=bob@corp.example git tag -a v1 -m release
	run "$AG" scan --all-emails
	[ "$status" -eq 1 ]
	has "email bob@corp.example: tagger in 1 tag "
}

# A setup that doctor accepts: the hook from setup, useConfigOnly, and
# angerona on PATH. Needs only_git first.
good_setup() {
	git config --global user.useConfigOnly true
	PATH=$BATS_TEST_TMPDIR/bin "$AG" setup >/dev/null
	ln -s "$AG" "$BATS_TEST_TMPDIR/bin/angerona"
}

@test "doctor passes a good setup" {
	only_git
	good_setup
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	lacks "problem:"
}

@test "doctor flags a config file it can't read" {
	only_git
	good_setup
	printf '[user\n' >"$BATS_TEST_TMPDIR/work.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "problem: can't read $BATS_TEST_TMPDIR/work.gitconfig"
}

# An empty event clears those before it.
@test "setup turns the hook on again after an empty event" {
	only_git
	good_setup
	git config --global --add hook.angerona.event ''
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.event is empty in $GIT_CONFIG_GLOBAL, which clears pre-push, so git skips the hook; fix: remove that line there, then angerona setup"
	lacks "hook is missing"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 0 ]
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
}

@test "doctor doesn't blame an empty event that a later pre-push follows" {
	only_git
	git config --global hook.angerona.event ''
	git config --global --add hook.angerona.event pre-push
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "the pre-push hook is missing"
	lacks "clears pre-push"
}

@test "setup fails when an included file still clears the event" {
	only_git
	good_setup
	printf '[hook "angerona"]\n\tevent =\n' >"$BATS_TEST_TMPDIR/later.gitconfig"
	git config --global include.path "$BATS_TEST_TMPDIR/later.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 1 ]
	has "problem: hook.angerona.event is empty in $BATS_TEST_TMPDIR/later.gitconfig, which clears pre-push"
	: >"$BATS_TEST_TMPDIR/later.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 0 ]
}

@test "setup fails when a file switches the hook off" {
	only_git
	git config --global hook.angerona.enabled false
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 1 ]
	has "problem: hook.angerona.enabled is false in $GIT_CONFIG_GLOBAL"
}

# git runs nothing then, not even git --version, so any other line would be a
# guess.
@test "doctor shows only git's error for a global config git can't read" {
	only_git
	good_setup
	printf '[user\n' >>"$GIT_CONFIG_GLOBAL"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "problem: git can't read its own config, so it runs nothing: fatal: bad config line"
	has "in file $GIT_CONFIG_GLOBAL"
	[ "${#lines[@]}" -eq 1 ]
}

@test "setup shows git's error for a global config git can't read" {
	only_git
	printf '[user\n' >>"$GIT_CONFIG_GLOBAL"
	before=$(cat "$GIT_CONFIG_GLOBAL")
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" setup
	[ "$status" -eq 1 ]
	has "git can't read its own config, so it runs nothing: fatal: bad config line"
	lacks "skips config hooks"
	[ "$(cat "$GIT_CONFIG_GLOBAL")" = "$before" ]
}

@test "doctor flags a missing useConfigOnly" {
	only_git
	good_setup
	git config --global --unset user.useConfigOnly
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "fix: git config set --global user.useConfigOnly true"
}

@test "doctor flags a real global email" {
	only_git
	good_setup
	git config --global user.email me@real.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "+<user>@users.noreply.github.com"
}

@test "doctor flags a real global committer.email" {
	only_git
	good_setup
	git config --global committer.email me@real.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "problem: the committer.email me@real.example is a real address"
}

@test "doctor flags a signing key set as an email" {
	only_git
	good_setup
	git config --global user.signingkey me@real.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "user.signingkey"
}

@test "doctor flags a signing key email in an included file" {
	only_git
	good_setup
	git config --file "$BATS_TEST_TMPDIR/work.gitconfig" user.signingkey me@real.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "user.signingkey in $BATS_TEST_TMPDIR/work.gitconfig"
}

@test "doctor shows a config file under home as ~" {
	only_git
	good_setup
	git config --file "$HOME/keys.gitconfig" user.signingkey me@real.example
	git config --file "$HOME/keys.gitconfig" user.email me@keys.example
	git config --global include.path "$HOME/keys.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "user.signingkey in ~/keys.gitconfig"
	has "  me@keys.example (~/keys.gitconfig)"
}

@test "doctor shows a git under home as ~" {
	mkdir -p "$HOME/oldbin"
	printf '#!/bin/sh\necho "git version 2.39.5"\n' >"$HOME/oldbin/git"
	chmod +x "$HOME/oldbin/git"
	PATH=$HOME/oldbin:$PATH run "$AG" doctor
	has "~/oldbin/git (git version 2.39.5) skips config hooks"
}

@test "doctor shows the home folder itself as ~" {
	printf '#!/bin/sh\necho "git version 2.39.5"\n' >"$HOME/git"
	chmod +x "$HOME/git"
	PATH=$HOME:$PATH run "$AG" doctor
	has " before ~ on PATH"
}

# A git built with its own prefix, as Homebrew's is, reads a system file that
# is not /etc/gitconfig. The wrapper has its own folder: writing through
# only_git's symlink would overwrite the real git.
@test "the system config is the file git itself reads" {
	git config --file "$BATS_TEST_TMPDIR/sys.gitconfig" user.email me@system.example
	mkdir -p "$BATS_TEST_TMPDIR/sysbin"
	printf '#!/bin/sh\nGIT_CONFIG_SYSTEM=%s exec %s "$@"\n' "$BATS_TEST_TMPDIR/sys.gitconfig" "$(command -v git)" >"$BATS_TEST_TMPDIR/sysbin/git"
	chmod +x "$BATS_TEST_TMPDIR/sysbin/git"
	run env -u GIT_CONFIG_NOSYSTEM PATH="$BATS_TEST_TMPDIR/sysbin:$PATH" "$AG" doctor
	has "  me@system.example ($BATS_TEST_TMPDIR/sys.gitconfig)"
}

# git reads GIT_CONFIG_NOSYSTEM as a boolean, so 0 keeps the system file.
@test "GIT_CONFIG_NOSYSTEM=0 still reads the system config" {
	git config --file "$BATS_TEST_TMPDIR/sys.gitconfig" user.email me@system.example
	GIT_CONFIG_NOSYSTEM=0 GIT_CONFIG_SYSTEM=$BATS_TEST_TMPDIR/sys.gitconfig run "$AG" doctor
	has "  me@system.example ($BATS_TEST_TMPDIR/sys.gitconfig)"
}

@test "doctor passes an SSH key given in full" {
	only_git
	good_setup
	git config --global user.signingkey 'key::ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample jdoe@jdoes-laptop'
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	lacks "user.signingkey"
}

@test "doctor takes yes for useConfigOnly" {
	only_git
	good_setup
	git config --global user.useConfigOnly yes
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
}

@test "doctor flags a missing hook" {
	only_git
	good_setup
	git config --global --unset hook.angerona.command
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.command"
}

@test "doctor finds the hook in an included file" {
	only_git
	good_setup
	git config --global --remove-section hook.angerona
	GIT_CONFIG_GLOBAL=$BATS_TEST_TMPDIR/dots.gitconfig PATH=$BATS_TEST_TMPDIR/bin "$AG" setup >/dev/null
	git config --global include.path "$BATS_TEST_TMPDIR/dots.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	lacks "hook.angerona"
}

@test "doctor flags a hook set only for some repos, from one of them" {
	only_git
	good_setup
	git config --global --remove-section hook.angerona
	GIT_CONFIG_GLOBAL=$BATS_TEST_TMPDIR/dots.gitconfig PATH=$BATS_TEST_TMPDIR/bin "$AG" setup >/dev/null
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/r/.path" "$BATS_TEST_TMPDIR/dots.gitconfig"
	repo
	git config --unset hook.angerona.event
	git config --unset hook.angerona.command
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.command"
}

@test "doctor flags a real email in an included file" {
	only_git
	good_setup
	git config --global --unset user.email
	git config --file "$BATS_TEST_TMPDIR/identity.gitconfig" user.email me@real.example
	git config --global include.path "$BATS_TEST_TMPDIR/identity.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "me@real.example is a real address"
}

@test "doctor reads useConfigOnly as a push from any repo does" {
	only_git
	good_setup
	git config --global --unset user.useConfigOnly
	git config --file "$BATS_TEST_TMPDIR/r.gitconfig" user.useConfigOnly true
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/r/.path" "$BATS_TEST_TMPDIR/r.gitconfig"
	repo
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "user.useConfigOnly is not true"
}

@test "doctor reports where angerona is found" {
	only_git
	good_setup
	mkdir "$HOME/ag"
	ln -s "$AG" "$HOME/ag/angerona"
	PATH=$HOME/ag:$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	has "pushes from this shell find angerona at ~/ag/angerona"
}

@test "doctor notes angerona missing from PATH" {
	only_git
	git config --global user.useConfigOnly true
	PATH=$BATS_TEST_TMPDIR/bin "$AG" setup >/dev/null
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	has "angerona: note: angerona is not on your PATH, so the hook checks no push from this shell; fix: add the folder that holds angerona to your PATH"
}

@test "doctor notes a weak login" {
	only_git
	good_setup
	USER=dev PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "note: login dev is too common to match"
}

@test "doctor notes when no machine name is found" {
	only_git
	good_setup
	ANGERONA_TEST_HOSTS= PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "note: no machine name found, so it is not checked"
}

@test "the machine name is found without a hostname program" {
	unset ANGERONA_TEST_HOSTS
	only_git
	if PATH=$BATS_TEST_TMPDIR/bin "$AG" doctor | grep -q "note: host .* is too short or common"; then
		skip "this machine's name is too short or common to match"
	fi
	repo
	commit a.txt "x@$(uname -n | cut -d. -f1).local"
	# bin holds only git: no hostname, uname or scutil.
	PATH=$BATS_TEST_TMPDIR/bin run git push origin main
	[ "$status" -eq 1 ]
	has "a.txt:1  machine name"
}

@test "doctor with no identity says how to set one" {
	only_git
	good_setup
	git config --global --unset user.email
	mkdir -p "$BATS_TEST_TMPDIR/empty"
	HOME=$BATS_TEST_TMPDIR/empty PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "no global user.email"
}

@test "doctor suggests an includeIf that matches owner/repo remotes" {
	only_git
	good_setup
	git config --global --remove-section includeIf.gitdir:/nonexistent/
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has 'includeIf "hasconfig:remote.*.url:git@<host>:*/**"'
}

@test "the suggested includeIf pattern picks the email for an owner/repo remote" {
	git config --global "includeIf.hasconfig:remote.*.url:git@corp.example:*/**.path" "$BATS_TEST_TMPDIR/corp.gitconfig"
	git config --file "$BATS_TEST_TMPDIR/corp.gitconfig" user.email work@corp.example
	git init -q "$BATS_TEST_TMPDIR/h"
	git -C "$BATS_TEST_TMPDIR/h" remote add origin git@corp.example:team/app.git
	run git -C "$BATS_TEST_TMPDIR/h" config --get user.email
	[ "$output" = work@corp.example ]
}

@test "doctor marks the repo's own email in its list" {
	only_git
	good_setup
	repo
	git config user.email me@home.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "  me@home.example ($BATS_TEST_TMPDIR/work.gitconfig; this repo's own, never reported here)"
	lacks "  me@home.example (this repo's own"
}

@test "doctor lists the repo's own email set only in the repo" {
	only_git
	good_setup
	repo
	git config user.email me@other.example
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "  me@other.example (this repo's own, never reported here)"
	has "  me@home.example ($BATS_TEST_TMPDIR/work.gitconfig)"
}

@test "doctor does not list a noreply repo email" {
	only_git
	good_setup
	repo
	git config user.email 2+other@users.noreply.github.com
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	lacks "2+other@users.noreply.github.com"
}

@test "doctor marks no email outside a repo" {
	only_git
	good_setup
	cd "$BATS_TEST_TMPDIR"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	lacks "this repo's own"
}

@test "doctor ends with the scan reminder" {
	only_git
	good_setup
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "${lines[${#lines[@]}-1]}" = "angerona: repos already public are not rechecked; run angerona scan in each" ]
}

# The only email set is a noreply one, which is never personal.
@test "doctor says when it finds no email of yours" {
	only_git
	good_setup
	git config --global --remove-section includeIf.gitdir:/nonexistent/
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "angerona: no email of yours found to keep out of pushes (noreply ones never are)"
	lacks "emails kept out of pushes:"
}

@test "doctor flags a real email set only in the system config" {
	only_git
	good_setup
	git config --global --unset user.email
	git config --file "$BATS_TEST_TMPDIR/sys.gitconfig" user.email me@real.example
	GIT_CONFIG_NOSYSTEM=0 GIT_CONFIG_SYSTEM=$BATS_TEST_TMPDIR/sys.gitconfig PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "me@real.example is a real address"
}

# An address with bytes that are not UTF-8 is still one git commits with.
@test "doctor flags a real email that is not UTF-8" {
	only_git
	good_setup
	git config --global user.email "$(printf 'me\377@real.example')"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "@real.example is a real address"
}

@test "doctor flags the hook switched off" {
	only_git
	good_setup
	git config --global hook.angerona.enabled false
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.enabled is false in $BATS_TEST_TMPDIR/gitconfig, so git never runs the hook; fix: remove that line"
}

@test "doctor flags every pre-push hook switched off" {
	only_git
	good_setup
	git config --global hook.pre-push.enabled no
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.pre-push.enabled is no in"
}

# git reads an empty value and any zero as false.
@test "doctor reads the enabled keys as git does" {
	only_git
	good_setup
	printf '[hook "angerona"]\n\tenabled =\n[hook "pre-push"]\n\tenabled = 0x0\n[hook "other"]\n\tenabled\n' >"$BATS_TEST_TMPDIR/keys.gitconfig"
	git config --global --add include.path "$BATS_TEST_TMPDIR/keys.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.enabled is empty in"
	has "hook.pre-push.enabled is 0x0 in"
}

@test "doctor leaves a bare enabled key, which git refuses, to git" {
	only_git
	good_setup
	printf '[hook "angerona"]\n\tenabled\n' >"$BATS_TEST_TMPDIR/on.gitconfig"
	git config --global --add include.path "$BATS_TEST_TMPDIR/on.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
}

# A bare user.email line has no address in it.
@test "a bare user.email is no email of yours" {
	only_git
	good_setup
	printf '[user]\n\temail\n' >"$BATS_TEST_TMPDIR/bare.gitconfig"
	git config --global "includeIf.gitdir:/elsewhere/.path" "$BATS_TEST_TMPDIR/bare.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	lacks "  true ("
}

# An includeIf for some repos may replace setup's line there: whether a
# later line overrides it, only those repos tell, so it is a note.
@test "doctor notes a different hook command in an includeIf file" {
	only_git
	good_setup
	git config --file "$BATS_TEST_TMPDIR/old.gitconfig" hook.angerona.command 'angerona check-push'
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/elsewhere/.path" "$BATS_TEST_TMPDIR/old.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	has "note: hook.angerona.command in $BATS_TEST_TMPDIR/old.gitconfig, which an includeIf applies to some repos only, is not the line angerona setup writes: pushes from those repos may go unchecked unless a later line overrides it"
	lacks "missing"
}

# git keeps the last value it reads, and setup writes its line after the
# include, so the old line is never used.
@test "doctor passes a hook command that setup's later line overrides" {
	only_git
	git config --file "$BATS_TEST_TMPDIR/old.gitconfig" hook.angerona.command 'angerona check-push'
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/elsewhere/.path" "$BATS_TEST_TMPDIR/old.gitconfig"
	good_setup
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
}

# Outside the includeIf's folder, git uses the older line.
@test "doctor flags the command git uses when setup's line is only in an includeIf" {
	only_git
	good_setup
	git config --global hook.angerona.command 'angerona check-push'
	git config --file "$BATS_TEST_TMPDIR/work.inc" hook.angerona.command "$HOOK"
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/work/.path" "$BATS_TEST_TMPDIR/work.inc"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "problem: hook.angerona.command in $BATS_TEST_TMPDIR/gitconfig is not the line angerona setup writes"
}

# git reads a file included twice twice, and its second read comes last.
@test "doctor reads a file included twice as git does" {
	only_git
	git config --file "$BATS_TEST_TMPDIR/later.gitconfig" hook.angerona.command true
	git config --global include.path "$BATS_TEST_TMPDIR/later.gitconfig"
	good_setup
	# A new section: git config --add would add to the first [include].
	printf '[include]\n\tpath = %s\n' "$BATS_TEST_TMPDIR/later.gitconfig" >>"$BATS_TEST_TMPDIR/gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "problem: hook.angerona.command in $BATS_TEST_TMPDIR/later.gitconfig is not the line angerona setup writes, so a push may go unchecked; fix: remove it there, then angerona setup"
}

# hook.<name>.event takes several values; pre-push stays among them.
@test "doctor keeps pre-push among several hook events" {
	only_git
	good_setup
	git config --global --add hook.angerona.event pre-commit
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 0 ]
	lacks "missing"
}

# In the repos an includeIf applies to, git reads the file a second time,
# after setup's line.
@test "doctor notes a file included both plainly and through an includeIf" {
	only_git
	git config --file "$BATS_TEST_TMPDIR/x.inc" hook.angerona.command true
	git config --global include.path "$BATS_TEST_TMPDIR/x.inc"
	good_setup
	printf '[includeIf "gitdir:%s/w/"]\n\tpath = %s\n' "$BATS_TEST_TMPDIR" "$BATS_TEST_TMPDIR/x.inc" >>"$BATS_TEST_TMPDIR/gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "note: hook.angerona.command in $BATS_TEST_TMPDIR/x.inc, which an includeIf applies to some repos only"
}

# An empty event clears the events read before it.
@test "doctor notes an includeIf file that clears the hook's events" {
	only_git
	good_setup
	printf '[hook "angerona"]\n\tevent =\n' >"$BATS_TEST_TMPDIR/e.inc"
	git config --global "includeIf.gitdir:$BATS_TEST_TMPDIR/w/.path" "$BATS_TEST_TMPDIR/e.inc"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "note: hook.angerona.event in $BATS_TEST_TMPDIR/e.inc, which an includeIf applies to some repos only, clears pre-push: git skips the hook in those repos unless a later line adds it back"
}

# git skips a value it can't read as a boolean and keeps the one before.
@test "doctor flags a false enabled value before one git can't read" {
	only_git
	good_setup
	printf '[hook "angerona"]\n\tenabled = false\n\tenabled = maybe\n' >"$BATS_TEST_TMPDIR/x.inc"
	git config --global --add include.path "$BATS_TEST_TMPDIR/x.inc"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "problem: hook.angerona.enabled is false in $BATS_TEST_TMPDIR/x.inc"
}

# git lowercases the subsection of a [hook.Angerona] header.
@test "doctor reads a legacy hook section header" {
	only_git
	good_setup
	printf '[hook.Angerona]\n\tenabled = false\n' >"$BATS_TEST_TMPDIR/x.inc"
	git config --global --add include.path "$BATS_TEST_TMPDIR/x.inc"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	has "problem: hook.angerona.enabled is false in $BATS_TEST_TMPDIR/x.inc"
}

# One file under two spellings is one file.
@test "doctor names a file reached under two paths once" {
	only_git
	good_setup
	mkdir -p "$BATS_TEST_TMPDIR/sub"
	printf '[hook "angerona"]\n\tenabled = false\n' >"$BATS_TEST_TMPDIR/x.inc"
	git config --global --add include.path "$BATS_TEST_TMPDIR/x.inc"
	git config --global --add include.path "$BATS_TEST_TMPDIR/sub/../x.inc"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$(grep -c 'enabled is false' <<<"$output")" -eq 1 ]
}

# A push reads the XDG file and ~/.gitconfig both.
@test "doctor finds the hook in the XDG config next to ~/.gitconfig" {
	only_git
	good_setup
	mkdir -p "$XDG_CONFIG_HOME/git" "$HOME"
	mv "$BATS_TEST_TMPDIR/gitconfig" "$XDG_CONFIG_HOME/git/config"
	git config --file "$HOME/.gitconfig" core.editor vi
	unset GIT_CONFIG_GLOBAL
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	lacks "missing"
}

@test "doctor names an empty hook command once, not as missing" {
	only_git
	good_setup
	git config --file "$BATS_TEST_TMPDIR/later.gitconfig" hook.angerona.command ''
	git config --global --add include.path "$BATS_TEST_TMPDIR/later.gitconfig"
	PATH=$BATS_TEST_TMPDIR/bin run "$AG" doctor
	[ "$status" -eq 1 ]
	has "hook.angerona.command in $BATS_TEST_TMPDIR/later.gitconfig is not the line angerona setup writes"
	lacks "missing"
}

@test "scan merges an address in any letter case" {
	repo
	printf 'one\n' >a.txt
	git add a.txt
	GIT_AUTHOR_EMAIL=me@home.example git commit -qm one
	printf 'two\n' >b.txt
	git add b.txt
	GIT_AUTHOR_EMAIL=Me@Home.example git commit -qm two
	run "$AG" scan
	has "email me@home.example: author in 2 commits"
	lacks "Me@Home.example"
}

# The hook runs from each repo's top, where a relative PATH entry finds
# angerona only by chance.
@test "doctor counts only an absolute PATH entry for angerona" {
	only_git
	good_setup
	cd "$BATS_TEST_TMPDIR"
	PATH=bin run "$AG" doctor
	has "angerona is not on your PATH"
	lacks "pushes from this shell find angerona at"
}
