//! Unidades declarativas: añadir un servicio no cambia el bucle del supervisor.
use crate::linux::{call, number, save};
use crate::{fail, process, write};
use core::ffi::CStr;
use core::sync::atomic::{AtomicIsize, Ordering};

pub(crate) struct Unit {
    pub group: u32,
    pub name: &'static [u8],
    pub pid_file: &'static CStr,
    pub program: &'static CStr,
    pub condition: Option<&'static CStr>,
    pub args: &'static [&'static CStr],
    pub capabilities: u64,
    pub file_limit: u64,
    /// Archivos abiertos a la vez (RLIMIT_NOFILE). Al llegar al tope el servicio deja de
    /// aceptar conexiones y quien le habla se queda esperando: va según a cuántos atiende.
    pub open_files: u64,
    pub restart_limit: u8,
    pub restart_delay_ms: i64,
    /// Espacio de montaje propio con /sys escribible (udev escribe en uevent).
    pub writable_sysfs: bool,
    /// Root sin confinar (`capabilities`, `file_limit` y `open_files` no cuentan).
    pub full: bool,
}

/// Para los servicios que atienden a unos pocos.
const OPEN_FILES: u64 = 64;

const CAP_CHOWN: u64 = 1 << 0;
const CAP_KILL: u64 = 1 << 5;
const CAP_DAC_OVERRIDE: u64 = 1 << 1;
const CAP_FOWNER: u64 = 1 << 3;
const CAP_SETGID: u64 = 1 << 6;
const CAP_SETUID: u64 = 1 << 7;
const CAP_SYS_ADMIN: u64 = 1 << 21;
const CAP_SYS_TTY_CONFIG: u64 = 1 << 26;
const CAP_MKNOD: u64 = 1 << 27;
const CAP_NET_BIND_SERVICE: u64 = 1 << 10;
const CAP_NET_ADMIN: u64 = 1 << 12;
const CAP_NET_RAW: u64 = 1 << 13;
const CAP_SYS_TIME: u64 = 1 << 25;
const CAP_SYSLOG: u64 = 1 << 34;

