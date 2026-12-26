use crate::{
    check::{Finding, IN_REF, blob_findings, commit_findings, item_findings, tag_findings},
    details::tilde,
    matcher::{Kind as HitKind, Matcher},
    push::{made_at, parents, read},
    repo,
    text::{blob_item, name_item},
    verdict::Verdict,
};
use gix::{ObjectId, objs::Kind};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashSet},
    error::Error,
    iter::once,
    time::{Duration, Instant},
};

const FILTER: &str = "fix history with git filter-repo (keep its mailmap file outside the repo)";
const PUSHED: &str = "already pushed: fix it in a new commit; a rewrite needs a force push, and everyone who has the old commits must re-clone or rebase onto the new ones, never merge them back";
const IN_CURRENT: &str = "edit the file and commit";
// A remote has the branch: rename it there, pushing the remote's own branch
// to the new name and deleting the old one, so none of its commits is lost.
const PUSHED_REF: &str = "a remote has this name: fetch, then rename it there: git push <remote> <remote>/<name>:refs/heads/<new> :refs/heads/<name>";
// Offline, scan can't tell which tags a remote has, so one hint covers both.
const SCAN_TAG: &str = "re-create the tag (git tag -d <name> && git tag -a <name> <commit>); if a remote has it, make a new tag instead: a plain git fetch never moves a tag a clone has";
const SHALLOW: &str = "angerona: this clone is shallow; run git fetch --unshallow (or a full \
                       clone) first, or the report misses old commits";
// A commit counts as pushed only when a remote-tracking ref reaches it, so
// a stale clone gets rewrite advice for what a remote already has.
const FETCH: &str = "angerona: scan counts a commit as pushed only when a remote-tracking branch \
                     of this clone reaches it; run git fetch --all first if a remote may have \
                     more";
// --all works on git 2.54 too; only the hook's ranged backfill needs 2.55.
const PARTIAL: &str = "angerona: this clone is partial, and scan never downloads what it lacks; \
                       run git backfill --no-sparse --all first";

// A ref's name, and the id it names or None when it names another ref.
type Ref = (String, Option<ObjectId>);

// The refs a worktree sees, its own and the shared ones, and its HEAD's
// commit, None when unborn. HEAD is no ref: a detached one reaches commits no
// branch does.
fn refs_and_head(tree: &gix::Repository) -> Result<(Vec<Ref>, Option<ObjectId>), Box<dyn Error>> {
    let mut refs = Vec::new();
    for r in tree.references()?.all()? {
        let r = r?;
        refs.push((
            r.name().as_bstr().to_string(),
            r.target().try_id().map(|id| id.to_owned()),
        ));
    }
    let head = if tree.head()?.is_unborn() {
        None
    } else {
        Some(tree.head_id()?.detach())
    };
    Ok((refs, head))
}

