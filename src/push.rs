use crate::{
    details::{tilde, tilde_within},
    identity::TAG_SIGNATURES,
    public::{self, Visibility, without_credentials},
};
use gix::{
    ObjectId,
    objs::{CommitRefIter, Kind, TagRefIter},
    progress::Discard,
    protocol::handshake::Ref,
    remote::{Direction, fetch::Tags, ref_map},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    error::Error,
};

pub struct RefLine {
    pub sha: String,
    pub remote_ref: String,
    pub new: bool,
}

// A pre-push line, "<local ref> <sha> <remote ref> <remote sha>", where only
// the local ref, as the user typed it, can hold a space: so it is read from
// the right, and the local ref, which never leaves, is not kept. A deletion,
// whose sha is all zeros, publishes nothing and gives None. (Its local ref
// reads "(delete)", but a ref can have that name.) A line too short to hold a
// sha gives an empty one, which the walk refuses. The remote's sha is all
// zeros when it lacks the ref: only then is the remote ref `new`.
pub fn parse_ref_line(line: &str) -> Option<RefLine> {
    let mut fields = line.rsplitn(4, ' ');
    let new = fields.next().unwrap_or("").chars().all(|c| c == '0');
    let remote_ref = fields.next().unwrap_or("").to_string();
    let sha = fields.next().unwrap_or("").to_string();
    if !sha.is_empty() && sha.chars().all(|c| c == '0') {
        return None;
    }
    Some(RefLine {
        sha,
        remote_ref,
        new,
    })
}

// A commit as stored, less its signature's base64 lines, which can spell a
// short term by chance: those of a gpgsig header, and those of the signature
// of a tag a mergetag header holds, before the blank line that ends the
// headers. The signature's other lines, such as a Comment: one, stay, and so
// does a block the merged tag's message quotes, which is no signature.
pub fn strip_signature(commit: &[u8]) -> Vec<u8> {
    let lines: Vec<&[u8]> = commit.split_inclusive(|&b| b == b'\n').collect();
    // git takes a merged tag's last line that starts a signature as its start,
    // so a signature the tag's message quotes stays as text.
    let mut starts = HashSet::new();
    let mut last = None;
    let mut in_headers = true;
    let mut in_mergetag = false;
    for (i, line) in lines.iter().enumerate() {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        if text.is_empty() {
            in_headers = false;
        }
        if !text.starts_with(b" ") {
            starts.extend(last.take());
            in_mergetag = in_headers && text.starts_with(b"mergetag ");
        } else if in_mergetag && TAG_SIGNATURES.iter().any(|s| text[1..].starts_with(s)) {
            last = Some(i);
        }
    }
    starts.extend(last);

    let mut out = Vec::new();
    let mut in_headers = true;
    let mut in_signature = false;
    let mut in_mergetag = false;
    for (i, line) in lines.iter().enumerate() {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        if text.is_empty() {
            in_headers = false;
        }
        if in_headers && (text.starts_with(b"gpgsig ") || text.starts_with(b"gpgsig-sha256 ")) {
            in_signature = true;
            continue;
        }
        // A header goes on over the lines that start with a space.
        if !text.starts_with(b" ") {
            in_signature = false;
            in_mergetag = in_headers && text.starts_with(b"mergetag ");
        } else if starts.contains(&i) {
            in_signature = true;
        } else if in_mergetag && text[1..].starts_with(b"-----END ") {
            in_signature = false;
        }
        if in_signature
            && text[1..]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b))
        {
            continue;
        }
        out.extend_from_slice(line);
    }
    out
}

// Whether gix reads the URL as git does. It doesn't percent-decode a file://
// path, so it would list another repo (a git:// path with a % is left unasked
// too, which only means more is scanned), and it can't run a remote helper,
// which a "<helper>::" prefix names.
pub fn may_ask(url: &str) -> bool {
    let encoded = (url.starts_with("file://") || url.starts_with("git://")) && url.contains('%');
    let helper = url.find("::").is_some_and(|i| !url[..i].contains('/'));
    !encoded && !helper
}

// Where a push goes: whether it is public, and what it already holds.
pub struct Remote {
    pub public: bool,
    pub held: Vec<ObjectId>,
}

// A remote as angerona shows it: without its user and password, and with the
// home folder as ~ where a path starts with it. git ignores the host of a
// file:// URL, so its path starts at the slash.
pub fn shown_remote(url: &str) -> String {
    let shown = without_credentials(url);
    match shown.strip_prefix("file://") {
        Some(rest) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            format!("file://{host}{}", tilde(path))
        }
        None => tilde_within(&shown),
    }
}

