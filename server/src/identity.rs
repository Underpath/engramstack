//! The container starts as root only so that it can become a user that can read the music.
//! It takes the owner of the music directory, makes the cache writable by that user, and
//! starts itself again without any privileges.

use std::{
    env, fs, io,
    os::unix::{
        fs::{MetadataExt, lchown},
        process::CommandExt,
    },
    path::Path,
    process::Command,
};

/// Used where the music directory belongs to root, as an SMB mount does by default.
const FALLBACK: u32 = 1000;

/// Returns only if the process is not running as root, or on failure.
pub fn drop_root() -> anyhow::Result<()> {
    // SAFETY: geteuid has no preconditions and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }
    let dir = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.into());
    let music = fs::metadata(dir("MUSIC_ROOT", "/music")).ok();
    let (uid, gid) = pick(music.map(|m| (m.uid(), m.gid())));
    let cache = dir("CACHE_DIR", "/cache");
    if let Err(e) = give(Path::new(&cache), uid, gid) {
        eprintln!("could not hand {cache} to user {uid}:{gid}: {e}");
    }
    eprintln!("running as user {uid}:{gid}");
    // Setting the user as root also clears the supplementary groups.
    let error = Command::new(env::current_exe()?)
        .args(env::args_os().skip(1))
        .uid(uid)
        .gid(gid)
        .exec();
    Err(error.into())
}

/// Never root: either half that is root's, or unknown, falls back.
fn pick(owner: Option<(u32, u32)>) -> (u32, u32) {
    let id = |id: u32| if id == 0 { FALLBACK } else { id };
    owner.map_or((FALLBACK, FALLBACK), |(uid, gid)| (id(uid), id(gid)))
}

/// Changes the owner of everything under `path` that has another. Links are not followed.
fn give(path: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if (meta.uid(), meta.gid()) != (uid, gid) {
        lchown(path, Some(uid), Some(gid))?;
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            give(&entry?.path(), uid, gid)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn follows_the_owner_of_the_music_but_is_never_root() {
        assert_eq!(pick(Some((1024, 100))), (1024, 100));
        assert_eq!(pick(Some((0, 0))), (1000, 1000));
        assert_eq!(pick(Some((0, 990))), (1000, 990));
        assert_eq!(pick(None), (1000, 1000));
    }
}
