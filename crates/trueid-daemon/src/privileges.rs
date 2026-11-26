//! Drop root after camera open + socket bind.

use std::ffi::CString;
use std::io;
use std::path::Path;

/// Resolve `user` / optional `group` and drop privileges (setgid then setuid).
///
/// No-op when already running as the target uid. Fails if non-root tries to
/// switch to a different user.
pub fn drop_to(user: &str, group: Option<&str>) -> io::Result<()> {
    let (uid, gid_from_user) = lookup_user(user)?;
    let gid = match group {
        Some(g) => lookup_group(g)?,
        None => gid_from_user,
    };

    let euid = unsafe { libc::geteuid() };
    let egid = unsafe { libc::getegid() };

    if euid == uid && egid == gid {
        tracing::info!(user, uid, gid, "already running as target user");
        return Ok(());
    }

    if euid != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("cannot drop to user `{user}`: process is not root (euid={euid})"),
        ));
    }

    // initgroups loads supplementary groups (e.g. `video`) from the account DB.
    let c_user = CString::new(user)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "user name contains NUL"))?;
    if unsafe { libc::initgroups(c_user.as_ptr(), gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::setgid(gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::setuid(uid) } != 0 {
        return Err(io::Error::last_os_error());
    }

    tracing::info!(user, uid, gid, "dropped privileges");
    Ok(())
}

/// `chown` a path so the unprivileged daemon retains access (socket, lock dir).
pub fn chown_path(path: &Path, user: &str, group: Option<&str>) -> io::Result<()> {
    let (uid, gid_from_user) = lookup_user(user)?;
    let gid = match group {
        Some(g) => lookup_group(g)?,
        None => gid_from_user,
    };
    let c_path = path_to_cstring(path)?;
    let rc = unsafe { libc::chown(c_path.as_ptr(), uid, gid) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn path_to_cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path contains NUL: {}", path.display()),
        )
    })
}

fn lookup_user(name: &str) -> io::Result<(u32, u32)> {
    let c_name = CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "user name contains NUL"))?;
    // getpwnam is not thread-safe; only called once at startup before workers.
    let pw = unsafe { libc::getpwnam(c_name.as_ptr()) };
    if pw.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("unknown user `{name}`"),
        ));
    }
    let pw = unsafe { &*pw };
    Ok((pw.pw_uid, pw.pw_gid))
}

fn lookup_group(name: &str) -> io::Result<u32> {
    let c_name = CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "group name contains NUL"))?;
    let gr = unsafe { libc::getgrnam(c_name.as_ptr()) };
    if gr.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("unknown group `{name}`"),
        ));
    }
    Ok(unsafe { (*gr).gr_gid })
}