// A URL that can't be probed is asked about; a failure to ask, or to probe,
// is checked as public. A private one is still checked for the home path,
// login and machine name, which mean nothing off this machine; emails only
// when public.
pub fn resolve(
    repo: &gix::Repository,
    remote: &str,
    url: &str,
    ask: impl FnOnce(&str) -> bool,
) -> Remote {
    let (public, advert) = match public::probe(url) {
        Visibility::Private => (false, None),
        Visibility::Public(ids) if !ids.is_empty() => (true, Some(ids)),
        Visibility::Unprobeable => (ask(url), None),
        _ => (true, None),
    };
    let held = held(repo, remote, url, public, advert);
    Remote { public, held }
}

// The objects the remote holds, and this repo has: the ids the public check
// was given; else, for a public push, the remote's refs, listed over the push
// transport at the URL git gives, which git has already rewritten, so it
// isn't rewritten again; else its remote-tracking refs, which can be stale.
// A private push never connects: it could ask for a password or hang. If all
// of them fail, nothing is held, and each pushed ref's whole history is
// scanned.
fn held(
    repo: &gix::Repository,
    remote: &str,
    url: &str,
    public: bool,
    advert: Option<Vec<ObjectId>>,
) -> Vec<ObjectId> {
    let ids = advert
        .or_else(|| public.then(|| listed(repo, remote, url)).flatten())
        .or_else(|| tracking(repo, remote));
    let Some(ids) = ids else {
        let why = if public {
            "can't ask"
        } else {
            "not asking private"
        };
        let shown = shown_remote(url);
        eprintln!("angerona: note: {why} {shown} what it holds, scanning the whole history");
        return Vec::new();
    };
    let mut held = Vec::new();
    for id in ids {
        if repo.has_object(id) {
            held.push(id);
        }
    }
    held
}

// The remote's refs over the push transport. A tag's ref names the tag and
// the commit it peels to, as ls-remote does.
fn listed(repo: &gix::Repository, remote: &str, url: &str) -> Option<Vec<ObjectId>> {
    // remote.<name>.vcs names a remote helper too.
    let vcs = repo
        .config_snapshot()
        .string(&format!("remote.{remote}.vcs"))
        .is_some();
    if !may_ask(url) || vcs {
        return None;
    }
    let mut ids = Vec::new();
    for r in &list_refs(repo, url)? {
        let (_, points_to, peeled) = r.unpack();
        for id in [points_to, peeled].into_iter().flatten() {
            ids.push(id.to_owned());
        }
    }
    Some(ids)
}

// The ids of refs/remotes/<remote>/*; none is nothing to go by.
fn tracking(repo: &gix::Repository, remote: &str) -> Option<Vec<ObjectId>> {
    let ids = ref_ids(repo, &format!("refs/remotes/{remote}/")).ok()?;
    (!ids.is_empty()).then_some(ids)
}

// The ids of the refs under prefix that name an object, not another ref.
fn ref_ids(repo: &gix::Repository, prefix: &str) -> Result<Vec<ObjectId>, Box<dyn Error>> {
    let mut ids = Vec::new();
    for r in repo.references()?.prefixed(prefix)? {
        ids.extend(r?.try_id().map(|id| id.detach()));
    }
    Ok(ids)
}

fn list_refs(repo: &gix::Repository, url: &str) -> Option<Vec<Ref>> {
    let r = repo.remote_at_without_url_rewrite(url).ok()?;
    let options = ref_map::Options {
        prefix_from_spec_as_filter_on_remote: false,
        ..Default::default()
    };
    let (map, _) = r
        .with_fetch_tags(Tags::None)
        .connect(Direction::Fetch)
        .ok()?
        .ref_map(Discard, options)
        .ok()?;
    Some(map.remote_refs)
}

pub fn read(repo: &gix::Repository, id: ObjectId) -> gix::Result<gix::ObjectDetached> {
    Ok(repo.find_object(id)?.detach())
}

// Git takes the commits in .git/shallow to have no parents.
pub fn parents(
    id: ObjectId,
    commit: &[u8],
    shallow: &HashSet<ObjectId>,
    hash: gix::hash::Kind,
) -> Vec<ObjectId> {
    if shallow.contains(&id) {
        return Vec::new();
    }
    CommitRefIter::from_bytes(commit, hash)
        .parent_ids()
        .collect()
}

// When a commit or tag was made, the date git log sorts by: the committer's
// or the tagger's, in seconds; 0 when it can't be read, as git takes it.
pub fn made_at(kind: Kind, data: &[u8], hash: gix::hash::Kind) -> i64 {
    let who = match kind {
        Kind::Commit => CommitRefIter::from_bytes(data, hash).committer().ok(),
        Kind::Tag => TagRefIter::from_bytes(data, hash).tagger().ok().flatten(),
        _ => None,
    };
    who.and_then(|s| s.time().ok()).map_or(0, |t| t.seconds)
}

