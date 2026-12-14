use cairn_installer::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PAYLOAD: &str = "/usr/share/cairnos/installer";
#[derive(Deserialize)]
struct Payload {
    root_sha256: String,
    files: std::collections::HashMap<String, String>,
}
fn hash(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut b = vec![0; 1024 * 1024];
    let mut h = Sha256::new();
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n])
    }
    Ok(format!("{:x}", h.finalize()))
}
fn reply(out: &mut UnixStream, r: Reply) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &r)?;
    out.write_all(b"\n")?;
    out.flush()
}
fn progress(out: &mut UnixStream, p: u8, message: &str) -> io::Result<()> {
    reply(
        out,
        Reply::Progress {
            percent: p,
            message: message.into(),
        },
    )
}
fn uuid() -> Result<String> {
    Ok(fs::read_to_string("/proc/sys/kernel/random/uuid")?
        .trim()
        .to_owned())
}
fn guid() -> Result<[u8; 16]> {
    let s = uuid()?.replace('-', "");
    let mut b = [0; 16];
    for (i, n) in b.iter_mut().enumerate() {
        *n = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?
    }
    Ok(b)
}
fn disks() -> Result<Vec<Disk>> {
    let mounts = fs::read_to_string("/proc/self/mountinfo")?;
    let swaps = match fs::read_to_string("/proc/swaps") {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in fs::read_dir("/sys/class/block")? {
        let p = entry?.path();
        if p.join("partition").exists() {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("sr") {
            continue;
        }
        let real = fs::canonicalize(&p)?;
        let sectors = fs::read_to_string(p.join("size"))?.trim().parse::<u64>()?;
        let bytes = sectors.checked_mul(512).ok_or("Tamaño de disco inválido")?;
        let mut blocked = None;
        let mut partitions = Vec::new();
        let logical = fs::read_to_string(p.join("queue/logical_block_size"))?
            .trim()
            .parse::<u64>()?;
        if logical != 512 {
            blocked = Some("Este instalador requiere sectores lógicos de 512 bytes".into())
        }
        if fs::read_to_string(p.join("ro"))?.trim() != "0" {
            blocked = Some("Disco de solo lectura".into())
        }
        for child in fs::read_dir("/sys/class/block")? {
            let c = child?.path();
            if fs::canonicalize(&c)?.starts_with(&real) {
                let dev = fs::read_to_string(c.join("dev"))?;
                let dev = dev.trim();
                let node = format!("/dev/{}", c.file_name().unwrap().to_string_lossy());
                if c.join("partition").exists() {
                    partitions.push(node.clone())
                }
                if mounts
                    .lines()
                    .any(|l| l.split_whitespace().nth(2) == Some(dev))
                    || swaps
                        .lines()
                        .any(|l| l.split_whitespace().next() == Some(node.as_str()))
                {
                    blocked = Some("En uso por el sistema o por una partición montada".into())
                }
                if fs::read_dir(c.join("holders"))?.next().is_some() {
                    blocked = Some("Disco utilizado por otro dispositivo (LVM/RAID/cifrado)".into())
                }
            }
        }
        let serial = fs::read_to_string(p.join("device/serial"))
            .or_else(|_| fs::read_to_string(p.join("serial")))
            .unwrap_or_default();
        let id = format!(
            "{:x}",
            Sha256::digest(format!(
                "{}|{}|{}|{}",
                real.display(),
                serial.trim(),
                fs::read_to_string(p.join("dev"))?.trim(),
                bytes
            ))
        );
        let model = fs::read_to_string(p.join("device/model")).unwrap_or_else(|_| "Disco".into());
        out.push(Disk {
            id,
            name: format!("{} · {}", model.trim(), name),
            path: format!("/dev/{name}"),
            bytes,
            partitions,
            blocked,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}
fn command(program: &str, args: &[&str]) -> Result<()> {
    let result = Command::new(program).args(args).output()?;
    if !result.status.success() {
        return Err(format!("{}: {}", program, String::from_utf8_lossy(&result.stderr)).into());
    }
    Ok(())
}
fn mount(device: &str, path: &Path, kind: &str) -> Result<()> {
    fs::create_dir_all(path)?;
    let a = std::ffi::CString::new(device)?;
    let b = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
    let c = std::ffi::CString::new(kind)?;
    if unsafe {
        libc::mount(
            a.as_ptr(),
            b.as_ptr(),
            c.as_ptr(),
            libc::MS_NOSUID | libc::MS_NODEV,
            std::ptr::null(),
        )
    } < 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
fn unmount(path: &Path) -> Result<()> {
    let p = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
    if unsafe { libc::umount(p.as_ptr()) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
struct Mounted(PathBuf);
impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = unmount(&self.0);
    }
}
fn copy_at(dst: &mut File, source: &Path, offset: u64) -> Result<()> {
    // Copia explícita a bloques: evita sendfile/splice y sus límites para archivos.
    dst.seek(SeekFrom::Start(offset))?;
    let mut source = File::open(source)?;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buffer[..n])?;
    }
    Ok(())
}
fn partition(path: &str, n: u8) -> String {
    format!(
        "{}{}{n}",
        path,
        if path.ends_with(|c: char| c.is_ascii_digit()) {
            "p"
        } else {
            ""
        }
    )
}
fn password_hash(mut password: String) -> Result<String> {
    let salt = format!(
        "rounds=200000${}",
        uuid()?.replace('-', "")[..16].to_owned()
    );
    let mut child = Command::new("/usr/bin/busybox")
        .args(["mkpasswd", "-m", "sha512", "-S", &salt, "-P", "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("stdin")?
        .write_all(format!("{password}\n").as_bytes())?;
    unsafe { password.as_bytes_mut().fill(0) };
    let output = child.wait_with_output()?;
    let value = String::from_utf8(output.stdout)?.trim().to_owned();
    if !output.status.success() || !value.starts_with("$6$rounds=200000$") {
        return Err("No se pudo generar la credencial".into());
    }
    Ok(value)
}
fn configure(root: &Path, a: &Account, hash: &str, root_uuid: &str) -> Result<()> {
    let passwd = fs::read_to_string(root.join("etc/passwd"))?;
    let passwd = passwd
        .lines()
        .map(|l| {
            if l.split(':').nth(2) == Some("1000") {
                format!(
                    "{}:x:1000:1000:{}:/home/{}:/usr/bin/zsh",
                    a.username, a.display_name, a.username
                )
            } else {
                l.into()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(root.join("etc/passwd"), passwd)?;
    fs::write(
        root.join("etc/shadow"),
        format!(
            "root:!:20000:0:99999:7:::\n{}:{hash}:20000:0:99999:7:::\n",
            a.username
        ),
    )?;
    fs::set_permissions(root.join("etc/shadow"), fs::Permissions::from_mode(0o600))?;
    let groups = fs::read_to_string(root.join("etc/group"))?
        .lines()
        .map(|line| {
            let mut fields: Vec<String> = line.split(':').map(str::to_owned).collect();
            if fields.len() == 4 {
                if fields[2] == "1000" {
                    fields[0] = a.username.clone()
                }
                fields[3] = fields[3]
                    .split(',')
                    .map(|s| if s == "cairn" { a.username.as_str() } else { s })
                    .collect::<Vec<_>>()
                    .join(",")
            }
            fields.join(":")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(root.join("etc/group"), groups)?;
    let old = root.join("home/cairn");
    let home = root.join("home").join(&a.username);
    if old != home {
        fs::rename(old, &home)?
    }
    let config = home.join(".config/cairn");
    fs::create_dir_all(&config)?;
    fs::write(
        config.join("desktop.conf"),
        format!(
            "dark={}\naccent={}\nreduced_motion={}\nkeyboard={}\n",
            a.dark, a.accent, a.reduced_motion, a.keyboard
        ),
    )?;
    for p in [
        home.join(".config"),
        config.clone(),
        config.join("desktop.conf"),
    ] {
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes())?;
        if unsafe { libc::chown(c.as_ptr(), 1000, 1000) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    let entry = root.join("usr/share/applications/org.cairnos.Installer.desktop");
    if entry.exists() {
        fs::remove_file(entry)?;
    }
    fs::write(
        root.join("etc/cairn/installed"),
        format!("root_uuid={root_uuid}\n"),
    )?;
    fs::set_permissions(
        root.join("etc/cairn/installed"),
        fs::Permissions::from_mode(0o644),
    )?;
    Ok(())
}
fn install(
    out: &mut UnixStream,
    p: Plan,
    a: Account,
    password: String,
    confirmation: String,
) -> Result<()> {
    a.validate(&password)?;
    let disk = disks()?
        .into_iter()
        .find(|d| d.id == p.disk_id)
        .ok_or("El disco ya no está disponible")?;
    let current = Plan::new(&disk, p.esp_mib, p.root_gib)?;
    if current != p || confirmation != p.token {
        return Err("La confirmación no corresponde al disco y al diseño actuales".into());
    }
    let password_hash = password_hash(password)?;
    progress(out, 2, "Verificando el sistema de instalación")?;
    let payload: Payload = serde_json::from_slice(&fs::read(format!("{PAYLOAD}/manifest.json"))?)?;
    let root = PathBuf::from(format!("{PAYLOAD}/root.ext4"));
    if hash(&root)? != payload.root_sha256 {
        return Err("El sistema no coincide con su manifiesto".into());
    }
    for name in ["BOOTX64.EFI", "vmlinuz", "initramfs.cpio.gz"] {
        if Some(&hash(&PathBuf::from(format!("{PAYLOAD}/{name}")))?) != payload.files.get(name) {
            return Err("El arranque no coincide con su manifiesto".into());
        }
    }
    if root.metadata()?.len() > p.root_sectors * 512 {
        return Err("El sistema no cabe en las particiones".into());
    }
    let meta = fs::metadata(&p.path)?;
    if !meta.file_type().is_block_device() {
        return Err("El destino no es un disco de bloques".into());
    }
    let mut dst = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_EXCL | libc::O_NOFOLLOW)
        .open(&p.path)?;
    // Bloquea el dispositivo frente a montajes concurrentes; vuelve a comprobarlo.
    let fresh = disks()?
        .into_iter()
        .find(|d| d.id == p.disk_id)
        .ok_or("Disco cambiado")?;
    Plan::new(&fresh, p.esp_mib, p.root_gib)?;
    progress(out, 8, "Creando la tabla de particiones GPT")?;
    for (offset, data) in gpt(&p, [guid()?, guid()?, guid()?]) {
        dst.seek(SeekFrom::Start(offset))?;
        dst.write_all(&data)?
    }
    progress(out, 15, "Preparando las particiones")?;
    progress(out, 25, "Copiando CairnOS")?;
    copy_at(&mut dst, &root, p.root_start * 512)?;
    dst.sync_all()?;
    if unsafe { libc::ioctl(dst.as_raw_fd(), 0x125f) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    drop(dst);
    let rootdev = partition(&p.path, 2);
    let espdev = partition(&p.path, 1);
    for _ in 0..100 {
        if Path::new(&rootdev).exists() && Path::new(&espdev).exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100))
    }
    command("/usr/sbin/udevadm", &["settle", "--timeout=15"])?;
    if !Path::new(&rootdev).exists() || !Path::new(&espdev).exists() {
        return Err("El kernel no publicó las particiones del disco".into());
    }
    command(
        "/usr/sbin/mkfs.fat",
        &["-F", "32", "-n", "CAIRN_EFI", &espdev],
    )?;
    let root_uuid = uuid()?;
    progress(out, 70, "Preparando el sistema de archivos")?;
    command("/usr/sbin/tune2fs", &["-U", &root_uuid, &rootdev])?;
    command("/usr/sbin/resize2fs", &["-f", &rootdev])?;
    let base = Path::new("/run/cairn/install-target");
    fs::create_dir_all(base)?;
    fs::set_permissions(base, fs::Permissions::from_mode(0o700))?;
    let mountroot = base.join("root");
    let mountesp = base.join("efi");
    mount(&rootdev, &mountroot, "ext4")?;
    let _mounted_root = Mounted(mountroot.clone());
    let result = (|| -> Result<()> {
        progress(out, 85, "Creando tu cuenta y guardando tus preferencias")?;
        configure(&mountroot, &a, &password_hash, &root_uuid)?;
        let mut sector = [0u8; 512];
        File::open(&espdev)?.read_exact(&mut sector)?;
        let serial = u32::from_le_bytes(sector[67..71].try_into().unwrap());
        let fat = format!("{serial:08X}");
        fs::create_dir_all(mountroot.join("boot/efi"))?;
        fs::write(
            mountroot.join("etc/fstab"),
            format!(
                "UUID={root_uuid} / ext4 defaults,nosuid,nodev 0 1\nUUID={}-{} /boot/efi vfat umask=0077,nosuid,nodev,noexec 0 2\n",
                &fat[..4],
                &fat[4..]
            ),
        )?;
        fs::set_permissions(
            mountroot.join("etc/fstab"),
            fs::Permissions::from_mode(0o644),
        )?;
        mount(&espdev, &mountesp, "vfat")?;
        let _mounted_efi = Mounted(mountesp.clone());
        fs::create_dir_all(mountesp.join("EFI/BOOT"))?;
        for (source, dest) in [
            ("BOOTX64.EFI", "EFI/BOOT/BOOTX64.EFI"),
            ("vmlinuz", "vmlinuz"),
            ("initramfs.cpio.gz", "initramfs.cpio.gz"),
        ] {
            fs::copy(format!("{PAYLOAD}/{source}"), mountesp.join(dest))?;
        }
        let result = fs::write(
            mountesp.join("EFI/BOOT/cairn.cfg"),
            format!(
                "serial --unit=0 --speed=115200\nterminal_input console serial\nterminal_output console serial\nset timeout=5\nset default=0\nsearch --fs-uuid --set=root {root_uuid}\nsearch --file --set=esp /EFI/BOOT/cairn.cfg\nmenuentry 'CairnOS' {{\n linux ($esp)/vmlinuz console=ttyS0,115200 console=tty0 rdinit=/init loglevel=4 cairn.rootuuid={root_uuid}\n initrd ($esp)/initramfs.cpio.gz\n}}\nmenuentry 'CairnOS (consola serie)' {{\n linux ($esp)/vmlinuz console=tty0 console=ttyS0,115200 rdinit=/init loglevel=4 cairn.rootuuid={root_uuid}\n initrd ($esp)/initramfs.cpio.gz\n}}\n"
            ),
        );
        let un = unmount(&mountesp);
        result?;
        un?;
        Ok(())
    })();
    let un = unmount(&mountroot);
    result?;
    un?;
    progress(
        out,
        100,
        "CairnOS está instalado. Puedes apagar y retirar el medio de instalación.",
    )?;
    reply(out, Reply::Done { root_uuid })?;
    Ok(())
}
pub fn run() -> Result<()> {
    if !Path::new(&format!("{PAYLOAD}/manifest.json")).exists() {
        return Err("No hay contenido de instalación".into());
    }
    fs::create_dir_all("/run/cairn-installer")?;
    fs::set_permissions("/run/cairn-installer", fs::Permissions::from_mode(0o755))?;
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    let group = fs::read_to_string("/etc/group")?
        .lines()
        .find(|l| l.starts_with("seat:"))
        .and_then(|l| l.split(':').nth(2))
        .ok_or("Falta grupo seat")?
        .parse::<u32>()?;
    let path = std::ffi::CString::new(SOCKET)?;
    if unsafe { libc::chown(path.as_ptr(), 0, group) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o660))?;
    for stream in listener.incoming() {
        let mut stream = stream?;
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        if unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut _ as *mut _,
                &mut len,
            )
        } < 0
            || ![0, 1000].contains(&cred.uid)
        {
            continue;
        }
        stream.set_read_timeout(Some(std::time::Duration::from_secs(15)))?;
        let result = (|| -> Result<()> {
            let mut raw = String::new();
            BufReader::new((&stream).take(65536)).read_line(&mut raw)?;
            let request = serde_json::from_str::<Request>(&raw);
            unsafe { raw.as_bytes_mut().fill(0) };
            match request? {
                Request::List => reply(&mut stream, Reply::Disks { disks: disks()? })?,
                Request::Plan {
                    disk_id,
                    esp_mib,
                    root_gib,
                } => {
                    let d = disks()?
                        .into_iter()
                        .find(|d| d.id == disk_id)
                        .ok_or("Disco no disponible")?;
                    reply(
                        &mut stream,
                        Reply::Plan {
                            plan: Plan::new(&d, esp_mib, root_gib)?,
                        },
                    )?
                }
                Request::Install {
                    plan,
                    account,
                    password,
                    confirmation,
                } => install(&mut stream, plan, account, password, confirmation)?,
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = reply(
                &mut stream,
                Reply::Error {
                    message: e.to_string(),
                },
            );
        }
    }
    Ok(())
}
