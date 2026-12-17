//! La cuenta conserva solo una miniatura local, sin ruta ni metadatos del original.
use super::*;
use image::imageops::{FilterType, resize};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, thread::JoinHandle};

const SIZE: u32 = 256;
pub(super) struct Portrait {
    path: PathBuf,
    image: Option<Canvas>,
    job: Option<JoinHandle<Option<Result<Canvas, ()>>>>,
    pub(super) error: bool,
}

pub(crate) fn decode_png(bytes: &[u8]) -> Option<Canvas> {
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    if reader.into_dimensions().ok()? != (SIZE, SIZE) {
        return None;
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    Some(canvas(&image.into_rgba8()))
}

fn canvas(image: &image::RgbaImage) -> Canvas {
    let mut c = Canvas::new(SIZE as usize, SIZE as usize);
    for (dst, px) in c.data.iter_mut().zip(image.pixels()) {
        let a = px[3] as f32 / 255.;
        let f = a / 255.;
        *dst = [px[2] as f32 * f, px[1] as f32 * f, px[0] as f32 * f, a];
    }
    let w = SIZE as f32;
    c.mask_rounded(Rect::new(0., 0., w, w), w / 2., 1.);
    c
}

fn store(source: PathBuf, path: &Path) -> Result<Canvas, ()> {
    let image = crate::wallpaper::load_image(source).ok_or(())?;
    let (w, h) = image.dimensions();
    let side = w.min(h);
    let square = image::imageops::crop_imm(&image, (w - side) / 2, (h - side) / 2, side, side);
    let small = resize(&*square, SIZE, SIZE, FilterType::Lanczos3);
    let mut bytes = std::io::Cursor::new(Vec::new());
    small
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|_| ())?;
    fs::create_dir_all(path.parent().ok_or(())?).map_err(|_| ())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .mode(0o600)
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| ())?;
    if file
        .write_all(bytes.get_ref())
        .and_then(|_| fs::rename(&tmp, path))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
        return Err(());
    }
    Ok(canvas(&small))
}

impl Portrait {
    pub(super) fn new(home: &Path) -> Self {
        let path = home.join(".config/cairn/avatar.png");
        let image = crate::wallpaper::load_image(path.clone())
            .filter(|i| i.dimensions() == (SIZE, SIZE))
            .as_ref()
            .map(canvas);
        Self {
            path,
            image,
            job: None,
            error: false,
        }
    }
    pub(super) fn draw(&self, c: &mut Canvas, cx: f32, cy: f32, r: f32) -> bool {
        let Some(image) = &self.image else {
            return false;
        };
        c.draw_canvas_scaled(image, Rect::new(cx - r, cy - r, 2. * r, 2. * r), 1.);
        true
    }
    pub(super) fn present(&self) -> bool {
        self.image.is_some()
    }
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn choose(&mut self) {
        if self.busy() {
            return;
        }
        self.error = false;
        let path = self.path.clone();
        self.job = Some(std::thread::spawn(move || {
            Some(store(crate::wallpaper::choose_file()?, &path))
        }));
    }
    pub(super) fn remove(&mut self) {
        if self.busy() {
            return;
        }
        self.error =
            fs::remove_file(&self.path).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
        if !self.error {
            self.image = None
        }
    }
    pub(super) fn poll(&mut self) -> bool {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return false;
        }
        match self.job.take().unwrap().join().unwrap_or(Some(Err(()))) {
            Some(Ok(image)) => self.image = Some(image),
            Some(Err(())) => self.error = true,
            None => {}
        }
        true
    }
}

#[test]
fn centered_private_copy_survives_original_and_bad_replacement() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("portrait-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("wide.png");
    image::RgbaImage::from_fn(60, 20, |x, _| {
        if (20..40).contains(&x) {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 255, 0, 255])
        }
    })
    .save(&source)
    .unwrap();
    let path = Portrait::new(&dir).path;
    let c = store(source.clone(), &path).unwrap();
    assert_eq!(c.data[0][3], 0.);
    assert_eq!(c.data[128 * 256 + 6][2], 1.);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::write(&source, b"broken").unwrap();
    assert!(store(source.clone(), &path).is_err());
    fs::remove_file(source).unwrap();
    let mut photo = Portrait::new(&dir);
    assert!(photo.present());
    photo.remove();
    assert!(!path.exists());
    fs::remove_dir_all(dir).unwrap();
}