// What a push sends. `bool` says a commit is unpublished: no remote-tracking
// ref of any remote reaches it; for a tag, the object a chain of tags ends at,
// so a tree or blob counts as unpublished. `blobs` are the blobs and trees a
// pushed ref names itself; a tag's own target is read with the tag.
pub struct Outgoing {
    pub commits: Vec<(ObjectId, bool)>,
    pub tags: Vec<(ObjectId, bool)>,
    pub blobs: Vec<ObjectId>,
}

// The first object that is not a tag, down a chain of tags. A bad tag is an
// error, where gix's peel_tags_to_end panics.
fn peeled(repo: &gix::Repository, mut id: ObjectId) -> Result<ObjectId, Box<dyn Error>> {
    loop {
        let o = read(repo, id)?;
        if !matches!(o.kind, Kind::Tag) {
            return Ok(id);
        }
        id = TagRefIter::from_bytes(&o.data, repo.object_hash()).target_id()?;
    }
}

// The commits reachable from the pushed shas and not from what the remote
// holds, as `git rev-list <tips> ^<held>` lists them, and every tag object on
// the way, even one whose commit the remote holds. gix ignores grafts, so a
// repo with them must be refused before this.
pub fn outgoing(
    repo: &gix::Repository,
    refs: &[RefLine],
    held: &[ObjectId],
) -> Result<Outgoing, Box<dyn Error>> {
    let hash = repo.object_hash();
    let shallow: HashSet<ObjectId> = repo
        .shallow_commits()?
        .map(|ids| ids.iter().copied().collect())
        .unwrap_or_default();
    let (remote, published) = reach(repo, held, &ref_ids(repo, "refs/remotes/")?, &shallow);

    let mut out = Outgoing {
        commits: Vec::new(),
        tags: Vec::new(),
        blobs: Vec::new(),
    };
    // Each commit with the date git log sorts by.
    let mut commits = Vec::new();
    // Each object to read, and whether a pushed ref names it itself.
    let mut stack = Vec::new();
    for r in refs {
        stack.push((ObjectId::from_hex(r.sha.as_bytes())?, true));
    }
    let mut seen = HashSet::new();
    while let Some((id, named)) = stack.pop() {
        if remote.contains(&id) || !seen.insert(id) {
            continue;
        }
        let o = read(repo, id)?;
        match o.kind {
            Kind::Tag => {
                let target = TagRefIter::from_bytes(&o.data, hash).target_id()?;
                out.tags
                    .push((id, !published.contains(&peeled(repo, target)?)));
                stack.push((target, false));
            }
            Kind::Commit => {
                let unpublished = !published.contains(&id);
                commits.push((made_at(o.kind, &o.data, hash), id, unpublished));
                for p in parents(id, &o.data, &shallow, hash) {
                    stack.push((p, false));
                }
            }
            Kind::Blob | Kind::Tree => {
                if named {
                    out.blobs.push(id);
                }
            }
        }
    }
    // Newest first, as git log lists them; equal dates keep the walk's order.
    commits.sort_by_key(|&(at, _, _)| Reverse(at));
    out.commits = commits
        .into_iter()
        .map(|(_, id, unpublished)| (id, unpublished))
        .collect();
    Ok(out)
}

const HELD: u8 = 1;
const TRACKED: u8 = 2;

