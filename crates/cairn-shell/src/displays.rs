//! Varias pantallas: qué se enciende, dónde va cada una y con qué resolución.
//!
//! Lo comparten el compositor, que coloca las salidas, y Ajustes → Pantallas,
//! que lo elige. El compositor publica las pantallas conectadas en
//! `$XDG_RUNTIME_DIR/cairn-displays` (una por línea, ver [`Head::line`]) y lee lo
//! elegido de `desktop.conf` (`displays`, `display_side`, `display_primary` y
//! `display_modes`).

/// Cómo se usan varias pantallas a la vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Arrangement {
    /// Un escritorio más grande: cada pantalla muestra su parte.
    #[default]
    Extend,
    /// Todas muestran lo mismo.
    Mirror,
    /// Solo la del portátil.
    Internal,
    /// Solo las externas (portátil cerrado o proyector).
    External,
}

impl Arrangement {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Extend, "extend", "Extender"),
        (Self::Mirror, "mirror", "Duplicar"),
        (Self::External, "external", "Solo la externa"),
        (Self::Internal, "internal", "Solo la del equipo"),
    ];

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|a| a.0 == self).map_or("extend", |a| a.1)
    }

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|a| a.0 == self).map_or("", |a| a.2)
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|a| a.1 == id).map(|a| a.0)
    }

    /// Siguiente modo con la tecla de pantallas (Super + P o la tecla Fn).
    pub fn next(self) -> Self {
        match self {
            Self::Extend => Self::Mirror,
            Self::Mirror => Self::External,
            Self::External => Self::Internal,
            Self::Internal => Self::Extend,
        }
    }
}

/// Lado de la pantalla principal en el que va la otra al extender.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Right,
    Left,
    Above,
    Below,
}

impl Side {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Left, "left", "A la izquierda"),
        (Self::Right, "right", "A la derecha"),
        (Self::Above, "above", "Encima"),
        (Self::Below, "below", "Debajo"),
    ];

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|a| a.0 == self).map_or("right", |a| a.1)
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|a| a.1 == id).map(|a| a.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mode {
    pub width: i32,
    pub height: i32,
    /// Hercios × 1000, como los da DRM (59 940 = 59,94 Hz).
    pub refresh: u32,
}

impl Mode {
    pub fn text(self) -> String {
        format!("{}x{}@{}", self.width, self.height, (self.refresh + 500) / 1000)
    }

    /// `1920x1080@60`: el refresco se compara redondeado.
    pub fn parse(text: &str) -> Option<Self> {
        let (size, hz) = text.split_once('@').unwrap_or((text, "0"));
        let (w, h) = size.split_once('x')?;
        Some(Self { width: w.parse().ok()?, height: h.parse().ok()?, refresh: hz.parse::<u32>().ok()? * 1000 })
    }

    fn same(self, wanted: Mode) -> bool {
        self.width == wanted.width
            && self.height == wanted.height
            && (wanted.refresh == 0 || (self.refresh + 500) / 1000 == wanted.refresh / 1000)
    }
}

/// Una pantalla conectada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// Nombre del conector (`eDP-1`, `HDMI-A-1`, `DP-2`).
    pub connector: String,
    /// Fabricante y modelo, si la pantalla los dice.
    pub name: String,
    pub modes: Vec<Mode>,
    /// Índice del modo que la pantalla prefiere.
    pub preferred: usize,
}

impl Head {
    /// Pantalla del propio equipo (portátil, tableta).
    pub fn internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|p| self.connector.starts_with(p))
    }

    /// `conector<TAB>nombre<TAB>preferido<TAB>modo modo…`
    pub fn line(&self) -> String {
        let modes: Vec<String> = self.modes.iter().map(|m| format!("{}x{}@{}", m.width, m.height, m.refresh)).collect();
        format!("{}\t{}\t{}\t{}", self.connector, self.name.replace('\t', " "), self.preferred, modes.join(" "))
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        let connector = fields.next()?.to_string();
        let name = fields.next()?.to_string();
        let preferred = fields.next()?.parse().ok()?;
        let modes = fields
            .next()?
            .split(' ')
            .filter_map(|m| {
                let (size, hz) = m.split_once('@')?;
                let (w, h) = size.split_once('x')?;
                Some(Mode { width: w.parse().ok()?, height: h.parse().ok()?, refresh: hz.parse().ok()? })
            })
            .collect::<Vec<_>>();
        (!connector.is_empty() && !modes.is_empty()).then_some(Self { connector, name, modes, preferred })
    }

    /// Nombre para enseñar.
    pub fn label(&self) -> String {
        match (self.internal(), self.name.is_empty()) {
            (true, _) => crate::i18n::tr("Pantalla del equipo").to_string(),
            (false, false) => self.name.clone(),
            (false, true) => self.connector.clone(),
        }
    }
}

/// Lo elegido en Ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wanted {
    pub arrangement: Arrangement,
    /// Tapa del portátil cerrada: con otra pantalla conectada, solo se usan las externas.
    pub lid_closed: bool,
    pub side: Side,
    /// La principal (barra, dock e isla) es una externa.
    pub primary_external: bool,
    /// Resolución elegida por conector.
    pub modes: Vec<(String, Mode)>,
}

