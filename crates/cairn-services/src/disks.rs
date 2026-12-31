//! Discos adicionales de /etc/fstab. El init solo monta la raíz; aquí se montan al
//! arrancar los que llevan `nofail`: un disco que falta o falla no detiene el sistema.
//! La ESP no lo lleva: la monta `cairn-boot` solo cuando la necesita.
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Un disco puede aparecer después que la raíz (USB, SATA lento).
const WAIT: Duration = Duration::from_secs(20);

/// Carpetas que hay que montar, en el orden del archivo.
fn targets(fstab: &str) -> Vec<String> {
    fstab
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (source, target) = (fields.next()?, fields.next()?);
            let mut options = fields.nth(1)?.split(',');
            let wanted = options.clone().any(|o| o == "nofail") && !options.any(|o| o == "noauto");
            (wanted && !source.starts_with('#') && target.starts_with('/') && target != "/").then(|| unescape(target))
        })
        .collect()
}

/// fstab y mountinfo escriben los espacios como `\040`.
fn unescape(text: &str) -> String {
    text.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\")
}

fn mounted(mountinfo: &str, target: &str) -> bool {
    mountinfo.lines().filter_map(|line| line.split(' ').nth(4)).any(|at| unescape(at) == target)
}

fn is_mounted(target: &str) -> bool {
    mounted(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(), target)
}

fn extra_disks() -> Vec<String> {
    targets(&fs::read_to_string("/etc/fstab").unwrap_or_default())
}

pub fn mount_all() {
    let mut pending = extra_disks();
    pending.retain(|target| !is_mounted(target)); // El gestor se relanzó.
    let limit = Instant::now() + WAIT;
    while !pending.is_empty() {
        let last = Instant::now() >= limit;
        pending.retain(|target| {
            // Con `nofail`, `mount` termina bien aunque el disco no exista: se mira si quedó montado.
            let _ = fs::create_dir_all(target);
            let _ = Command::new("/usr/bin/mount")
                .args(["--target", target])
                .env_clear()
                .stdin(Stdio::null())
                .stderr(if last { Stdio::inherit() } else { Stdio::null() })
                .status();
            let done = is_mounted(target);
            if done {
                println!("CAIRN_DISK_MOUNTED {target}");
            } else if last {
                println!("CAIRN_DISK_MISSING {target}");
            }
            !done
        });
        if last {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Al apagar: el disco queda limpio en cuanto termina el último programa que lo usa.
pub fn unmount_all() {
    for target in extra_disks().iter().rev().filter(|target| is_mounted(target)) {
        let Ok(path) = std::ffi::CString::new(target.as_str()) else { continue };
        if unsafe { libc::umount2(path.as_ptr(), libc::MNT_DETACH) } == 0 {
            println!("CAIRN_DISK_UNMOUNTED {target}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_extra_disks_marked_nofail() {
        let fstab = "# UUID=0 /no ext4 nofail 0 0\n\
                     UUID=1 / ext4 defaults,nofail 0 1\n\
                     UUID=2 /boot/efi vfat umask=0077 0 2\n\
                     UUID=3 /mnt/juegos ext4 defaults,nofail 0 2\n\
                     UUID=4 /mnt/a\\040mano ext4 nofail,noauto 0 0\n\
                     UUID=5 /mnt/mis\\040cosas ext4 nofail\n\
                     UUID=6 none swap nofail 0 0\n\
                     incompleta\n";
        assert_eq!(targets(fstab), ["/mnt/juegos", "/mnt/mis cosas"]);
    }

    #[test]
    fn recognises_what_is_mounted() {
        let info = "36 35 8:2 / /mnt/mis\\040cosas rw,noatime master:1 - ext4 /dev/sda2 rw\n";
        assert!(mounted(info, "/mnt/mis cosas"));
        assert!(!mounted(info, "/mnt/mis"));
    }
}