// Every commit the held ids reach, and every commit the remote-tracking ids
// reach, that this repo has, in one walk: each commit carries a mark per set
// that reaches it, and is read again only to add a mark. Starts in both sets
// are walked first, so the history they share is read once. What can't be
// read is left out, as git does, which scans more, never less.
// ponytail: walks the remote's whole history; a date-ordered walk that stops
// once only held commits remain, as git's does, if that proves slow.
fn reach(
    repo: &gix::Repository,
    held: &[ObjectId],
    tracked: &[ObjectId],
    shallow: &HashSet<ObjectId>,
) -> (HashSet<ObjectId>, HashSet<ObjectId>) {
    let hash = repo.object_hash();
    let mut starts: HashMap<ObjectId, u8> = HashMap::new();
    held.iter()
        .for_each(|&id| *starts.entry(id).or_default() |= HELD);
    tracked
        .iter()
        .for_each(|&id| *starts.entry(id).or_default() |= TRACKED);
    let mut stack: Vec<(ObjectId, u8)> = starts.into_iter().collect();
    stack.sort_by_key(|&(_, mark)| mark == HELD | TRACKED);
    let mut marks: HashMap<ObjectId, u8> = HashMap::new();
    while let Some((id, mark)) = stack.pop() {
        let had = marks.get(&id).copied().unwrap_or(0);
        if had | mark == had {
            continue;
        }
        let Ok(o) = read(repo, id) else { continue };
        match o.kind {
            Kind::Tag => {
                if let Ok(target) = TagRefIter::from_bytes(&o.data, hash).target_id() {
                    stack.push((target, mark));
                }
            }
            Kind::Commit => {
                let mark = had | mark;
                marks.insert(id, mark);
                stack.extend(
                    parents(id, &o.data, shallow, hash)
                        .into_iter()
                        .map(|p| (p, mark)),
                );
            }
            _ => {}
        }
    }
    let marked = |set: u8| {
        marks
            .iter()
            .filter(|&(_, &mark)| mark & set != 0)
            .map(|(&id, _)| id)
            .collect()
    };
    (marked(HELD), marked(TRACKED))
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: &str = "0000000000000000000000000000000000000000";

    #[test]
    fn reads_ref_lines_from_the_right() {
        let r = parse_ref_line(&format!("refs/heads/a b 1234567 refs/heads/x {Z}")).unwrap();
        assert_eq!(
            (r.sha.as_str(), r.remote_ref.as_str(), r.new),
            ("1234567", "refs/heads/x", true)
        );
        assert!(
            !parse_ref_line("a 1234567 refs/heads/x 89abcde")
                .unwrap()
                .new
        );
        assert!(parse_ref_line(&format!("(delete) {Z} refs/heads/x 1234567")).is_none());
    }

    #[test]
    fn does_not_ask_urls_gix_would_misread() {
        assert!(!may_ask("file:///srv/p%20q.git"));
        assert!(!may_ask("git://host/p%41.git"));
        assert!(!may_ask("codecommit::us-east-1://repo"));
        assert!(may_ask("https://github.com/o/r.git"));
        assert!(may_ask("git@github.com:o/r.git"));
        assert!(may_ask("/srv/plain.git"));
    }

    const TREE: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn made_at_reads_the_committer_date() {
        let c = format!(
            "tree {TREE}\nauthor A <a@x.example> 5 +0000\ncommitter C <c@x.example> 7 +0100\n\nm\n"
        );
        assert_eq!(
            made_at(Kind::Commit, c.as_bytes(), gix::hash::Kind::Sha1),
            7
        );
    }

    #[test]
    fn made_at_reads_the_tagger_date() {
        let t =
            format!("object {TREE}\ntype commit\ntag v1\ntagger T <t@x.example> 9 +0000\n\nv1\n");
        assert_eq!(made_at(Kind::Tag, t.as_bytes(), gix::hash::Kind::Sha1), 9);
    }

    #[test]
    fn made_at_is_zero_for_a_date_it_cannot_read() {
        let c = format!(
            "tree {TREE}\nauthor A <a@x.example> 5 +0000\ncommitter C <c@x.example> soon\n\nm\n"
        );
        assert_eq!(
            made_at(Kind::Commit, c.as_bytes(), gix::hash::Kind::Sha1),
            0
        );
    }

    #[test]
    fn drops_the_base64_of_a_merged_tags_signature() {
        let c = b"tree t\nmergetag object o\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1 zebra\n -----BEGIN PGP SIGNATURE-----\n \n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg\n";
        assert_eq!(
            strip_signature(c),
            b"tree t\nmergetag object o\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1 zebra\n -----BEGIN PGP SIGNATURE-----\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg\n"
        );
    }

    #[test]
    fn drops_only_a_signatures_base64() {
        let c = b"tree t\ngpgsig -----BEGIN PGP SIGNATURE-----\n Comment: kept zebra\n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg gpgsig body\n";
        assert_eq!(
            strip_signature(c),
            b"tree t\n Comment: kept zebra\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg gpgsig body\n"
        );
    }

    #[test]
    fn keeps_a_signature_a_merged_tag_quotes() {
        let c = b"tree t\nmergetag object o\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1\n -----BEGIN PGP SIGNATURE-----\n /Users/jdoe/x\n -----END PGP SIGNATURE-----\n -----BEGIN PGP SIGNATURE-----\n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg\n";
        assert_eq!(
            strip_signature(c),
            b"tree t\nmergetag object o\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1\n -----BEGIN PGP SIGNATURE-----\n /Users/jdoe/x\n -----END PGP SIGNATURE-----\n -----BEGIN PGP SIGNATURE-----\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg\n"
        );
    }
}