// Every ref name, and each blob or tree a ref names itself; then every commit
// and tag reachable from any ref, each once, newest first, as unpublished, but
// a commit a remote already has gets the hint for that; then each file of
// HEAD, whole.
fn findings(
    repo: &gix::Repository,
    m: &Matcher,
    shallow: &HashSet<ObjectId>,
) -> Result<(Vec<Finding>, Vec<Finding>), Box<dyn Error>> {
    let hash = repo.object_hash();
    let mut history = Vec::new();
    let mut current = Vec::new();
    // Each object to read, and whether a remote-tracking ref reaches it.
    let mut stack = Vec::new();
    let mut tracked = Vec::new();
    // A set, since every worktree lists the refs they share. gix leaves a
    // worktree with no gitdir file out of its list, and this can be one.
    let mut refs = BTreeSet::new();
    let mut heads = Vec::new();
    for tree in once(Ok(repo.clone())).chain(repo.worktrees_including_main()?) {
        let tree = tree?;
        repo::no_symlinked_refs(&tree)?;
        let (own, head) = refs_and_head(&tree)
            .map_err(|e| format!("{}: {e}", tilde(&tree.git_dir().to_string_lossy())))?;
        refs.extend(own);
        heads.extend(head.map(|id| (id, false)));
    }
    // A branch name a remote-tracking ref has is one a remote has; a pushed
    // branch gets one line, its local name's when it has one. A remote name
    // may hold a slash, so the longest one that fits is the remote.
    let mut remotes: Vec<String> = repo::remote_names(repo).into_iter().collect();
    remotes.sort_by_key(|r| Reverse(r.len()));
    let remote_branch = |name: &str| {
        let rest = name.strip_prefix("refs/remotes/")?;
        remotes
            .iter()
            .find_map(|r| rest.strip_prefix(r.as_str())?.strip_prefix('/'))
            .map(str::to_string)
    };
    let remote_branches: HashSet<String> =
        refs.iter().filter_map(|(n, _)| remote_branch(n)).collect();
    let local: HashSet<&str> = refs
        .iter()
        .filter_map(|(n, _)| n.strip_prefix("refs/heads/"))
        .collect();
    for (name, target) in &refs {
        let branch = remote_branch(name);
        let hint = match (name.strip_prefix("refs/heads/"), &branch) {
            (Some(b), _) if remote_branches.contains(b) => Some(PUSHED_REF),
            (_, Some(b)) if local.contains(b.as_str()) => None,
            (_, Some(_)) => Some(PUSHED_REF),
            _ => Some(IN_REF),
        };
        if let Some(hint) = hint {
            // A remote-tracking name is checked as the branch name it holds.
            let checked = branch.map_or_else(|| name.clone(), |b| format!("refs/heads/{b}"));
            for h in m.find_ref(&checked) {
                history.push(Finding::new(format!("ref {name}"), &h, hint));
            }
        }
        if let Some(id) = target {
            if name.starts_with("refs/remotes/") {
                tracked.push((*id, true));
            } else {
                stack.push((*id, false));
            }
        }
    }
    stack.extend(heads);
    // On top, so all they reach is walked first: a commit a remote already
    // has is first met, and marked, from there.
    stack.extend(tracked);
    let named: HashSet<ObjectId> = refs.iter().filter_map(|(_, id)| *id).collect();
    // Each commit's and tag's findings, with the date git log sorts by.
    let mut dated = Vec::new();
    let mut seen = HashSet::new();
    let mut commits = 0;
    let mut last = Instant::now();
    while let Some((id, pushed)) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let o = read(repo, id)?;
        match o.kind {
            Kind::Commit => {
                let mut found = commit_findings(repo, id, true, m)?;
                if pushed {
                    found.iter_mut().for_each(|f| {
                        f.hint = PUSHED;
                        f.at += " (pushed)";
                    });
                }
                dated.push((made_at(o.kind, &o.data, hash), found));
                stack.extend(
                    parents(id, &o.data, shallow, hash)
                        .into_iter()
                        .map(|p| (p, pushed)),
                );
                commits += 1;
                if last.elapsed() >= Duration::from_secs(2) {
                    eprintln!("angerona: scanned {commits} commits...");
                    last = Instant::now();
                }
            }
            Kind::Tag => {
                let mut found = tag_findings(repo, id, true, m)?;
                // Whatever a tag holds is fixed by re-creating the tag.
                found.iter_mut().for_each(|f| f.hint = SCAN_TAG);
                dated.push((made_at(o.kind, &o.data, hash), found));
                stack.push((
                    gix::objs::TagRefIter::from_bytes(&o.data, hash).target_id()?,
                    pushed,
                ));
            }
            // One that only a tag object names is read with that tag.
            Kind::Blob | Kind::Tree => {
                if named.contains(&id) {
                    let mut found = blob_findings(repo, id, m)?;
                    found.iter_mut().for_each(|f| f.hint = SCAN_TAG);
                    history.extend(found);
                }
            }
        }
    }
    // Newest first, as git log lists them; equal dates keep the walk's order.
    dated.sort_by_key(|(at, _)| Reverse(*at));
    history.extend(dated.into_iter().flat_map(|(_, found)| found));
    if !repo.head()?.is_unborn() {
        for e in repo
            .head_commit()?
            .tree()?
            .traverse()
            .breadthfirst
            .files()?
        {
            if e.mode.is_blob_or_symlink() {
                let path = e.filepath.to_string();
                let data = read(repo, e.oid)?.data;
                current.extend(item_findings(
                    m,
                    "current",
                    &blob_item(&path, &data),
                    IN_CURRENT,
                ));
                current.extend(item_findings(
                    m,
                    "current",
                    &name_item("file", path),
                    IN_CURRENT,
                ));
            }
        }
    }
    Ok((history, current))
}

// One address, in any letter case, as the commit and tag identities name it:
// per field, how many commits or tags, and the newest (first) and oldest
// (last) object, as scan lists them.
struct Group {
    email: String,
    mine: bool,
    // Per field and object kind: how many, and how many of them are pushed.
    fields: Vec<(String, Kind, usize, usize)>,
    // Each (field, object) counted, so two hits in one field count once.
    counted: HashSet<(String, String)>,
    first: String,
    last: String,
    hints: Vec<&'static str>,
}

