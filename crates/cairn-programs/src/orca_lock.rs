//! Recuperación del cerrojo de Orca entre los contenedores de sus ejecuciones.
//! El namespace cambia al volver a abrir la app; Orca no puede comprobar desde
//! dentro si el anterior sigue vivo. El lanzador conserva la identidad observada
//! en este equipo para poder reconocerla también después de un reinicio.
use serde::{Deserialize, Serialize};
use std::{fs::{self, File, OpenOptions}, io::{self, Read, Write}, os::unix::fs::{MetadataExt, OpenOptionsExt}, path::{Path, PathBuf}, process::{Child, ExitStatus}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

const LIMIT: u64 = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    pid: u32,
    boot_id: String,
    linux_pid_ns: String,
    linux_start_ticks: String,
    identity: String,
    nonce: String,
    role: String,
}

#[derive(Serialize, Deserialize)]
struct Owner {
    machine: String,
    launcher_namespace: String,
    lock: Identity,
}

pub struct Launch {
    lock: PathBuf,
    owner: PathBuf,
    proc: PathBuf,
    machine: String,
    boot: String,
    namespace: String,
    uid: u32,
    // Serializa la recuperación y el registro inicial de dos lanzamientos.
    startup: File,
}

fn bytes(path: &Path) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    if !file.metadata()?.is_file() { return Err(io::Error::other("el cerrojo no es un archivo regular")); }
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT { return Err(io::Error::other("cerrojo demasiado grande")); }
    Ok(data)
}

fn namespace(path: &Path) -> io::Result<String> {
    let link = fs::read_link(path)?;
    let value = link.to_str().and_then(|s| s.strip_prefix("pid:")).ok_or_else(|| io::Error::other("namespace desconocido"))?;
    Ok(value.into())
}

fn root_identity(fstab: &str) -> Option<String> {
    fstab.lines().filter(|s| !s.trim_start().starts_with('#')).find_map(|line| {
        let mut fields = line.split_whitespace();
        let device = fields.next()?;
        (fields.next()? == "/").then(|| device.strip_prefix("UUID=")).flatten()
            .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
            .map(|id| format!("root:{id}"))
    })
}

fn machine_identity() -> io::Result<String> {
    let persistent_root = fs::read_to_string("/proc/mounts").is_ok_and(|mounts| mounts.lines().any(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        fields.len() > 2 && fields[1] == "/" && !matches!(fields[2], "overlay" | "squashfs" | "tmpfs")
    }));
    // Preferir la UUID de la instalación: sigue siendo la misma si una
    // actualización futura introduce machine-id en un sistema antiguo.
    if persistent_root && let Ok(fstab) = fs::read_to_string("/etc/fstab")
        && let Some(id) = root_identity(&fstab) { return Ok(id); }
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(id) = fs::read_to_string(path)
            && id.trim().len() == 32 && id.trim().chars().all(|c| c.is_ascii_hexdigit())
        { return Ok(format!("machine:{}", id.trim())); }
    }
    // Sin identidad persistente solo se pueden reconocer cerrojos del arranque
    // actual; nunca adivinar que un cerrojo antiguo pertenece a este equipo.
    Ok(format!("boot:{}", fs::read_to_string("/proc/sys/kernel/random/boot_id")?.trim()))
}

impl Launch {
    pub fn prepare(home: &Path, state: &Path) -> io::Result<Self> {
        Self::prepare_at(home, state, Path::new("/proc"), machine_identity()?, unsafe { libc::getuid() })
    }

