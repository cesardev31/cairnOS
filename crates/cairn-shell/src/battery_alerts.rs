//! Avisos de batería en la isla: solo cuando algo cambia. Conectar o quitar
//! el cargador, cruzar el 20, el 10 o el 5 % y terminar de cargar. Cada nivel
//! avisa una vez; no vuelve a avisar hasta cargar por encima del 25 %.

use crate::controls::{duration, Battery};
use crate::i18n::{tr, trf};

/// Niveles de aviso sin cargador, del más alto al más bajo.
const LEVELS: [u8; 3] = [20, 10, 5];
/// Hay que cargar por encima de esto para que los niveles vuelvan a avisar.
const REARM: u8 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerTone {
    Charging,
    Unplugged,
    Full,
    Low,
    Critical,
}

impl PowerTone {
    /// Icono de Lucide para la isla.
    pub fn icon(self) -> &'static str {
        match self {
            PowerTone::Charging => "BatteryCharging",
            _ => "BatteryFull",
        }
    }

    /// Segundos visibles: lo crítico se queda más.
    pub fn secs(self) -> f32 {
        match self {
            PowerTone::Critical => 6.0,
            PowerTone::Low => 4.0,
            _ => 3.0,
        }
    }
}

#[derive(Debug, Default)]
pub struct BatteryAlerts {
    /// Enchufado y lleno en la última lectura (`None` antes de la primera).
    last: Option<(bool, bool)>,
    /// Nivel más bajo ya avisado (0: ninguno).
    warned: u8,
}

impl BatteryAlerts {
    /// Mira la lectura nueva y devuelve el aviso que toca, si alguno.
    pub fn update(&mut self, b: Battery) -> Option<(PowerTone, String)> {
        let plugged = b.charging || b.full;
        let full = b.full || (plugged && b.percent >= 100);
        let last = self.last.replace((plugged, full));
        if plugged && b.percent >= REARM {
            self.warned = 0;
        }
        match last {
            Some((was_plugged, _)) if was_plugged != plugged => {
                return Some(if plugged {
                    (PowerTone::Charging, trf("Cargando · {} %", &[&b.percent]))
                } else {
                    let text = match b.minutes {
                        Some(m) => trf("Con batería · {} % · quedan {}", &[&b.percent, &duration(m)]),
                        None => trf("Con batería · {} %", &[&b.percent]),
                    };
                    // Al quitarlo ya por debajo de un nivel, ese nivel cuenta como avisado.
                    if let Some(level) = self.level(b.percent) {
                        self.warned = level;
                    }
                    (PowerTone::Unplugged, text)
                });
            }
            // Al arrancar ya lleno no se anuncia.
            Some((_, was_full)) if full && !was_full => return Some((PowerTone::Full, tr("Batería cargada").into())),
            _ => {}
        }
        if plugged {
            return None;
        }
        let level = self.level(b.percent)?;
        self.warned = level;
        Some(if level <= 10 {
            (PowerTone::Critical, trf("Batería muy baja · {} % · conecta el cargador", &[&b.percent]))
        } else {
            (PowerTone::Low, trf("Batería baja · {} %", &[&b.percent]))
        })
    }

    /// Nivel cruzado que aún no se ha avisado.
    fn level(&self, percent: u8) -> Option<u8> {
        LEVELS.iter().rev().copied().find(|&l| percent <= l).filter(|&l| self.warned == 0 || l < self.warned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(percent: u8, charging: bool) -> Battery {
        Battery { percent, charging, full: false, minutes: None }
    }

    fn tone(a: &mut BatteryAlerts, b: Battery) -> Option<PowerTone> {
        a.update(b).map(|(t, _)| t)
    }

    #[test]
    fn avisa_al_conectar_y_desconectar() {
        let mut a = BatteryAlerts::default();
        assert_eq!(tone(&mut a, bat(64, false)), None);
        assert_eq!(tone(&mut a, bat(64, false)), None);
        assert_eq!(tone(&mut a, bat(64, true)), Some(PowerTone::Charging));
        assert_eq!(tone(&mut a, bat(65, true)), None);
        assert_eq!(tone(&mut a, bat(65, false)), Some(PowerTone::Unplugged));
    }

    #[test]
    fn cada_nivel_avisa_una_vez() {
        let mut a = BatteryAlerts::default();
        tone(&mut a, bat(22, false));
        assert_eq!(tone(&mut a, bat(20, false)), Some(PowerTone::Low));
        assert_eq!(tone(&mut a, bat(19, false)), None);
        // Conectar y quitar en el mismo nivel no repite el aviso.
        assert_eq!(tone(&mut a, bat(19, true)), Some(PowerTone::Charging));
        assert_eq!(tone(&mut a, bat(19, false)), Some(PowerTone::Unplugged));
        assert_eq!(tone(&mut a, bat(18, false)), None);
        assert_eq!(tone(&mut a, bat(10, false)), Some(PowerTone::Critical));
        assert_eq!(tone(&mut a, bat(7, false)), None);
        assert_eq!(tone(&mut a, bat(5, false)), Some(PowerTone::Critical));
        assert_eq!(tone(&mut a, bat(3, false)), None);
    }

    #[test]
    fn cargar_vuelve_a_armar_los_niveles() {
        let mut a = BatteryAlerts::default();
        tone(&mut a, bat(21, false));
        assert_eq!(tone(&mut a, bat(20, false)), Some(PowerTone::Low));
        tone(&mut a, bat(20, true));
        tone(&mut a, bat(30, true));
        tone(&mut a, bat(30, false));
        assert_eq!(tone(&mut a, bat(20, false)), Some(PowerTone::Low));
    }

    #[test]
    fn al_iniciar_sesion_con_poca_bateria_avisa() {
        let mut a = BatteryAlerts::default();
        assert_eq!(tone(&mut a, bat(8, false)), Some(PowerTone::Critical));
        assert_eq!(tone(&mut a, bat(8, false)), None);
    }

    #[test]
    fn avisa_al_terminar_de_cargar_pero_no_al_arrancar_lleno() {
        let mut a = BatteryAlerts::default();
        let full = Battery { percent: 100, charging: false, full: true, minutes: None };
        assert_eq!(tone(&mut a, full), None);
        let mut a = BatteryAlerts::default();
        tone(&mut a, bat(99, true));
        assert_eq!(tone(&mut a, full), Some(PowerTone::Full));
        assert_eq!(tone(&mut a, full), None);
    }

    #[test]
    fn quitar_el_cargador_en_bajo_no_avisa_dos_veces() {
        let mut a = BatteryAlerts::default();
        tone(&mut a, bat(15, true));
        assert_eq!(tone(&mut a, bat(15, false)), Some(PowerTone::Unplugged));
        assert_eq!(tone(&mut a, bat(14, false)), None);
        assert_eq!(tone(&mut a, bat(10, false)), Some(PowerTone::Critical));
    }
}
