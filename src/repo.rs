use crate::details::tilde;
use gix::open::permissions::Config;
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

// Whether a and b name the same file, by its device and inode.
fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    a.dev() == b.dev() && a.ino() == b.ino()
}

// Where git starts looking for the repo from dir, by the path an includeIf
// "gitdir:" sees, which gix matches only as given or as its real path. git
// names the repo by $PWD, while that names the cwd, at the top of a worktree
// whose .git is a directory; below it git moves to the top, where $PWD no
// longer names its cwd, and a .git file names a real path. Elsewhere, then,
// the real path.
fn start(dir: &Path) -> std::io::Result<PathBuf> {
    let cwd = match env::var_os("PWD").map(PathBuf::from) {
        Some(pwd) if pwd.is_absolute() && same_file(&pwd, Path::new(".")) => pwd,
        _ => env::current_dir()?,
    };
    let named = std::path::absolute(cwd.join(dir))?;
    if named.join(".git").is_dir() {
        Ok(named)
    } else {
        Ok(fs::canonicalize(&named).unwrap_or(named))
    }
}

// The repository git would use from start, as a hook sees it, reading the
// config sources config allows: GIT_DIR and GIT_INDEX_FILE, which git sets for
// the temporary index of commit -a or commit <paths>, are honoured. Replace
// objects are off, and so is GIT_NAMESPACE, under which gix lists only that
// namespace's refs. Like git, ceiling directories that don't cover start are
// ignored, not an error.
fn open_at(start: &Path, config: Config) -> Result<gix::Repository, gix::Error> {
    let mut repo: gix::Repository =
        gix::ThreadSafeRepository::discover_with_environment_overrides_opts(
            start,
            gix::discover::upwards::Options {
                match_ceiling_dir_or_error: false,
                ..Default::default()
            },
            |mut options, trust| {
                if trust == gix::sec::Trust::Full {
                    options.permissions.config = config;
                }
                options
            },
        )?
        .into();
    repo.objects.ignore_replacements = true;
    repo.clear_namespace();
    Ok(repo)
}

// The remotes git sees. gix's remote_names leaves out the repo's own config
// once core.worktree names a folder another user owns, and git doesn't. Only
// for naming refs: nothing here connects to a remote.
pub fn remote_names(repo: &gix::Repository) -> BTreeSet<String> {
    repo.config_snapshot()
        .plumbing()
        .sections_by_name("remote")
        .into_iter()
        .flatten()
        .filter_map(|s| s.header().subsection_name().map(|n| n.to_string()))
        .collect()
}

// Whether the clone is partial, by its config: what it lacks reads as
// missing, since gix never fetches it.
pub fn partial(repo: &gix::Repository) -> bool {
    let config = repo.config_snapshot();
    let promisor = remote_names(repo).iter().any(|n| {
        config
            .boolean(format!("remote.{n}.promisor").as_str())
            .unwrap_or(false)
    });
    promisor || config.string("extensions.partialclone").is_some()
}

// Said when the refs are not in the files store of the git folder, the only
// place gix reads them: it would see no refs, or the wrong ones.
const REFTABLE: &str =
    "this repo keeps its refs as reftable or outside its git folder, which angerona can't read";

// Whether the refs are anywhere but the git folder's files store. Like git,
// it reads extensions.refStorage from the repo's own config file only, not
// what that file includes, and lets GIT_REFERENCE_BACKEND override it; git
// 2.98 reads GIT_REF_STORAGE_FORMAT first and that old name only when it is
// unset. Which git runs the hook isn't known, so both readings must name the
// files store. A value can also be a URI such as reftable://<path> or
// files://<path>.
fn reftable(repo: &gix::Repository) -> bool {
    let var = |name| env::var_os(name).map(|v| v.to_string_lossy().into_owned());
    let older = var("GIT_REFERENCE_BACKEND").or_else(|| {
        repo.config_snapshot()
            .plumbing()
            .string_filter("extensions.refStorage", |meta| {
                meta.source == gix::config::Source::Local && meta.level == 0
            })
            .map(|s| s.to_string())
    });
    let newer = var("GIT_REF_STORAGE_FORMAT").or_else(|| older.clone());
    [newer, older]
        .iter()
        .flatten()
        .any(|s| !own_files_store(repo, s))
}

// files, or a files:// URI that names the git folder's own store: no path, or
// one that resolves to the common dir, a relative one read from there. Like
// git, which in a linked worktree reads that worktree's refs from
// worktrees/<id> below the path, so the worktree's git dir names no store.
fn own_files_store(repo: &gix::Repository, storage: &str) -> bool {
    if storage.eq_ignore_ascii_case("files") {
        return true;
    }
    let Some(path) = storage.strip_prefix("files://") else {
        return false;
    };
    if path.is_empty() {
        return true;
    }
    let common = repo.common_dir();
    let named = std::fs::canonicalize(common.join(path)).ok();
    named.is_some() && std::fs::canonicalize(common).ok() == named
}

// A folder's entries; none when there is no such folder.
fn entries(dir: &Path) -> std::io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(dir) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(Vec::new())
        }
        entries => entries?.collect(),
    }
}

// An error when a ref, or a folder of refs, is a symlink, in any worktree: git
// follows it, and gix skips it without an error, or reads an old value from
// packed-refs. The refs folder itself may be one, since gix follows that.
fn no_symlinked_refs(repo: &gix::Repository) -> Result<(), Box<dyn Error>> {
    let common = repo.common_dir();
    let mut dirs = vec![common.join("refs"), repo.git_dir().join("refs")];
    for tree in entries(&common.join("worktrees"))? {
        dirs.push(tree.path().join("refs"));
    }
    while let Some(dir) = dirs.pop() {
        for entry in entries(&dir)? {
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                let path = tilde(&entry.path().to_string_lossy());
                return Err(
                    format!("{path} is a symlink, which angerona can't read as a ref").into(),
                );
            }
            if kind.is_dir() {
                dirs.push(entry.path());
            }
        }
    }
    Ok(())
}

// The repository git would use in dir, with every config source, the git
// binary's own too: gix runs git once to find it, as a git built with its own
// prefix (Homebrew's, nix's) reads no /etc/gitconfig. An error when gix would
// read it otherwise than git does.
pub fn open(dir: &Path) -> Result<gix::Repository, Box<dyn Error>> {
    let config = Config {
        git_binary: true,
        ..Config::all()
    };
    let repo = open_at(&start(dir)?, config)?;
    if repo.common_dir().join("info/grafts").exists() || env::var_os("GIT_GRAFT_FILE").is_some() {
        return Err("this repo has grafts, which gix ignores".into());
    }
    if reftable(&repo) {
        return Err(REFTABLE.into());
    }
    no_symlinked_refs(&repo)?;
    Ok(repo)
}
