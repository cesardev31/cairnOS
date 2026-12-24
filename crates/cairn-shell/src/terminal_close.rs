//! Qué se pregunta antes de cerrar una Terminal. Lo usa el compositor.
use crate::i18n::{tr, trf};

/// Pregunta antes de cerrar: argumentos para `cairn-dialog`. `None` si no se
/// pierde nada: una sola pestaña y ningún programa en marcha.
pub fn close_question(tabs: usize, running: &[String]) -> Option<Vec<String>> {
    if tabs <= 1 && running.is_empty() {
        return None;
    }
    let mut body = Vec::new();
    if tabs > 1 {
        body.push(trf("Se cerrarán sus {} pestañas.", &[&tabs]));
    }
    if !running.is_empty() {
        let mut names = running.to_vec();
        names.sort();
        names.dedup();
        let more = if names.len() > 3 { "…" } else { "" };
        names.truncate(3);
        body.push(trf("Se detendrá lo que está en marcha: {}", &[&format!("{}{more}", names.join(", "))]));
    }
    let heading = if tabs > 1 { tr("¿Cerrar la ventana de la Terminal?") } else { tr("¿Cerrar esta Terminal?") };
    Some(
        ["ask", "--enter", "--title", tr("Terminal"), "--heading", heading, "--body", &body.join(" "),
         "--icon", "Terminal", "--accept", tr("Cerrar"), "--deny", tr("Cancelar")]
            .map(String::from)
            .to_vec(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cerrar_pregunta_solo_si_se_pierde_algo() {
        let _language = crate::i18n::test_lock();
        assert!(close_question(1, &[]).is_none());
        assert!(close_question(3, &[]).unwrap().iter().any(|a| a == "Se cerrarán sus 3 pestañas."));
        let one = close_question(1, &["node".into(), "node".into()]).unwrap();
        assert!(one.iter().any(|a| a == "Se detendrá lo que está en marcha: node"));
    }
}
