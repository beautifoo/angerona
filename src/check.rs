use crate::{
    added::commit_items,
    fix::{self, Fix},
    identity::{self, Field},
    matcher::{Hit, Kind as HitKind, Matcher},
    push::{Outgoing, RefLine, read},
    text::{Item, Label, blob_item, name_item},
};
use gix::{
    ObjectId,
    objs::{CommitRefIter, Kind, TagRefIter},
};
use std::error::Error;

// One personal detail, where it is, and how to take it out. `at`, `what` and
// `fix` are printed; `kind`, `address` and `ident` say the same as data: the
// address the detail is, if it is one, and the commit or tag header field it
// sits in, if it does. `unpublished` is the commit's, or for a tag the one it
// ends at; a scan sets it on every commit and tag, since it counts them all.
// `named` marks the address a committer or tagger field names, read from the
// field, not found by the matcher: the verdict decides whether it counts.
// `name` is the name beside it in that field.
pub struct Finding {
    pub at: String,
    pub what: String,
    pub fix: Fix,
    pub kind: HitKind,
    pub address: Option<String>,
    pub ident: Option<(Kind, String, Field)>,
    pub name: Option<String>,
    pub unpublished: bool,
    pub named: bool,
}

impl Finding {
    // A hit, with the kind of detail and the text as found, so it can be
    // searched for.
    pub fn new(at: String, h: &Hit, fix: Fix) -> Finding {
        let kind = match h.kind {
            HitKind::Email => "email",
            HitKind::HomePath => "home path",
            HitKind::Login => "login",
            HitKind::Host => "machine name",
        };
        Finding {
            at,
            what: format!("{kind} {}", h.text),
            fix,
            kind: h.kind,
            address: h.address.clone(),
            ident: None,
            name: None,
            unpublished: false,
            named: false,
        }
    }
}

// Each hit in an item, at the place its label names.
pub fn item_findings(m: &Matcher, object: &str, item: &Item, fix: Fix) -> Vec<Finding> {
    let text = String::from_utf8_lossy(&item.bytes);
    let mut found = Vec::new();
    for h in m.find(&text) {
        let place = match &item.label {
            Label::Lines(prefix) => format!("{prefix}line {}", h.line),
            Label::Blob(path) => format!("{path}:{}", h.line),
            Label::Name(kind, name) => format!("{kind} {name}"),
            Label::Plain(label) => label.clone(),
        };
        found.push(Finding::new(format!("{object} {place}"), &h, fix));
    }
    found
}

// Who a commit or tag names, and what its message says. A trailer is part of
// the message, so it is found there, with the fix for a message; the
// header identities are matched on their own, a tag's name as a ref name is,
// and the other headers, such as a merged tag's, together as one. Each committer and tagger also gives the
// address it names; the verdict decides whether another person's counts.
// Anything in a tag is fixed by making the tag again; a commit's committer, by
// a rebase that keeps the author. Only an identity's finding names its field,
// so a scan folds it into its address's line; a header finding keeps its own.
fn object_findings(raw: &[u8], id: ObjectId, m: &Matcher) -> Vec<Finding> {
    let is_tag = raw.starts_with(b"object ");
    let kind = if is_tag { Kind::Tag } else { Kind::Commit };
    let hash = id.to_hex_with_len(7).to_string();
    let object = format!("{kind} {hash}");
    let ident_fix = |field: Field| match field {
        _ if is_tag => Fix::Tag,
        Field::Author => Fix::Author,
        Field::Committer | Field::Tagger => Fix::Committer,
        Field::MergedTagger => Fix::Header,
    };
    let o = identity::read(raw);
    let mut found = Vec::new();
    for i in &o.idents {
        // A merged tag's tagger line is in the header item below.
        if i.field != Field::MergedTagger {
            let item = Item {
                label: Label::Plain(i.field.to_string()),
                bytes: i.raw.clone().into_bytes(),
            };
            let hits = item_findings(m, &object, &item, ident_fix(i.field));
            found.extend(hits.into_iter().map(|f| Finding {
                ident: Some((kind, hash.clone(), i.field)),
                ..f
            }));
        }
    }
    // A tag keeps the name it was made with, whatever ref it is pushed to.
    let (place, name_fix) = if is_tag {
        ("name", Fix::TagName)
    } else {
        ("mergetag name", Fix::Header)
    };
    for h in o.tag_names.iter().flat_map(|name| m.find_ref(name)) {
        found.push(Finding::new(format!("{object} {place}"), &h, name_fix));
    }
    let header = Item {
        label: Label::Plain("header".to_string()),
        bytes: o.header.clone(),
    };
    let header_fix = if is_tag { Fix::Tag } else { Fix::Header };
    found.extend(item_findings(m, &object, &header, header_fix));
    let message = Item {
        label: Label::Lines("message "),
        bytes: o.message.clone(),
    };
    let message_fix = if is_tag { Fix::Tag } else { Fix::Message };
    found.extend(item_findings(m, &object, &message, message_fix));
    for i in &o.idents {
        found.push(Finding {
            at: format!("{object} {}", i.field),
            what: format!("email {}", i.email),
            fix: ident_fix(i.field),
            kind: HitKind::Email,
            address: Some(i.email.clone()),
            ident: Some((kind, hash.clone(), i.field)),
            name: i
                .raw
                .rsplit_once('<')
                .map(|(name, _)| name.trim().to_string()),
            unpublished: false,
            named: true,
        });
    }
    found
}

