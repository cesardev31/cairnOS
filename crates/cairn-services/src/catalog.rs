//! Qué servicios conoce CairnOS y quién los pide.
//!
//! Un servicio se activa cuando una cuenta de administrador (grupo `wheel`, que ya
//! puede ser root con `sudo`) tiene instalado con `cairn` el programa que lo trae.
//! Lo que se ejecuta es siempre el binario firmado del almacén `/nix/store`, nunca
//! algo de la carpeta de la cuenta.

pub struct Kind {
    /// Nombre del servicio y del programa de `cairn` que lo trae.
    pub name: &'static str,
    /// Binario del paquete que hace de servicio.
    pub binary: &'static str,
    pub args: &'static [&'static str],
    /// Archivo que aparece cuando el servicio ya atiende.
    pub ready: &'static str,
    /// Archivos de una ejecución anterior que estorban al arrancar.
    pub stale: &'static [&'static str],
}

pub const KINDS: &[Kind] = &[Kind {
    name: "docker",
    binary: "bin/dockerd",
    // `wheel`: quien puede usar Docker es quien ya puede ser root. El estado de
    // ejecución va a /run (en memoria): /var/run es una carpeta del disco y un pid
    // viejo tras reiniciar haría creer a dockerd que ya está en marcha.
    args: &[
        "--group",
        "wheel",
        "--exec-root",
        "/run/docker",
        "--pidfile",
        "/run/docker.pid",
        "-H",
        "unix:///var/run/docker.sock",
    ],
    ready: "/var/run/docker.sock",
    stale: &["/var/run/docker.sock", "/run/docker.pid"],
}];

/// Carpetas personales de las cuentas del grupo `wheel`, por orden de uid.
pub fn admins(group: &str, passwd: &str) -> Vec<String> {
    let members: Vec<&str> = group
        .lines()
        .find_map(|l| l.strip_prefix("wheel:"))
        .and_then(|rest| rest.splitn(3, ':').nth(2))
        .map(|list| list.split(',').filter(|m| !m.is_empty()).collect())
        .unwrap_or_default();
    let mut homes: Vec<(u32, String)> = passwd
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let [name, _, uid, _, _, home, ..] = fields.as_slice() else { return None };
            let uid: u32 = uid.parse().ok()?;
            (uid >= 1000 && members.contains(name) && home.starts_with('/')).then(|| (uid, home.to_string()))
        })
        .collect();
    homes.sort();
    homes.into_iter().map(|(_, home)| home).collect()
}

/// Rutas del almacén con las que está instalado `program` según un manifiesto de
/// `cairn` (`nombre versión ruta…`). Solo se aceptan paquetes de `/nix/store`.
pub fn paths(manifest: &str, program: &str) -> Vec<String> {
    manifest
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            (words.next()? == program).then_some(())?;
            words.next()?;
            Some(words.filter(|p| store_path(p)).map(str::to_owned).collect::<Vec<_>>())
        })
        .flatten()
        .collect()
}

/// `/nix/store/<hash>-<nombre>` sin más componentes ni trucos de ruta.
pub fn store_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix("/nix/store/") else { return false };
    name.len() > 33
        && name.as_bytes()[32] == b'-'
        && name[..32].bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-._?=".contains(&b))
        && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCKER: &str = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-docker-29.10.1";

    #[test]
    fn solo_administradores() {
        let group = "root:x:0:\nwheel:x:10:ana,luis\nseat:x:30:ana,eva\n";
        let passwd = "root:x:0:0::/root:/bin/sh\nana:x:1000:1000::/home/ana:/bin/zsh\n\
                      eva:x:1002:1002::/home/eva:/bin/zsh\nluis:x:1001:1001::/home/luis:/bin/zsh\n";
        assert_eq!(admins(group, passwd), ["/home/ana", "/home/luis"]);
        assert!(admins("wheel:x:10:\n", passwd).is_empty());
    }

    #[test]
    fn rutas_del_almacen() {
        let manifest = format!("jq 1.7 /nix/store/aaaa\ndocker 29.10.1 {DOCKER} /tmp/x /nix/store/../etc\n");
        assert_eq!(paths(&manifest, "docker"), [DOCKER]);
        assert!(paths(&manifest, "dockerd").is_empty());
        assert!(!store_path("/nix/store/0123456789abcdfghijklmnpqrsvwxyz-a/../../etc"));
        assert!(!store_path("/nix/store/short-x"));
    }
}
