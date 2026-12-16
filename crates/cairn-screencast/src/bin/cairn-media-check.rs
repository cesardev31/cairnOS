//! Cliente de prueba de PipeWire.
//!
//! - `cairn-media-check receive NODO ARCHIVO.ppm [SEGUNDOS]`: recibe vídeo como
//!   lo haría un navegador; la entrada estándar es la conexión del portal.
//!   Guarda el último cuadro y escribe cuántos llegaron.
//! - `cairn-media-check tone [SEGUNDOS]`: reproduce un la de 440 Hz.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use std::os::fd::AsFd;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use cairn_screencast::pod::{Pod, VIDEO_BGRA, VIDEO_BGRX};
    use cairn_screencast::pw::{Direction, Stream};

    fn run(args: &[&str]) -> Result<(), String> {
        let seconds = |at: usize| Duration::from_secs(args.get(at).and_then(|s| s.parse().ok()).unwrap_or(3));
        match args {
            ["receive", node, path, ..] => {
                let remote = std::io::stdin().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
                let received = Arc::new(Mutex::new((0u32, Vec::new(), 0usize)));
                let sink = received.clone();
                let handler = move |data: &mut [u8], stride: usize| {
                    let mut r = sink.lock().expect("cuadros");
                    if !data.is_empty() {
                        *r = (r.0 + 1, data.to_vec(), stride);
                    }
                    0
                };
                let node = node.parse().map_err(|_| "nodo no válido")?;
                let properties = "{ media.type = Video media.category = Capture media.role = Screen }";
                let format = Pod::video_any(vec![VIDEO_BGRX, VIDEO_BGRA]);
                let stream = Stream::new("cairn-media-check", properties, Some(remote), Direction::Receive(node, Box::new(handler)), format)?;
                std::thread::sleep(seconds(3));
                let status = stream.status();
                drop(stream);
                let r = received.lock().expect("cuadros");
                println!("MEDIA_STATUS={status:?}");
                println!("MEDIA_FRAMES={}", r.0);
                let [w, h] = status.size.ok_or("no se negoció el formato")?;
                if r.0 == 0 {
                    return Err("no llegó ningún cuadro".into());
                }
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for row in r.1.chunks_exact(r.2).take(h as usize) {
                    out.extend(row[..w as usize * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]));
                }
                std::fs::write(path, out).map_err(|e| e.to_string())
            }
            ["tone", ..] => {
                let mut step = 0u32;
                let handler = move |space: &mut [u8], _: usize| {
                    let frames = (space.len() / 8).min(1024);
                    for slot in space[..frames * 8].as_chunks_mut::<8>().0 {
                        let v = ((step as f32 * 440.0 / 48000.0).fract() * std::f32::consts::TAU).sin() * 0.3;
                        slot[..4].copy_from_slice(&v.to_ne_bytes());
                        slot[4..].copy_from_slice(&v.to_ne_bytes());
                        step = (step + 1) % 48000;
                    }
                    frames * 8
                };
                let properties = "{ media.type = Audio media.category = Playback media.role = Music }";
                let stream = Stream::new("cairn-media-check", properties, None, Direction::Playback(Box::new(handler)), Pod::audio(48000, 2))?;
                std::thread::sleep(seconds(1));
                println!("MEDIA_STATUS={:?}", stream.status());
                Ok(())
            }
            _ => Err("uso: cairn-media-check receive NODO ARCHIVO [SEGUNDOS] | tone [SEGUNDOS]".into()),
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            println!("MEDIA_ERROR={e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