pub(crate) const UNITS: &[Unit] = &[
    // Canal de desarrollo opcional: no escucha sin el token instalado expresamente.
    Unit {
        group: 26,
        name: b"devsync",
        pid_file: c"/run/cairn/devsync.pid",
        program: c"/usr/bin/cairn-devsync",
        condition: Some(c"/etc/cairn/devsync.token"),
        args: &[c"cairn-devsync", c"--serve", c"--listen", c"0.0.0.0:7823"],
        capabilities: CAP_DAC_OVERRIDE | CAP_FOWNER | CAP_KILL | CAP_CHOWN,
        file_limit: 128 * 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 3,
        restart_delay_ms: 1000,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"bootstatus",
        pid_file: c"/run/cairn/bootstatus.pid",
        program: c"/usr/bin/cairn-boot",
        condition: Some(c"/usr/bin/cairn-boot"),
        args: &[c"cairn-boot", c"mark-good"],
        capabilities: CAP_SYS_ADMIN | CAP_DAC_OVERRIDE | CAP_FOWNER,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        // Una sola ejecución: registrar el arranque correcto no se reintenta.
        restart_limit: 0,
        restart_delay_ms: 0,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"installer",
        pid_file: c"/run/cairn/installer.pid",
        program: c"/usr/bin/cairn-installer",
        condition: Some(c"/usr/share/cairnos/installer/manifest.json"),
        args: &[c"cairn-installer"],
        capabilities: CAP_SYS_ADMIN | CAP_DAC_OVERRIDE | CAP_CHOWN | CAP_FOWNER,
        file_limit: 64 * 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 2,
        restart_delay_ms: 500,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"logd",
        pid_file: c"/run/cairn/logd.pid",
        program: c"/usr/bin/cairn-logd",
        condition: None,
        args: &[c"cairn-logd"],
        capabilities: 0,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"kernel-log",
        pid_file: c"/run/cairn/kernel-log.pid",
        program: c"/usr/bin/cairn-logd",
        condition: None,
        args: &[c"cairn-logd", c"--kernel"],
        capabilities: CAP_SYSLOG,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"dhcp",
        pid_file: c"/run/cairn/dhcp.pid",
        program: c"/usr/bin/dhcpcd",
        condition: None,
        // Todas las interfaces de red, en primer plano y sin pedir el nombre del equipo.
        args: &[c"dhcpcd", c"-B", c"-f", c"/etc/dhcpcd.conf"],
        // Raw/BPF para el descubrimiento, puerto 68 para renovar y netlink para rutas.
        capabilities: CAP_NET_ADMIN | CAP_NET_RAW | CAP_NET_BIND_SERVICE,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"wifi",
        pid_file: c"/run/cairn/wifi.pid",
        program: c"/usr/bin/cairn-wifi",
        condition: Some(c"/usr/bin/cairn-wifi"),
        args: &[c"cairn-wifi"],
        // Las hereda `wpa_supplicant`: configurar la radio y negociar las claves.
        capabilities: CAP_NET_ADMIN | CAP_NET_RAW,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 500,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"timesync",
        pid_file: c"/run/cairn/timesync.pid",
        program: c"/usr/bin/cairn-timesync",
        condition: None,
        args: &[c"cairn-timesync", c"time.cloudflare.com", c"pool.ntp.org"],
        capabilities: CAP_SYS_TIME,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
        full: false,
    },
    Unit {
        group: 0,
        name: b"devices",
        pid_file: c"/run/cairn/devices.pid",
        program: c"/bin/sh",
        condition: Some(c"/usr/sbin/udevd"),
        args: &[c"sh", c"/etc/cairn/device-service.sh"],
        // udevd reparte eventos a sus workers por netlink, que exige CAP_NET_ADMIN.
        capabilities: CAP_CHOWN
            | CAP_DAC_OVERRIDE
            | CAP_FOWNER
            | CAP_SYS_ADMIN
            | CAP_MKNOD
            | CAP_NET_ADMIN,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 3,
        restart_delay_ms: 500,
        writable_sysfs: true,
        full: false,
    },
    Unit {
        group: 0,
        name: b"power",
        pid_file: c"/run/cairn/power.pid",
        program: c"/usr/bin/cairn-power",
        condition: Some(c"/usr/bin/cairn-power"),
        args: &[c"cairn-power"],
        // Los controles de /sys son de root: no necesita ninguna capacidad.
        capabilities: 0,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: true,
        full: false,
    },
    Unit {
        group: 0,
        name: b"seat",
        pid_file: c"/run/cairn/seat.pid",
        program: c"/usr/bin/seatd",
        condition: Some(c"/usr/bin/seatd"),
        args: &[c"seatd", c"-g", c"seat"],
        capabilities: CAP_CHOWN
            | CAP_DAC_OVERRIDE
            | CAP_FOWNER
            | CAP_SYS_ADMIN
            | CAP_SYS_TTY_CONFIG,
        file_limit: 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 3,
        restart_delay_ms: 500,
        writable_sysfs: false,
        full: false,
    },
    // Bus D-Bus del sistema: dbus-daemon abre su socket como root y baja a `messagebus`.
    Unit {
        group: 0,
        name: b"system-bus",
        pid_file: c"/run/cairn/system-bus.pid",
        program: c"/bin/sh",
        condition: Some(c"/usr/bin/dbus-daemon"),
        args: &[c"sh", c"/etc/cairn/system-bus.sh"],
        capabilities: CAP_SETUID | CAP_SETGID | CAP_CHOWN | CAP_DAC_OVERRIDE,
        file_limit: 1024 * 1024,
        // Gasta cuatro por conexión y lo usa cada programa con ventana, sonido o mandos.
        open_files: 16384,
        restart_limit: 5,
        restart_delay_ms: 500,
        writable_sysfs: false,
        full: false,
    },
    // Bluetooth: los mismos permisos que da su unidad de systemd, y /sys escribible
    // para volver a enlazar el adaptador cuando ya se puede leer su firmware.
    Unit {
        group: 0,
        name: b"bluetooth",
        pid_file: c"/run/cairn/bluetooth.pid",
        program: c"/bin/sh",
        condition: Some(c"/usr/lib/bluetooth/bluetoothd"),
        args: &[c"sh", c"/etc/cairn/bluetooth-service.sh"],
        capabilities: CAP_NET_ADMIN | CAP_NET_BIND_SERVICE,
        file_limit: 1024 * 1024,
        // Varios por equipo conectado.
        open_files: 1024,
        restart_limit: 5,
        restart_delay_ms: 1000,
        writable_sysfs: true,
        full: false,
    },
    // OpenSSH opcional: instalar el servidor no abre conexiones por sí solo.
    // Necesita root completo para cambiar de cuenta y permitir sudo en la sesión.
    Unit {
        group: 0,
        name: b"ssh",
        pid_file: c"/run/cairn/ssh.pid",
        program: c"/bin/sh",
        condition: Some(c"/etc/cairn/ssh.enabled"),
        args: &[c"sh", c"/etc/cairn/ssh-service.sh"],
        capabilities: 0,
        file_limit: 0,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 1000,
        writable_sysfs: false,
        full: true,
    },
    // Mira solo si hay versión nueva de CairnOS y lo deja en /run/cairn-updates
    // para el escritorio de cada cuenta. Solo lee: no instala nada.
    Unit {
        group: 0,
        name: b"updates",
        pid_file: c"/run/cairn/updates.pid",
        program: c"/usr/bin/cairn",
        condition: Some(c"/usr/bin/cairn"),
        args: &[c"cairn", c"system", c"--watch"],
        capabilities: 0,
        // Límite de tamaño de archivo (RLIMIT_FSIZE): cabe la lista del repositorio.
        file_limit: 64 * 1024 * 1024,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 1000,
        writable_sysfs: false,
        full: false,
    },
    // Servicios opcionales que traen los programas instalados (Docker). Los arranca,
    // vigila y confina `cairn-services`; necesita root completo para dárselo a quien
    // lo requiere, como los contenedores.
    Unit {
        group: 0,
        name: b"services",
        pid_file: c"/run/cairn/services.pid",
        program: c"/usr/bin/cairn-services",
        condition: Some(c"/usr/bin/cairn-services"),
        args: &[c"cairn-services"],
        capabilities: 0,
        file_limit: 0,
        open_files: OPEN_FILES,
        restart_limit: 5,
        restart_delay_ms: 500,
        writable_sysfs: false,
        full: true,
    },
];
pub(crate) const COUNT: usize = UNITS.len();
static PIDS: [AtomicIsize; COUNT] = [const { AtomicIsize::new(-1) }; COUNT];