// What a commit adds, who it names and what its message says. A parent that
// can't be read is left out, so every line is new against it.
pub fn commit_findings(
    repo: &gix::Repository,
    id: ObjectId,
    unpublished: bool,
    m: &Matcher,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let hash = repo.object_hash();
    let raw = read(repo, id)?.data;
    let commit = CommitRefIter::from_bytes(&raw, hash);
    let tree = commit.clone().tree_id()?;
    let mut parent_trees = Vec::new();
    for p in commit.parent_ids() {
        if let Ok(o) = read(repo, p)
            && let Ok(t) = CommitRefIter::from_bytes(&o.data, hash).tree_id()
        {
            parent_trees.push(t);
        }
    }
    let object = format!("commit {}", id.to_hex_with_len(7));
    let mut found = Vec::new();
    for item in commit_items(repo, tree, &parent_trees)? {
        found.extend(item_findings(m, &object, &item, Fix::File));
    }
    found.extend(object_findings(&raw, id, m));
    for f in &mut found {
        f.unpublished = unpublished;
    }
    Ok(found)
}

// Who a tag names and what its message says, and the whole of the blob or
// tree it points at, if it does: that is sent as is. `unpublished` is the
// commit's the tag ends at.
pub fn tag_findings(
    repo: &gix::Repository,
    id: ObjectId,
    unpublished: bool,
    m: &Matcher,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let raw = read(repo, id)?.data;
    let mut found = object_findings(&raw, id, m);
    let target = TagRefIter::from_bytes(&raw, repo.object_hash()).target_id()?;
    found.extend(blob_findings(repo, target, m)?);
    for f in &mut found {
        f.unpublished = unpublished;
    }
    Ok(found)
}

// A blob, read whole, or a tree: every file under it, by name and content,
// since the push sends them all. A gitlink is a commit in another repo, so it
// is skipped. Any other object gives nothing. No commit holds it here, so its
// fix is the tag's.
pub fn blob_findings(
    repo: &gix::Repository,
    id: ObjectId,
    m: &Matcher,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let o = read(repo, id)?;
    let object = format!("{} {}", o.kind, id.to_hex_with_len(7));
    let mut items = Vec::new();
    match o.kind {
        Kind::Blob => items.push(blob_item(&id.to_string(), &o.data)),
        Kind::Tree => {
            for e in repo.find_tree(id)?.traverse().breadthfirst.files()? {
                if e.mode.is_blob_or_symlink() {
                    let path = e.filepath.to_string();
                    items.push(blob_item(&path, &read(repo, e.oid)?.data));
                    items.push(name_item("file", path));
                }
            }
        }
        _ => {}
    }
    let mut found = Vec::new();
    for item in &items {
        found.extend(item_findings(m, &object, item, Fix::Tag));
    }
    Ok(found)
}

// Everything a push sends that names you: its commits, tags, and blobs, and
// the names of the refs it creates on the remote. A name the remote already
// has is there already, and the local name never leaves.
pub fn push_findings(
    repo: &gix::Repository,
    out: &Outgoing,
    refs: &[RefLine],
    m: &Matcher,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let mut found = Vec::new();
    for &(kind, id, unpublished) in &out.history {
        found.extend(match kind {
            Kind::Tag => tag_findings(repo, id, unpublished, m)?,
            _ => commit_findings(repo, id, unpublished, m)?,
        });
    }
    for id in &out.blobs {
        found.extend(blob_findings(repo, *id, m)?);
    }
    for r in refs.iter().filter(|r| r.new) {
        for h in m.find_ref(&r.remote_ref) {
            found.push(Finding::new(
                format!("ref {}", r.remote_ref),
                &h,
                Fix::of_ref(&r.remote_ref),
            ));
        }
    }
    Ok(found)
}

