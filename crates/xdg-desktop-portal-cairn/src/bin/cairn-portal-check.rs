//! Pide algo a `xdg-desktop-portal` como lo haría una app y muestra la
//! respuesta: `open`, `save NOMBRE`, `uri DIRECCIÓN`, `notify`, `settings`,
//! `screenshot`, `cast RECEPTOR ARCHIVO [window]` (comparte y recibe unos segundos).

use std::collections::HashMap;
use std::process::ExitCode;

use zbus::export::futures_core::Stream;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Proxy, Variant};

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

type Dict = HashMap<String, OwnedVariant>;
type Options<'a> = HashMap<&'a str, Variant<'a>>;

async fn proxy(c: &Connection, interface: &'static str) -> zbus::Result<Proxy<'static>> {
    Proxy::new(c, NAME, PATH, interface).await
}

/// Llama a un método que responde con la señal `Response` y la espera.
async fn request<B>(c: &Connection, interface: &'static str, method: &str, body: impl FnOnce(Options<'static>) -> B) -> zbus::Result<(u32, Dict)>
where
    B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
{
    let sender = c.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let path = format!("{PATH}/request/{sender}/prueba");
    let response = Proxy::new(c, NAME, ObjectPath::try_from(path.as_str())?, "org.freedesktop.portal.Request").await?;
    let mut signals = response.receive_signal("Response").await?;
    let options = Options::from([("handle_token", Variant::from("prueba"))]);
    let _: OwnedObjectPath = proxy(c, interface).await?.call(method, &body(options)).await?;
    let message = std::future::poll_fn(|cx| std::pin::Pin::new(&mut signals).poll_next(cx))
        .await
        .ok_or_else(|| zbus::Error::Failure("el portal no respondió".into()))?;
    message.body().deserialize()
}

/// Comparte como un navegador: crea la sesión, elige, empieza, abre PipeWire y
/// recibe unos segundos con `RECEPTOR receive NODO ARCHIVO`.
async fn cast(c: &Connection, receiver: &str, file: &str, types: u32) -> zbus::Result<(u32, Dict)> {
    const CAST: &str = "org.freedesktop.portal.ScreenCast";
    let (code, results) = request(c, CAST, "CreateSession", |mut o| {
        o.insert("session_handle_token", "prueba".into());
        (o,)
    })
    .await?;
    let session = results.get("session_handle").and_then(|v| String::try_from(v.try_clone().ok()?).ok());
    let Some(session) = session.filter(|_| code == 0) else { return Ok((code, results)) };
    let session = OwnedObjectPath::try_from(session)?;
    let (code, results) = request(c, CAST, "SelectSources", |mut o| {
        o.insert("types", types.into());
        o.insert("cursor_mode", 2u32.into());
        (&session, o)
    })
    .await?;
    if code != 0 {
        return Ok((code, results));
    }
    let (code, results) = request(c, CAST, "Start", |o| (&session, "", o)).await?;
    if code != 0 {
        return Ok((code, results));
    }
    let streams = results.get("streams").ok_or_else(|| zbus::Error::Failure("sin flujos".into()))?.try_clone()?;
    let streams = Vec::<(u32, Dict)>::try_from(streams)?;
    let remote: zbus::OwnedFd =
        proxy(c, CAST).await?.call("OpenPipeWireRemote", &(&session, Options::new())).await?;
    let node = streams.first().map_or(0, |s| s.0).to_string();
    let status = std::process::Command::new(receiver)
        .args(["receive", &node, file, "6"])
        .stdin(std::os::fd::OwnedFd::from(remote))
        .status();
    println!("PORTAL_RECEIVED={}", status.is_ok_and(|s| s.success()));
    let close = Proxy::new(c, NAME, &session, "org.freedesktop.portal.Session").await?.call::<_, _, ()>("Close", &()).await;
    println!("PORTAL_CLOSED={}", close.is_ok());
    Ok((code, results))
}

async fn run(args: &[String]) -> zbus::Result<()> {
    let c = Connection::session().await?;
    let arg = args.get(2).cloned().unwrap_or_default();
    let (code, results) = match args.get(1).map(String::as_str) {
        Some("open") => {
            request(&c, "org.freedesktop.portal.FileChooser", "OpenFile", |mut o| {
                let filter = |name: &str, kind: u32, rule: &str| (name.to_string(), vec![(kind, rule.to_string())]);
                o.insert("multiple", true.into());
                o.insert("filters", vec![filter("Imágenes", 1, "image/*"), filter("Todos los archivos", 0, "*")].into());
                ("", "Elige qué enviar", o)
            })
            .await?
        }
        Some("save") => {
            request(&c, "org.freedesktop.portal.FileChooser", "SaveFile", |mut o| {
                o.insert("current_name", arg.into());
                ("", "Guardar descarga", o)
            })
            .await?
        }
        Some("uri") => {
            request(&c, "org.freedesktop.portal.OpenURI", "OpenURI", |mut o| {
                o.insert("ask", (args.get(3).map(String::as_str) == Some("--ask")).into());
                ("", arg, o)
            })
            .await?
        }
        Some("notify") => {
            let notice = Options::from([("title", "Portal".into()), ("body", "Aviso enviado por el portal".into())]);
            let () = proxy(&c, "org.freedesktop.portal.Notification").await?.call("AddNotification", &("prueba", notice)).await?;
            (0, Dict::new())
        }
        Some("settings") => {
            let all: HashMap<String, Dict> =
                proxy(&c, "org.freedesktop.portal.Settings").await?.call("ReadAll", &(vec!["org.freedesktop.appearance"],)).await?;
            (0, all.into_values().next().unwrap_or_default())
        }
        Some("screenshot") => request(&c, "org.freedesktop.portal.Screenshot", "Screenshot", |o| ("", o)).await?,
        Some("cast") => {
            let types = if args.get(4).map(String::as_str) == Some("window") { 2 } else { 3 };
            cast(&c, &arg, args.get(3).map_or("/tmp/cast.ppm", String::as_str), types).await?
        }
        _ => return Err(zbus::Error::Failure("uso: open | save NOMBRE | uri DIRECCIÓN [--ask] | notify | settings | screenshot | cast RECEPTOR ARCHIVO [window]".into())),
    };
    println!("PORTAL_CODE={code}");
    let mut keys: Vec<_> = results.iter().collect();
    keys.sort_by_key(|(k, _)| k.as_str());
    for (key, value) in keys {
        println!("PORTAL_{key}={value:?}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match zbus::block_on(run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("PORTAL_ERROR={e}");
            ExitCode::FAILURE
        }
    }
}
