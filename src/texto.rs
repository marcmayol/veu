//! Arreglos al texto reconocido: reemplazos de palabras y el punto final.

use crate::config::Config;

fn es_letra(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// Cambia `mal` por `bien` sin distinguir mayúsculas, solo como palabra entera.
pub fn reemplazar(texto: &str, mal: &str, bien: &str) -> String {
    if mal.is_empty() {
        return texto.to_owned();
    }
    let Ok(re) = regex::RegexBuilder::new(&regex::escape(mal)).case_insensitive(true).build() else {
        return texto.to_owned();
    };
    let mut out = String::with_capacity(texto.len());
    let mut ultimo = 0;
    let mut desde = 0;
    while let Some(m) = re.find_at(texto, desde) {
        let antes = texto[..m.start()].chars().next_back();
        let despues = texto[m.end()..].chars().next();
        if !es_letra(antes) && !es_letra(despues) {
            out.push_str(&texto[ultimo..m.start()]);
            out.push_str(bien);
            ultimo = m.end();
            desde = m.end();
        } else {
            // sigue buscando un carácter más allá
            desde = m.start() + texto[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
        if desde > texto.len() {
            break;
        }
    }
    out.push_str(&texto[ultimo..]);
    out
}

pub fn pulir(texto: &str, cfg: &Config) -> String {
    let mut t = texto.to_owned();
    for (mal, bien) in &cfg.reemplazos {
        t = reemplazar(&t, mal, bien);
    }
    if !cfg.punto_final {
        if let Some(sin) = t.strip_suffix('.') {
            t = sin.to_owned();
        }
    }
    t
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn palabra_entera_y_sin_mayusculas() {
        assert_eq!(reemplazar("Haz un camit ya", "camit", "commit"), "Haz un commit ya");
        assert_eq!(reemplazar("CAMIT.", "camit", "commit"), "commit.");
        assert_eq!(reemplazar("camiteo", "camit", "commit"), "camiteo");
        assert_eq!(reemplazar("usa Lora y lora", "Lora", "LoRA"), "usa LoRA y LoRA");
    }

    #[test]
    fn frases_y_acentos() {
        assert_eq!(reemplazar("el que histore de Android", "que histore", "keystore"), "el keystore de Android");
        assert_eq!(reemplazar("ácamit camit", "camit", "commit"), "ácamit commit");
    }

    #[test]
    fn punto_final() {
        let mut c = Config::default();
        c.punto_final = false;
        assert_eq!(pulir("Hola, mundo.", &c), "Hola, mundo");
        c.punto_final = true;
        assert_eq!(pulir("Hola, mundo.", &c), "Hola, mundo.");
    }
}