// Each finding on a line, then each fix once.
pub fn render(f: &[Finding]) -> String {
    let mut out = String::new();
    for finding in f {
        out += &format!("{}  {}\n", finding.at, finding.what);
    }
    out + &fix::lines(f.iter().map(|f| f.fix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        details::Details,
        verdict::{EmailFacts, Mode, Outside, Verdict},
    };

    const ME: &str = "me@home.example";

    // The fixes a public push of an unpublished commit gives.
    fn fixes(raw: &str) -> Vec<Fix> {
        let details = Details {
            emails: vec![],
            names: vec![],
            home: None,
            raw_login: Some("jdoe".into()),
            login: None,
            hosts: vec![],
            weak: vec![],
        };
        let m = Matcher::new(&details, &[ME.to_string()]);
        let v = Verdict::new(
            EmailFacts {
                own: vec![ME.to_string()],
                names: vec![],
                repo_email: None,
                outside: Outside::Unset,
                login: Some("jdoe".into()),
            },
            Mode::Push { public: true },
        );
        let id = ObjectId::null(gix::hash::Kind::Sha1);
        object_findings(raw.as_bytes(), id, &m)
            .into_iter()
            .map(|f| Finding {
                unpublished: true,
                ..f
            })
            .filter(|f| v.keeps(f))
            .map(|f| f.fix)
            .collect()
    }

    #[test]
    fn own_author_gets_the_reset_author_hint() {
        let raw = format!(
            "tree 0\nauthor A <{ME}> 1 +0000\ncommitter C <1+c@users.noreply.github.com> 1 +0000\n\nm\n"
        );
        assert_eq!(fixes(&raw), vec![Fix::Author]);
    }

    // A patch applied from someone else keeps them as its author.
    #[test]
    fn own_committer_alone_gets_a_hint_that_keeps_the_author() {
        let raw = format!(
            "tree 0\nauthor B <bob@corp.example> 1 +0000\ncommitter C <{ME}> 1 +0000\n\nm\n"
        );
        assert_eq!(fixes(&raw), vec![Fix::Committer]);
    }

    #[test]
    fn a_foreign_committer_gets_a_hint_that_keeps_the_author() {
        let raw = "tree 0\nauthor B <bob@corp.example> 1 +0000\ncommitter C <c@corp.example> 1 +0000\n\nm\n";
        assert_eq!(fixes(raw), vec![Fix::Committer]);
    }

    #[test]
    fn a_tag_gets_the_tag_hint() {
        let raw = format!(
            "object 0\ntype commit\ntag v1\ntagger T <{ME}> 1 +0000\n\nfrom /Users/jdoe/x\n"
        );
        assert_eq!(fixes(&raw), vec![Fix::Tag, Fix::Tag]);
    }

    // Only a signature's base64 is dropped, not lines a merged tag quotes.
    #[test]
    fn a_quoted_block_in_a_merged_tag_is_matched() {
        let raw = "tree 0\nmergetag object o\n type commit\n tag v1\n tagger T <1+t@users.noreply.github.com> 1 +0000\n \n v1\n -----BEGIN CERTIFICATE-----\n /Users/jdoe/x\n -----END CERTIFICATE-----\nauthor A <1+a@users.noreply.github.com> 1 +0000\ncommitter C <1+c@users.noreply.github.com> 1 +0000\n\nm\n";
        assert_eq!(fixes(raw), vec![Fix::Header]);
    }

    #[test]
    fn an_identity_line_without_an_email_is_matched() {
        let raw = "tree 0\nauthor /Users/jdoe 1 +0000\ncommitter C <1+c@users.noreply.github.com> 1 +0000\n\nm\n";
        assert_eq!(fixes(raw), vec![Fix::Header]);
    }

    #[test]
    fn render_gives_each_hint_once() {
        let h = Hit::new(1, HitKind::HomePath, "/Users/zebra".to_string());
        let f = |at: &str| Finding::new(at.to_string(), &h, Fix::File);
        assert_eq!(
            render(&[f("commit 1 a:1"), f("commit 1 b:2")]),
            format!(
                "commit 1 a:1  home path /Users/zebra\ncommit 1 b:2  home path /Users/zebra\nfix: {}\n",
                Fix::File
            )
        );
    }
}
