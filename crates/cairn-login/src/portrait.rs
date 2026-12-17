//! Solo se entrega la miniatura creada por Ajustes. El proceso sin privilegios
//! se encarga de decodificarla. Nunca se acepta una ruta desde la pantalla.
use std::{
    fs::File,
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

fn read(home: &Path, uid: u32) -> Option<Vec<u8>> {
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_PATH)
        .open(home)
        .ok()?;
    if dir.metadata().ok()?.uid() != uid {
        return None;
    }
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir.as_raw_fd(),
            c".config/cairn/avatar.png".as_ptr(),
            &how,
            std::mem::size_of_val(&how),
        )
    };
    if fd < 0 {
        return None;
    }
    let pinned = unsafe { File::from_raw_fd(fd as i32) };
    let meta = pinned.metadata().ok()?;
    const MAX: u64 = 320 * 1024;
    if !meta.is_file() || meta.uid() != uid || meta.nlink() != 1 || meta.len() > MAX {
        return None;
    }
    let mut data = Vec::new();
    File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
        .ok()?
        .take(MAX + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > MAX
        || !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\x01\0")
    {
        return None;
    }
    Some(data)
}

pub(super) fn for_user(name: &str) -> Option<Vec<u8>> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let account = cairn_login::account(&passwd, name)?;
    if !(1000..60000).contains(&account.uid) || !cairn_login::valid_name(name) {
        return None;
    }
    let shells = std::fs::read_to_string("/etc/shells").ok()?;
    if !shells.lines().any(|s| s.trim() == account.shell) {
        return None;
    }
    read(Path::new(&account.home), account.uid)
}

#[test]
fn only_regular_owned_thumbnails() {
    use std::fs;
    let home = std::env::temp_dir().join(format!("login-photo-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let dir = home.join(".config/cairn");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("avatar.png");
    let uid = unsafe { libc::getuid() };
    assert!(read(&home, uid).is_none());
    fs::write(&file, b"broken").unwrap();
    assert!(read(&home, uid).is_none());
    let header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\x01\0";
    fs::write(&file, header).unwrap();
    assert_eq!(read(&home, uid).as_deref(), Some(&header[..]));
    assert!(read(&home, uid + 1).is_none());
    let other = home.join("other");
    fs::hard_link(&file, &other).unwrap();
    assert!(read(&home, uid).is_none());
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&other, &file).unwrap();
    assert!(read(&home, uid).is_none());
    fs::remove_dir_all(home).unwrap();
}
