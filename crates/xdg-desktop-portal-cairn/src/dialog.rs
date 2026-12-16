//! Lanza `cairn-dialog` por cada petición y espera la respuesta sin bloquear
//! el bus. El objeto `Request` permite a la app cancelar y cierra la ventana.

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use zbus::{ObjectPath, ObjectServer, interface};

/// Códigos de respuesta de los portales.
pub const OK: u32 = 0;
pub const CANCELLED: u32 = 1;
pub const FAILED: u32 = 2;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Campos que escribió el diálogo.
    Accepted(Vec<OsString>),
    Cancelled,
    Failed,
}

impl Outcome {
    pub fn code(&self) -> u32 {
        match self {
            Self::Accepted(_) => OK,
            Self::Cancelled => CANCELLED,
            Self::Failed => FAILED,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Dialogs {
    pub program: PathBuf,
}

impl Default for Dialogs {
    fn default() -> Self {
        Self { program: "/usr/bin/cairn-dialog".into() }
    }
}

struct Request {
    child: Arc<Mutex<Child>>,
}

#[interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    fn close(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

#[derive(Default)]
struct Slot {
    outcome: Option<Outcome>,
    waker: Option<Waker>,
}

/// Se completa cuando el hilo que espera al proceso deja el resultado.
struct Wait(Arc<Mutex<Slot>>);

impl Future for Wait {
    type Output = Outcome;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Outcome> {
        let mut slot = self.0.lock().expect("resultado del diálogo");
        match slot.outcome.take() {
            Some(outcome) => Poll::Ready(outcome),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl Dialogs {
    /// Muestra un diálogo asociado a la petición `handle`.
    pub async fn run(&self, server: &ObjectServer, handle: ObjectPath<'_>, args: Vec<OsString>) -> Outcome {
        let mut child = match Command::new(&self.program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                eprintln!("xdg-desktop-portal-cairn: {}: {e}", self.program.display());
                return Outcome::Failed;
            }
        };
        let mut stdout = child.stdout.take().expect("salida del diálogo");
        let child = Arc::new(Mutex::new(child));
        let slot = Arc::new(Mutex::new(Slot::default()));
        {
            let (child, slot) = (child.clone(), slot.clone());
            std::thread::spawn(move || {
                let mut out = Vec::new();
                // Termina al cerrarse la salida: al responder o al matarlo.
                let read = stdout.read_to_end(&mut out);
                let status = child.lock().map(|mut c| c.wait());
                let outcome = match status {
                    Ok(Ok(s)) if s.success() && read.is_ok() => Outcome::Accepted(fields(out)),
                    // Sin código: lo cerró la petición.
                    Ok(Ok(s)) if s.code().is_none_or(|c| c == 1) => Outcome::Cancelled,
                    _ => Outcome::Failed,
                };
                let mut slot = slot.lock().expect("resultado del diálogo");
                slot.outcome = Some(outcome);
                if let Some(w) = slot.waker.take() {
                    w.wake();
                }
            });
        }
        let path = handle.to_string();
        if let Err(e) = server.at(path.as_str(), Request { child }).await {
            eprintln!("xdg-desktop-portal-cairn: {path}: {e}");
        }
        let outcome = Wait(slot).await;
        let _ = server.remove::<Request, _>(path.as_str()).await;
        outcome
    }
}

fn fields(out: Vec<u8>) -> Vec<OsString> {
    out.split(|b| *b == 0).map(|f| OsString::from_vec(f.to_vec())).collect()
}

/// Etiqueta de botón sin el subrayado mnemotécnico de GTK (`_Abrir`).
pub fn plain_label(label: &str) -> String {
    label.replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_")
}
