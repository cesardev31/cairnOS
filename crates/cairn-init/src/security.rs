//! Conjuntos de capacidades y NoNewPrivs para procesos supervisados.
use crate::linux::call;
pub(crate) fn restrict(keep: u64, file_limit: u64, open_files: u64) -> bool {
    for (resource, maximum) in [(1, file_limit), (7, open_files), (9, 64 * 1024 * 1024), (4, 0)] {
        if !limit(resource, maximum) {
            return false;
        }
    }
    // Bounding set, permitted/effective/inheritable y ambient limitados por unidad.
    for cap in 0..64 {
        if keep & (1u64 << cap) == 0 {
            let rc = call(157, [24, cap, 0, 0, 0, 0]);
            if rc < 0 && rc != -22 {
                return false;
            }
        }
    }
    if call(157, [28, 3, 0, 0, 0, 0]) < 0 {
        return false;
    } // NOROOT y bloqueo
    let header = [0x20080522u32, 0];
    let data = [
        keep as u32,
        keep as u32,
        keep as u32,
        (keep >> 32) as u32,
        (keep >> 32) as u32,
        (keep >> 32) as u32,
    ];
    if call(
        126,
        [header.as_ptr() as usize, data.as_ptr() as usize, 0, 0, 0, 0],
    ) < 0
    {
        return false;
    }
    for cap in 0..64 {
        if keep & (1u64 << cap) != 0 && call(157, [47, 2, cap, 0, 0, 0]) < 0 {
            return false;
        }
    }
    if call(157, [38, 1, 0, 0, 0, 0]) < 0 {
        return false;
    } // NoNewPrivs
    true
}

pub(crate) fn limit(resource: usize, maximum: u64) -> bool {
    let values = [maximum, maximum];
    call(160, [resource, values.as_ptr() as usize, 0, 0, 0, 0]) == 0
}