impl Wanted {
    pub fn from_prefs(p: &crate::preferences::Desktop) -> Self {
        Self {
            arrangement: Arrangement::parse(&p.displays).unwrap_or_default(),
            lid_closed: false,
            side: Side::parse(&p.display_side).unwrap_or_default(),
            primary_external: p.display_primary == "external",
            modes: parse_modes(&p.display_modes),
        }
    }
}

/// `HDMI-A-1=1920x1080@60,eDP-1=1920x1200@60`
pub fn parse_modes(text: &str) -> Vec<(String, Mode)> {
    text.split(',')
        .filter_map(|item| {
            let (connector, mode) = item.split_once('=')?;
            Some((connector.trim().to_string(), Mode::parse(mode.trim())?))
        })
        .collect()
}

pub fn format_modes(modes: &[(String, Mode)]) -> String {
    modes.iter().map(|(c, m)| format!("{c}={}", m.text())).collect::<Vec<_>>().join(",")
}

/// Dónde va una pantalla encendida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub connector: String,
    pub mode: Mode,
    /// Esquina superior izquierda en el escritorio.
    pub x: i32,
    pub y: i32,
    pub primary: bool,
    /// Muestra lo mismo que la principal (escalado si no mide igual).
    pub mirror: bool,
}

/// Qué pantallas se encienden y dónde van. Con una sola, siempre se usa.
pub fn arrange(heads: &[Head], wanted: &Wanted) -> Vec<Placed> {
    if heads.is_empty() {
        return Vec::new();
    }
    let mode_of = |h: &Head| {
        wanted
            .modes
            .iter()
            .find(|(c, _)| *c == h.connector)
            .and_then(|(_, m)| h.modes.iter().copied().find(|mode| mode.same(*m)))
            .unwrap_or_else(|| h.modes.get(h.preferred).or(h.modes.first()).copied().unwrap_or(Mode { width: 1024, height: 768, refresh: 60000 }))
    };
    let internal: Vec<&Head> = heads.iter().filter(|h| h.internal()).collect();
    let external: Vec<&Head> = heads.iter().filter(|h| !h.internal()).collect();
    let (enabled, arrangement): (Vec<&Head>, Arrangement) = match wanted.arrangement {
        _ if wanted.lid_closed && !external.is_empty() => (external.clone(), Arrangement::Extend),
        _ if internal.is_empty() || external.is_empty() => (heads.iter().collect(), if wanted.arrangement == Arrangement::Mirror { Arrangement::Mirror } else { Arrangement::Extend }),
        Arrangement::Internal => (internal.clone(), Arrangement::Extend),
        Arrangement::External => (external.clone(), Arrangement::Extend),
        other => (heads.iter().collect(), other),
    };
    let primary = if wanted.primary_external { enabled.iter().position(|h| !h.internal()) } else { enabled.iter().position(|h| h.internal()) }.unwrap_or(0);
    let mut order: Vec<&Head> = vec![enabled[primary]];
    order.extend(enabled.iter().enumerate().filter(|(i, _)| *i != primary).map(|(_, h)| *h));
    let mut placed = Vec::new();
    let (mut right, mut left, mut top, mut bottom) = (0, 0, 0, 0);
    for (i, head) in order.iter().enumerate() {
        let mode = mode_of(head);
        let (x, y) = match (i, arrangement) {
            (0, _) | (_, Arrangement::Mirror) => (0, 0),
            _ => match wanted.side {
                Side::Right => (right, 0),
                Side::Left => (left - mode.width, 0),
                Side::Below => (0, bottom),
                Side::Above => (0, top - mode.height),
            },
        };
        if i == 0 {
            (right, bottom) = (mode.width, mode.height);
        } else if arrangement != Arrangement::Mirror {
            right = right.max(x + mode.width);
            left = left.min(x);
            bottom = bottom.max(y + mode.height);
            top = top.min(y);
        }
        placed.push(Placed { connector: head.connector.clone(), mode, x, y, primary: i == 0, mirror: i > 0 && arrangement == Arrangement::Mirror });
    }
    // La principal queda en (0, 0): ahí están la barra, el dock y las ventanas
    // maximizadas; las demás pueden quedar en coordenadas negativas.
    placed
}

