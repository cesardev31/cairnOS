//! Lo que la pantalla de inicio puede saber de cada cuenta: su foto y su idioma.
//! Solo se entrega la miniatura creada por Ajustes. El proceso sin privilegios
//! se encarga de decodificarla. Nunca se acepta una ruta desde la pantalla.
use std::{
    ffi::CStr,
    fs::File,
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

/// Lee un archivo de la cuenta sin seguir enlaces ni salir de su carpeta.
fn read_owned(home: &Path, uid: u32, file: &CStr, max: u64) -> Option<Vec<u8>> {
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
            file.as_ptr(),
            &how,
            std::mem::size_of_val(&how),
        )
    };
    if fd < 0 {
        return None;
    }
    let pinned = unsafe { File::from_raw_fd(fd as i32) };
    let meta = pinned.metadata().ok()?;
    if !meta.is_file() || meta.uid() != uid || meta.nlink() != 1 || meta.len() > max {
        return None;
    }
    let mut data = Vec::new();
    File::open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
        .ok()?
        .take(max + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 <= max).then_some(data)
}

fn read(home: &Path, uid: u32) -> Option<Vec<u8>> {
    read_owned(home, uid, c".config/cairn/avatar.png", 320 * 1024)
        .filter(|d| d.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\x01\0"))
}

/// Idioma elegido en Ajustes: dos letras minúsculas o nada.
fn read_language(home: &Path, uid: u32) -> Option<String> {
    let text = String::from_utf8(read_owned(home, uid, c".config/cairn/desktop.conf", 64 * 1024)?).ok()?;
    let value = text.lines().rev().find_map(|l| l.strip_prefix("language="))?.trim();
    (value.len() == 2 && value.bytes().all(|b| b.is_ascii_lowercase())).then(|| value.to_owned())
}

/// Idioma de la pantalla de inicio: el de la primera cuenta que tenga uno.
pub(super) fn language() -> Option<String> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    passwd
        .lines()
        .filter_map(|l| cairn_login::account(&passwd, l.split(':').next()?))
        .filter(|a| (1000..60000).contains(&a.uid))
        .find_map(|a| read_language(Path::new(&a.home), a.uid))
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

#[test]
fn language_comes_from_the_account() {
    use std::fs;
    let home = std::env::temp_dir().join(format!("login-language-{}", std::process::id()));
    let dir = home.join(".config/cairn");
    fs::create_dir_all(&dir).unwrap();
    let uid = unsafe { libc::getuid() };
    assert_eq!(read_language(&home, uid), None);
    let file = dir.join("desktop.conf");
    fs::write(&file, "mode=dark\nlanguage=de\n").unwrap();
    assert_eq!(read_language(&home, uid).as_deref(), Some("de"));
    assert_eq!(read_language(&home, uid + 1), None);
    // Va a una variable de entorno: solo un código de idioma.
    fs::write(&file, "language=../x\n").unwrap();
    assert_eq!(read_language(&home, uid), None);
    fs::remove_dir_all(home).unwrap();
}