    fn prepare_at(home: &Path, state: &Path, proc: &Path, machine: String, uid: u32) -> io::Result<Self> {
        if machine.is_empty() { return Err(io::Error::other("falta la identidad del equipo")); }
        fs::create_dir_all(state)?;
        let startup = OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW).open(state.join("orca-launch.lock"))?;
        startup.lock()?;
        let this = Self {
            lock: home.join(".config/orca/orcad.lock"), owner: state.join("orca-lock-owner.json"),
            proc: proc.into(), machine, boot: fs::read_to_string(proc.join("sys/kernel/random/boot_id"))?.trim().into(),
            namespace: namespace(&proc.join("self/ns/pid"))?, uid, startup,
        };
        this.recover()?;
        Ok(this)
    }

    fn read_lock(&self) -> io::Result<Option<(Identity, Vec<u8>)>> {
        let raw = match bytes(&self.lock) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let Ok(lock) = serde_json::from_slice::<Identity>(&raw) else { return Ok(None) };
        let metadata = match fs::symlink_metadata(&self.lock) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if metadata.uid() != self.uid || lock.identity != self.uid.to_string()
            || lock.role != "desktop" || lock.pid == 0 || lock.boot_id.is_empty()
            || lock.nonce.is_empty() || lock.linux_start_ticks.parse::<u64>().is_err()
            || !lock.linux_pid_ns.strip_prefix('[').and_then(|s| s.strip_suffix(']')).is_some_and(|s| s.parse::<u64>().is_ok())
        { return Ok(None); }
        Ok(Some((lock, raw)))
    }

    fn namespace_alive(&self, wanted: &str) -> io::Result<bool> {
        for entry in fs::read_dir(&self.proc)? {
            let entry = entry?;
            if entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()).is_none() { continue; }
            let metadata = match entry.metadata() {
                Ok(m) => m, Err(e) if e.kind() == io::ErrorKind::NotFound => continue, Err(e) => return Err(e),
            };
            if metadata.uid() != self.uid { continue; }
            match namespace(&entry.path().join("ns/pid")) {
                Ok(ns) if ns == wanted => return Ok(true),
                Ok(_) => {},
                Err(e) if e.kind() == io::ErrorKind::NotFound => {},
                Err(e) => {
                    // Algunos agentes impiden leer su namespace. NSpid con un
                    // solo nivel demuestra que están en el del lanzador, no en
                    // el contenedor anidado cuyo cerrojo estamos comprobando.
                    let status = match fs::read_to_string(entry.path().join("status")) {
                        Ok(status) => status,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    };
                    let outer = status.lines().find_map(|s| s.strip_prefix("NSpid:"))
                        .is_some_and(|s| s.split_whitespace().count() == 1);
                    if !outer || wanted == self.namespace { return Err(e); }
                }
            }
        }
        Ok(false)
    }

    fn recover(&self) -> io::Result<bool> {
        let Some((lock, raw)) = self.read_lock()? else { return Ok(false) };
        let owner = bytes(&self.owner).ok().and_then(|raw| serde_json::from_slice::<Owner>(&raw).ok());
        let recorded = owner.as_ref().is_some_and(|o| o.machine == self.machine && o.lock == lock);
        // Un cerrojo de otro arranque sin registro propio puede pertenecer a
        // otro equipo con la carpeta compartida. Nunca se reclama a ciegas.
        if lock.boot_id != self.boot && !recorded { return Ok(false); }
        if lock.boot_id == self.boot {
            if owner.as_ref().is_some_and(|o| o.machine == self.machine && o.lock == lock && o.launcher_namespace != self.namespace) {
                return Ok(false);
            }
            if self.namespace_alive(&lock.linux_pid_ns)? { return Ok(false); }
        }
        // Releer antes de mover: si otra ejecución lo cambió, se conserva.
        match bytes(&self.lock) {
            Ok(current) if current == raw => {},
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        fs::rename(&self.lock, self.lock.with_file_name(format!("orcad.lock.stale-cairn-{stamp}")))?;
        eprintln!("{{\"orca\":\"recovered-stale-lock\"}}");
        Ok(true)
    }

    fn remember(&self) -> io::Result<bool> {
        let Some((lock, _)) = self.read_lock()? else { return Ok(false) };
        if lock.boot_id != self.boot || !self.namespace_alive(&lock.linux_pid_ns)? { return Ok(false); }
        let record = Owner { machine: self.machine.clone(), launcher_namespace: self.namespace.clone(), lock };
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let temporary = self.owner.with_extension(format!("{stamp}.new"));
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        file.write_all(&serde_json::to_vec(&record)?)?;
        file.sync_all()?;
        fs::rename(temporary, &self.owner)?;
        File::open(self.owner.parent().unwrap())?.sync_all()?;
        Ok(true)
    }

    pub fn wait(self, child: &mut Child) -> io::Result<ExitStatus> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait()? { return Ok(status); }
            match self.remember() {
                Ok(true) => break,
                Ok(false) => {},
                Err(e) => { eprintln!("{{\"orca\":\"record-lock\",\"error\":{:?}}}", e.to_string()); break; }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // La segunda apertura no queda esperando a que se cierre la primera.
        self.startup.unlock()?;
        child.wait()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, sync::atomic::{AtomicU64, Ordering}};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture { root: PathBuf }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("cairn-orca-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(root.join("home/.config/orca")).unwrap();
            fs::create_dir_all(root.join("proc/sys/kernel/random")).unwrap();
            fs::create_dir_all(root.join("proc/self/ns")).unwrap();
            fs::write(root.join("proc/sys/kernel/random/boot_id"), "boot-one").unwrap();
            symlink("pid:[1]", root.join("proc/self/ns/pid")).unwrap();
            Self { root }
        }
        fn lock(&self) -> PathBuf { self.root.join("home/.config/orca/orcad.lock") }
        fn identity(&self) -> Identity {
            Identity { pid: 2, boot_id: "boot-one".into(), linux_pid_ns: "[20]".into(), linux_start_ticks: "100".into(), identity: unsafe { libc::getuid() }.to_string(), nonce: "first-lock".into(), role: "desktop".into() }
        }
        fn write(&self, identity: &Identity) { fs::write(self.lock(), serde_json::to_vec(identity).unwrap()).unwrap(); }
        fn launch(&self, machine: &str) -> io::Result<Launch> {
            Launch::prepare_at(&self.root.join("home"), &self.root.join("state"), &self.root.join("proc"), machine.into(), unsafe { libc::getuid() })
        }
        fn process(&self) {
            fs::create_dir_all(self.root.join("proc/42/ns")).unwrap();
            symlink("pid:[20]", self.root.join("proc/42/ns/pid")).unwrap();
        }
        fn next_boot(&self) {
            fs::remove_dir_all(self.root.join("proc/42")).unwrap();
            fs::write(self.root.join("proc/sys/kernel/random/boot_id"), "boot-two").unwrap();
        }
    }
    impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }

    #[test]
    fn installed_root_uuid_is_an_identity_when_machine_id_is_absent() {
        assert_eq!(root_identity("# UUID=bad / ext4\nUUID=12ab-34cd / ext4 defaults 0 1\n"), Some("root:12ab-34cd".into()));
        assert_eq!(root_identity("/dev/sda / ext4 defaults 0 1\n"), None);
        assert_eq!(root_identity("UUID=1234 /home ext4 defaults 0 2\n"), None);
    }

    #[test]
    fn recovers_a_dead_container_without_deleting_the_lock_contents() {
        let f = Fixture::new(); f.write(&f.identity());
        let before = fs::read(f.lock()).unwrap();
        let _launch = f.launch("machine-one").unwrap();
        assert!(!f.lock().exists());
        let backup = fs::read_dir(f.lock().parent().unwrap()).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read(backup).unwrap(), before);
    }

    #[test]
    fn never_reclaims_a_live_namespace() {
        let f = Fixture::new(); f.write(&f.identity()); f.process();
        let _launch = f.launch("machine-one").unwrap();
        assert!(f.lock().exists());
    }

    #[test]
    fn recognizes_its_observed_owner_after_a_reboot() {
        let f = Fixture::new(); f.write(&f.identity()); f.process();
        { let launch = f.launch("machine-one").unwrap(); assert!(launch.remember().unwrap()); }
        f.next_boot();
        let _launch = f.launch("machine-one").unwrap();
        assert!(!f.lock().exists());
    }

    #[test]
    fn does_not_guess_the_owner_of_a_lock_from_another_boot() {
        let f = Fixture::new(); let mut lock = f.identity(); lock.boot_id = "unknown-boot".into(); f.write(&lock);
        let _launch = f.launch("machine-one").unwrap();
        assert!(f.lock().exists());
    }

    #[test]
    fn does_not_reclaim_another_machine_or_a_replaced_lock() {
        for change_nonce in [false, true] {
            let f = Fixture::new(); f.write(&f.identity()); f.process();
            { let launch = f.launch("machine-one").unwrap(); assert!(launch.remember().unwrap()); }
            f.next_boot();
            if change_nonce {
                let mut lock = f.identity(); lock.nonce = "new-owner".into(); f.write(&lock);
            }
            let _launch = f.launch(if change_nonce { "machine-one" } else { "machine-two" }).unwrap();
            assert!(f.lock().exists());
        }
    }

    #[test]
    fn preserves_unknown_formats_and_other_user_identities() {
        let f = Fixture::new(); fs::write(f.lock(), "unknown").unwrap();
        { let _launch = f.launch("machine-one").unwrap(); }
        assert_eq!(fs::read_to_string(f.lock()).unwrap(), "unknown");
        let mut lock = f.identity(); lock.identity = "another-user".into(); f.write(&lock);
        let _launch = f.launch("machine-one").unwrap();
        assert!(f.lock().exists());
    }

    #[test]
    fn refuses_symlinks_instead_of_following_them() {
        let f = Fixture::new(); let target = f.root.join("important"); fs::write(&target, "keep").unwrap();
        symlink(&target, f.lock()).unwrap();
        assert!(f.launch("machine-one").is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "keep");
    }
}
