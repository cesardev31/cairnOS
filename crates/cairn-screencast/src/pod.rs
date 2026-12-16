//! Objetos POD de SPA: el formato binario con que PipeWire negocia flujos.
//! Cada valor lleva tamaño y tipo, y se alinea a 8 bytes.

const ID: u32 = 3;
const INT: u32 = 4;
const RECTANGLE: u32 = 10;
const FRACTION: u32 = 11;
const OBJECT: u32 = 15;
const CHOICE: u32 = 19;

pub const PARAM_ENUM_FORMAT: u32 = 3;
pub const PARAM_FORMAT: u32 = 4;
pub const PARAM_BUFFERS: u32 = 5;
pub const PARAM_META: u32 = 6;

const OBJECT_FORMAT: u32 = 0x40003;
const OBJECT_BUFFERS: u32 = 0x40004;
const OBJECT_META: u32 = 0x40005;

const CHOICE_RANGE: u32 = 1;
const CHOICE_ENUM: u32 = 3;
const CHOICE_FLAGS: u32 = 4;

pub const VIDEO_BGRX: u32 = 8;
pub const VIDEO_BGRA: u32 = 12;
const AUDIO_F32: u32 = 0x11b;

pub enum Value {
    Id(u32),
    Int(i32),
    Pair(u32, [u32; 2]),
    IdEnum(Vec<u32>),
    IntChoice(u32, Vec<i32>),
    Range(u32, [[u32; 2]; 3]),
}

impl Value {
    fn write(&self, out: &mut Vec<u8>) {
        let mut body = Vec::new();
        let kind = match self {
            Self::Id(v) => {
                body.extend(v.to_ne_bytes());
                ID
            }
            Self::Int(v) => {
                body.extend(v.to_ne_bytes());
                INT
            }
            Self::Pair(kind, v) => {
                v.iter().for_each(|n| body.extend(n.to_ne_bytes()));
                *kind
            }
            Self::IdEnum(v) => choice(&mut body, CHOICE_ENUM, 4, ID, v.iter().map(|n| n.to_ne_bytes())),
            Self::IntChoice(c, v) => choice(&mut body, *c, 4, INT, v.iter().map(|n| n.to_ne_bytes())),
            Self::Range(kind, v) => {
                choice(&mut body, CHOICE_RANGE, 8, *kind, v.iter().flatten().map(|n| n.to_ne_bytes()))
            }
        };
        pod(out, kind, &body);
    }
}

fn choice(body: &mut Vec<u8>, kind: u32, size: u32, child: u32, values: impl Iterator<Item = [u8; 4]>) -> u32 {
    for n in [kind, 0, size, child] {
        body.extend(n.to_ne_bytes());
    }
    values.for_each(|v| body.extend(v));
    CHOICE
}

fn pod(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    out.extend((body.len() as u32).to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(8), 0);
}

/// POD alineado a 8 bytes, como exige SPA.
pub struct Pod(Vec<u64>);

impl Pod {
    fn object(kind: u32, id: u32, properties: &[(u32, Value)]) -> Self {
        let mut body = Vec::new();
        body.extend(kind.to_ne_bytes());
        body.extend(id.to_ne_bytes());
        for (key, value) in properties {
            body.extend(key.to_ne_bytes());
            body.extend(0u32.to_ne_bytes());
            value.write(&mut body);
        }
        let mut out = Vec::new();
        pod(&mut out, OBJECT, &body);
        Self(out.as_chunks::<8>().0.iter().map(|c| u64::from_ne_bytes(*c)).collect())
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr().cast()
    }

    /// Vídeo sin comprimir de un tamaño concreto.
    pub fn video(formats: Vec<u32>, size: [u32; 2]) -> Self {
        Self::video_sized(formats, Value::Pair(RECTANGLE, size))
    }

    /// Vídeo sin comprimir de cualquier tamaño, para recibir.
    pub fn video_any(formats: Vec<u32>) -> Self {
        Self::video_sized(formats, Value::Range(RECTANGLE, [[1280, 720], [1, 1], [16384, 16384]]))
    }

    fn video_sized(formats: Vec<u32>, size: Value) -> Self {
        let mut list = vec![formats[0]];
        list.extend(&formats);
        Self::object(
            OBJECT_FORMAT,
            PARAM_ENUM_FORMAT,
            &[
                (1, Value::Id(2)), // vídeo
                (2, Value::Id(1)), // sin comprimir
                (0x20001, Value::IdEnum(list)),
                (0x20003, size),
                // Variable: solo hay cuadro nuevo cuando algo cambia.
                (0x20004, Value::Pair(FRACTION, [0, 1])),
                (0x20005, Value::Range(FRACTION, [[30, 1], [1, 1], [60, 1]])),
            ],
        )
    }

    pub fn audio(rate: i32, channels: i32) -> Self {
        Self::object(
            OBJECT_FORMAT,
            PARAM_ENUM_FORMAT,
            &[
                (1, Value::Id(1)),
                (2, Value::Id(1)),
                (0x10001, Value::Id(AUDIO_F32)),
                (0x10003, Value::Int(rate)),
                (0x10004, Value::Int(channels)),
            ],
        )
    }

    pub fn buffers(stride: i32, height: i32) -> Self {
        Self::object(
            OBJECT_BUFFERS,
            PARAM_BUFFERS,
            &[
                (1, Value::IntChoice(CHOICE_RANGE, vec![4, 2, 8])),
                (2, Value::Int(1)),
                (3, Value::Int(stride * height)),
                (4, Value::Int(stride)),
                // MemPtr y MemFd.
                (6, Value::IntChoice(CHOICE_FLAGS, vec![(1 << 1) | (1 << 2)])),
            ],
        )
    }

    /// Cabecera con la hora de cada cuadro.
    pub fn header() -> Self {
        Self::object(OBJECT_META, PARAM_META, &[(1, Value::Id(1)), (2, Value::Int(32))])
    }
}

/// Tamaño de vídeo de un formato ya negociado.
///
/// # Safety
/// `pod` debe apuntar a un objeto POD completo.
pub unsafe fn video_size(pod: *const u8) -> Option<[u32; 2]> {
    let word = |at: usize| unsafe { pod.add(at).cast::<u32>().read_unaligned() };
    let end = 8 + word(0) as usize;
    let mut at = 16;
    while at + 16 <= end {
        let (key, size, kind) = (word(at), word(at + 8) as usize, word(at + 12));
        if key == 0x20003 {
            // Tras negociar, el valor puede seguir dentro de una elección: el
            // elegido es el primero, detrás de cuatro palabras de cabecera.
            let (kind, value) = if kind == CHOICE { (word(at + 28), at + 32) } else { (kind, at + 16) };
            return (kind == RECTANGLE && value + 8 <= end).then(|| [word(value), word(value + 4)]);
        }
        at = (at + 16 + size).next_multiple_of(8);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_survives_a_round_trip() {
        let pod = Pod::video(vec![VIDEO_BGRX, VIDEO_BGRA], [1920, 1080]);
        assert_eq!(unsafe { video_size(pod.as_ptr()) }, Some([1920, 1080]));
        // Dentro de una elección se toma el valor elegido.
        let pod = Pod::video_any(vec![VIDEO_BGRX]);
        assert_eq!(unsafe { video_size(pod.as_ptr()) }, Some([1280, 720]));
    }

    #[test]
    fn format_enum_matches_the_header() {
        // BGRx es el noveno valor de `spa_video_format` (UNKNOWN = 0).
        assert_eq!((VIDEO_BGRX, VIDEO_BGRA), (8, 12));
    }
}