/// Nombre del monitor en su EDID (descriptor 0xFC), si lo dice.
pub fn edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 || edid[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    for at in [54, 72, 90, 108] {
        let block = &edid[at..at + 18];
        if block[..3] == [0, 0, 0] && block[3] == 0xFC {
            let text: String = block[5..].iter().take_while(|&&b| b != 0x0A).map(|&b| b as char).collect();
            let text = text.trim().to_string();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// Lo que el compositor publica: una pantalla por línea.
pub fn publish_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-displays"))
}

pub fn read_published() -> Vec<Head> {
    publish_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| t.lines().filter_map(Head::parse).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(connector: &str, w: i32, h: i32) -> Head {
        Head {
            connector: connector.into(),
            name: String::new(),
            modes: vec![Mode { width: w, height: h, refresh: 60000 }, Mode { width: 1280, height: 720, refresh: 60000 }],
            preferred: 0,
        }
    }

    fn laptop_and_monitor() -> Vec<Head> {
        vec![head("eDP-1", 1920, 1080), head("HDMI-A-1", 2560, 1440)]
    }

    #[test]
    fn una_sola_pantalla_siempre_se_usa() {
        for arrangement in [Arrangement::Extend, Arrangement::Mirror, Arrangement::Internal, Arrangement::External] {
            let p = arrange(&[head("HDMI-A-1", 1920, 1080)], &Wanted { arrangement, ..Wanted::default() });
            assert_eq!(p.len(), 1);
            assert!(p[0].primary && (p[0].x, p[0].y) == (0, 0));
        }
    }

    #[test]
    fn extender_pone_la_externa_al_lado_elegido() {
        let heads = laptop_and_monitor();
        let p = arrange(&heads, &Wanted::default());
        assert_eq!((p[0].connector.as_str(), p[0].x, p[0].primary), ("eDP-1", 0, true));
        assert_eq!((p[1].connector.as_str(), p[1].x, p[1].y), ("HDMI-A-1", 1920, 0));
        let left = arrange(&heads, &Wanted { side: Side::Left, ..Wanted::default() });
        assert_eq!((left[0].x, left[1].x), (0, -2560), "la principal sigue en 0");
        let above = arrange(&heads, &Wanted { side: Side::Above, ..Wanted::default() });
        assert_eq!((above[0].y, above[1].y), (0, -1440));
    }

    #[test]
    fn la_principal_puede_ser_la_externa() {
        let p = arrange(&laptop_and_monitor(), &Wanted { primary_external: true, ..Wanted::default() });
        assert_eq!((p[0].connector.as_str(), p[0].x), ("HDMI-A-1", 0));
        assert_eq!((p[1].connector.as_str(), p[1].x), ("eDP-1", 2560));
    }

    #[test]
    fn duplicar_y_solo_una() {
        let heads = laptop_and_monitor();
        let mirror = arrange(&heads, &Wanted { arrangement: Arrangement::Mirror, ..Wanted::default() });
        assert!(mirror[1].mirror && (mirror[1].x, mirror[1].y) == (0, 0));
        let only = arrange(&heads, &Wanted { arrangement: Arrangement::External, ..Wanted::default() });
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].connector, "HDMI-A-1");
        let inner = arrange(&heads, &Wanted { arrangement: Arrangement::Internal, ..Wanted::default() });
        assert_eq!(inner[0].connector, "eDP-1");
        // Dos externas sin portátil: «solo la del equipo» no puede dejar todo apagado.
        let closed = arrange(&heads, &Wanted { lid_closed: true, ..Wanted::default() });
        assert_eq!((closed.len(), closed[0].connector.as_str()), (1, "HDMI-A-1"), "tapa cerrada: solo la externa");
        let desk = [head("DP-1", 1920, 1080), head("DP-2", 1920, 1080)];
        assert_eq!(arrange(&desk, &Wanted { arrangement: Arrangement::Internal, ..Wanted::default() }).len(), 2);
    }

    #[test]
    fn la_resolucion_elegida_se_respeta_si_existe() {
        let heads = laptop_and_monitor();
        let wanted = Wanted { modes: parse_modes("HDMI-A-1=1280x720@60,eDP-1=800x600@60"), ..Wanted::default() };
        let p = arrange(&heads, &wanted);
        assert_eq!((p[1].mode.width, p[1].mode.height), (1280, 720));
        assert_eq!(p[0].mode.width, 1920, "800×600 no existe: la preferida");
        assert_eq!(format_modes(&wanted.modes), "HDMI-A-1=1280x720@60,eDP-1=800x600@60");
    }

    #[test]
    fn nombre_del_monitor_en_el_edid() {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        // Primer descriptor: tiempos (no es texto); segundo: nombre.
        edid[54] = 1;
        edid[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
        edid[77..90].copy_from_slice(b"DELL U2723QE\n");
        assert_eq!(edid_name(&edid).as_deref(), Some("DELL U2723QE"));
        edid[75] = 0xFF; // número de serie, no nombre
        assert_eq!(edid_name(&edid), None);
        assert_eq!(edid_name(&edid[..64]), None);
    }

    #[test]
    fn la_tecla_recorre_los_modos_y_las_lineas_van_y_vuelven() {
        let mut a = Arrangement::Extend;
        let mut seen = vec![a];
        for _ in 0..4 {
            a = a.next();
            seen.push(a);
        }
        assert_eq!(seen, [Arrangement::Extend, Arrangement::Mirror, Arrangement::External, Arrangement::Internal, Arrangement::Extend]);
        let mut h = head("DP-1", 3840, 2160);
        h.name = "Dell U2723QE".into();
        h.modes[0].refresh = 59940;
        assert_eq!(Head::parse(&h.line()), Some(h.clone()));
        assert_eq!(h.modes[0].text(), "3840x2160@60");
        assert_eq!(h.label(), "Dell U2723QE");
    }
}