pub(crate) fn pid(index: usize) -> isize {
    PIDS[index].load(Ordering::Relaxed)
}
pub(crate) fn clear(index: usize) {
    PIDS[index].store(-1, Ordering::Relaxed);
}

/// Desvincula el espacio de montaje del proceso hijo y vuelve a montar /sys
/// con escritura solo en esa copia; el resto del sistema lo sigue viendo ro.
fn writable_sysfs() -> bool {
    const CLONE_NEWNS: usize = 0x20000;
    const MS_REC_PRIVATE: usize = 0x4000 | 0x40000;
    const MS_REMOUNT_BIND: usize = 32 | 4096;
    const NOSUID_NODEV_NOEXEC: usize = 2 | 4 | 8;
    call(272, [CLONE_NEWNS, 0, 0, 0, 0, 0]) >= 0
        && call(165, [0, c"/".as_ptr() as usize, 0, MS_REC_PRIVATE, 0, 0]) >= 0
        && call(
            165,
            [
                0,
                c"/sys".as_ptr() as usize,
                0,
                MS_REMOUNT_BIND | NOSUID_NODEV_NOEXEC,
                0,
                0,
            ],
        ) >= 0
}

pub(crate) fn start(index: usize) -> isize {
    let unit = &UNITS[index];
    if let Some(condition) = unit.condition {
        let fd = crate::linux::open(condition, 0, 0);
        if fd < 0 {
            return -1;
        }
        call(3, [fd as usize, 0, 0, 0, 0, 0]);
    }
    let pid = call(57, [0; 6]);
    if pid == 0 {
        if call(106, [unit.group as usize, 0, 0, 0, 0, 0]) < 0 { process::child_exit(); }
        let mut args = [core::ptr::null(); 16];
        if unit.args.len() >= args.len() {
            process::child_exit();
        }
        for (index, arg) in unit.args.iter().enumerate() {
            args[index] = arg.as_ptr();
        }
        if unit.writable_sysfs && !writable_sysfs() {
            process::child_exit();
        }
        process::exec(
            unit.program,
            &args,
            process::Stdio::Log,
            if unit.full {
                process::Privileges::Full
            } else {
                process::Privileges::Confined(unit.capabilities, unit.file_limit, unit.open_files)
            },
        );
    }
    if pid < 0 {
        fail(b"CAIRN_SERVICE_FORK_FAILED\n");
    }
    PIDS[index].store(pid, Ordering::Relaxed);
    let mut buffer = [0u8; 24];
    save(unit.pid_file, number(pid as usize, &mut buffer), 0o600);
    write(b"CAIRN_SERVICE_STARTED ");
    write(unit.name);
    write(b"\n");
    pid
}