// Folds the identity emails into one group per address, yours first, then by
// count, highest first. The rest stay as lines.
fn group(all: Vec<Finding>, v: &Verdict) -> (Vec<Finding>, Vec<Group>) {
    let mut plain = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for f in all {
        let Some(email) = f.address.clone().filter(|_| f.kind == HitKind::Email) else {
            plain.push(f);
            continue;
        };
        // One line per address in any letter case, as the matcher reads it.
        let email = email.to_lowercase();
        let mine = v.yours(&email);
        let Some((kind, hash, field)) = f.ident else {
            plain.push(f);
            continue;
        };
        let i = match groups.iter().position(|g| g.email == email) {
            Some(i) => i,
            None => {
                groups.push(Group {
                    email,
                    mine,
                    fields: Vec::new(),
                    counted: HashSet::new(),
                    first: hash.clone(),
                    last: String::new(),
                    hints: Vec::new(),
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[i];
        let pushed = usize::from(f.hint == PUSHED);
        let new = usize::from(g.counted.insert((field.clone(), hash.clone())));
        match g
            .fields
            .iter_mut()
            .find(|(n, k, _, _)| *n == field && *k == kind)
        {
            Some(entry) => {
                entry.2 += new;
                entry.3 += new * pushed;
            }
            None => g.fields.push((field, kind, new, new * pushed)),
        }
        g.last = hash;
        // A mixed group keeps both fixes: a rewrite for what no remote has,
        // a new commit for what one does.
        if !g.hints.contains(&f.hint) {
            g.hints.push(f.hint);
        }
    }
    groups.sort_by_key(|g| {
        (
            !g.mine,
            std::cmp::Reverse(g.fields.iter().map(|f| f.2).sum::<usize>()),
        )
    });
    (plain, groups)
}

// The lines: each non-email finding, then each address on one line, then
// each fix once, and filter-repo last when some history no remote has needs a
// rewrite.
fn render_scan(plain: &[Finding], groups: &[Group]) -> String {
    let mut out = String::new();
    let mut hints = Vec::new();
    for f in plain {
        out += &format!("{}  {}\n", f.at, f.what);
        if !hints.contains(&f.hint) {
            hints.push(f.hint);
        }
    }
    for g in groups {
        let parts: Vec<String> = g
            .fields
            .iter()
            .map(|(field, kind, n, pushed)| {
                let s = if *n == 1 { "" } else { "s" };
                let p = if *pushed > 0 {
                    format!(" ({pushed} pushed)")
                } else {
                    String::new()
                };
                format!("{field} in {n} {kind}{s}{p}")
            })
            .collect();
        out += &format!(
            "email {}: {} (first {}, last {})\n",
            g.email,
            parts.join(", "),
            g.first,
            g.last
        );
        for h in &g.hints {
            if !hints.contains(h) {
                hints.push(h);
            }
        }
    }
    if hints
        .iter()
        .any(|h| ![PUSHED, PUSHED_REF, IN_REF, IN_CURRENT, SCAN_TAG].contains(h))
    {
        hints.push(FILTER);
    }
    for hint in hints {
        out += &format!("fix: {hint}\n");
    }
    out
}

// angerona scan: everything in the repo that names you, with nothing changed,
// as far as the verdict keeps it. Any error reading the repo fails the scan,
// never a clean result.
pub fn run(repo: &gix::Repository, m: &Matcher, v: &Verdict) -> i32 {
    let shallow: HashSet<ObjectId> = match repo.shallow_commits() {
        Ok(ids) => ids.map(|v| v.iter().copied().collect()).unwrap_or_default(),
        Err(e) => {
            eprintln!("angerona: {e}");
            return 1;
        }
    };
    if !shallow.is_empty() {
        println!("{SHALLOW}");
    }
    if repo::partial(repo) {
        println!("{PARTIAL}");
    }
    match findings(repo, m, &shallow) {
        Ok((history, current)) => {
            let all: Vec<Finding> = history
                .into_iter()
                .chain(current)
                .filter(|f| v.keeps(f))
                .collect();
            let (plain, groups) = group(all, v);
            if plain.is_empty() && groups.is_empty() {
                return 0;
            }
            let out = render_scan(&plain, &groups);
            if out.contains(FILTER) && !repo::remote_names(repo).is_empty() {
                println!("{FETCH}");
            }
            print!("{out}");
            1
        }
        Err(e) => {
            eprintln!("angerona: {e}");
            1
        }
    }
}
