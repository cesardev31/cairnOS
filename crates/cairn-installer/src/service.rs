use cairn_installer::*;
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
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PAYLOAD: &str = "/usr/share/cairnos/installer";
/// Donde el init deja la raíz de solo lectura del medio live.
const LIVE_LOWER: &str = "/mnt/live/lower";
/// Lo que se instala: la partición de la que arrancó el medio live, con la
/// suma y el tamaño que el cargador pasa al kernel (`cairn.livehash=`,
/// `cairn.livebytes=`). La sesión la monta en solo lectura, así que no cambia
/// mientras se copia.
struct Source {
    device: PathBuf,
    sha256: String,
    bytes: u64,
}
fn live_source() -> Result<Source> {
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    let arg = |name: &str| cmdline.split_whitespace().find_map(|a| a.strip_prefix(name)).map(str::to_owned);
    let sha256 = arg("cairn.livehash=").ok_or("El medio no indica la suma del sistema")?;
    let bytes = arg("cairn.livebytes=").ok_or("El medio no indica el tamaño del sistema")?.parse::<u64>()?;
    // mountinfo: campo 5 = punto de montaje; tras « - », tipo y origen.
    let device = fs::read_to_string("/proc/self/mountinfo")?
        .lines()
        .find_map(|l| {
            let (left, right) = l.split_once(" - ")?;
            (left.split_whitespace().nth(4)? == LIVE_LOWER).then(|| right.split_whitespace().nth(1).map(PathBuf::from))?
        })
        .ok_or("No se encontró la partición del medio live")?;
    Ok(Source { device, sha256, bytes })
}
fn hash(path: &Path, mut left: u64) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut b = vec![0; 1024 * 1024];
    let mut h = Sha256::new();
    while left > 0 {
        let want = left.min(b.len() as u64) as usize;
        let n = f.read(&mut b[..want])?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "el sistema está incompleto"));
        }
        h.update(&b[..n]);
        left -= n as u64;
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
fn copy_at(dst: &mut File, source: &Path, offset: u64, mut left: u64) -> Result<()> {
    // Copia explícita a bloques: evita sendfile/splice y sus límites para archivos.
    dst.seek(SeekFrom::Start(offset))?;
    let mut source = File::open(source)?;
    let mut buffer = vec![0; 1024 * 1024];
    while left > 0 {
        let want = left.min(buffer.len() as u64) as usize;
        let n = source.read(&mut buffer[..want])?;
        if n == 0 {
            return Err("El sistema terminó antes de lo esperado".into());
        }
        dst.write_all(&buffer[..n])?;
        left -= n as u64;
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
    let salt = uuid()?.replace('-', "")[..16].to_owned();
    let value = cairn_login::hash(password.as_bytes(), &salt);
    unsafe { password.as_bytes_mut().fill(0) };
    value.ok_or_else(|| "No se pudo generar la credencial".into())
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
            "name={}\ndark={}\naccent={}\nreduced_motion={}\nkeyboard={}\n",
            a.display_name.replace(['\n', '\r'], " "),
            a.dark,
            a.accent,
            a.reduced_motion,
            a.keyboard
        ),
    )?;
    // La pantalla de inicio usa la distribución de teclado elegida al instalar.
    fs::write(root.join("etc/cairn/keyboard"), format!("{}\n", a.keyboard))?;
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
    // La copia sale del medio live: su marca no va al sistema instalado.
    let marker = root.join(PAYLOAD.trim_start_matches('/'));
    if marker.exists() {
        fs::remove_dir_all(marker)?;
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
    let source = live_source()?;
    if hash(&source.device, source.bytes)? != source.sha256 {
        return Err("El sistema no coincide con su suma: el medio puede estar dañado".into());
    }
    if source.bytes > p.root_sectors * 512 {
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
    copy_at(&mut dst, &source.device, p.root_start * 512, source.bytes)?;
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
        let root_dir = mountroot.to_str().ok_or("Ruta de raíz no válida")?;
        let esp_dir = mountesp.to_str().ok_or("Ruta de ESP no válida")?;
        command(
            "/usr/bin/cairn-boot",
            &[
                "sync",
                "--root",
                root_dir,
                "--esp",
                esp_dir,
                "--root-uuid",
                &root_uuid,
                "--esp-uuid",
                &format!("{}-{}", &fat[..4], &fat[4..]),
            ],
        )?;
        let un = unmount(&mountesp);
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
