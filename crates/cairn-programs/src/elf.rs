//! Lo justo de un ELF de x86_64: si es un programa y qué bibliotecas pide.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct Elf {
    /// Se puede ejecutar (tiene cargador o es estático), no es una biblioteca.
    pub program: bool,
    pub needed: Vec<String>,
}

fn number(b: &[u8], at: usize, n: usize) -> Option<u64> {
    Some(b.get(at..at.checked_add(n)?)?.iter().rev().fold(0, |v, x| v << 8 | u64::from(*x)))
}

/// ¿Programa o biblioteca de 32 bits para x86?
pub fn is_32(path: &Path) -> bool {
    let mut head = [0; 20];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[..6] == b"\x7fELF\x01\x01" && head[18] == 3
}

/// `None` si no es un ELF de 64 bits para x86_64 bien formado.
pub fn read(path: &Path) -> Option<Elf> {
    let mut file = File::open(path).ok()?;
    let mut chunk = |at: u64, len: u64| -> Option<Vec<u8>> {
        if len > 1 << 20 {
            return None;
        }
        let mut b = vec![0; len as usize];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut b).ok()?;
        Some(b)
    };
    let head = chunk(0, 64)?;
    if &head[..6] != b"\x7fELF\x02\x01" || number(&head, 18, 2)? != 62 {
        return None;
    }
    let (kind, at) = (number(&head, 16, 2)?, number(&head, 32, 8)?);
    let (each, count) = (number(&head, 54, 2)? as usize, number(&head, 56, 2)? as usize);
    if each < 56 {
        return None;
    }
    let table = chunk(at, (each * count) as u64)?;
    let mut loads = Vec::new();
    let mut dynamic = None;
    let mut interpreter = false;
    for p in table.chunks_exact(each) {
        let (offset, address, size) = (number(p, 8, 8)?, number(p, 16, 8)?, number(p, 32, 8)?);
        match number(p, 0, 4)? {
            1 => loads.push((address, offset, size)),
            2 => dynamic = Some((offset, size)),
            3 => interpreter = true,
            _ => {}
        }
    }
    let mut elf = Elf { program: interpreter || kind == 2, needed: Vec::new() };
    let Some((offset, size)) = dynamic else { return Some(elf) };
    let section = chunk(offset, size)?;
    let entries: Vec<(u64, u64)> = section
        .chunks_exact(16)
        .map_while(|e| Some((number(e, 0, 8)?, number(e, 8, 8)?)))
        .take_while(|e| e.0 != 0)
        .collect();
    let find = |tag| entries.iter().find(|e| e.0 == tag).map(|e| e.1);
    let (Some(strings), Some(length)) = (find(5), find(10)) else { return Some(elf) };
    // Un ejecutable estático-PIE tampoco lleva cargador, pero lo dice en DT_FLAGS_1.
    elf.program |= find(0x6fff_fffb).is_some_and(|f| f & 0x0800_0000 != 0);
    let offset = loads.iter().find(|(a, _, n)| strings >= *a && strings - a < *n).map(|(a, o, _)| strings - a + o)?;
    // La tabla de nombres de un navegador pasa del megabyte: se lee cada nombre suelto.
    for (_, name) in entries.iter().filter(|e| e.0 == 1 && e.1 < length) {
        let text = chunk(offset + name, 256.min(length - name))?;
        elf.needed.push(String::from_utf8_lossy(text.split(|b| *b == 0).next()?).into_owned());
    }
    Some(elf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_is_a_program_that_needs_libc() {
        let elf = read(&std::env::current_exe().unwrap()).unwrap();
        assert!(elf.program);
        assert!(elf.needed.iter().any(|n| n.starts_with("libc.")), "{:?}", elf.needed);
        assert_eq!(read(Path::new("/etc/passwd")), None);
    }
}
