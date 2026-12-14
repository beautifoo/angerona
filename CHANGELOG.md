# Changelog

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
