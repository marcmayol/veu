//! El vocabulario de veu.json convertido al fichero de hotwords de sherpa-onnx.
//!
//! sherpa-onnx quiere cada palabra ya troceada en los tokens del modelo, separados por
//! espacios. Parakeet usa SentencePiece; sin sus puntuaciones, se trocea cogiendo en cada
//! paso el token más largo que encaje, que da los mismos trozos o casi.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn leer_tokens(dir_modelo: &Path) -> Result<HashSet<String>, String> {
    let t = std::fs::read_to_string(dir_modelo.join("tokens.txt")).map_err(|e| format!("tokens.txt: {e}"))?;
    Ok(t.lines()
        .filter_map(|l| l.rsplit_once(' ').map(|(tok, _)| tok.to_owned()))
        .filter(|t| !t.starts_with('<'))
        .collect())
}

/// «help desk» → «▁help ▁des k» (según los tokens que tenga el modelo).
pub fn trocear(frase: &str, tokens: &HashSet<String>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for palabra in frase.split_whitespace() {
        let s: Vec<char> = format!("▁{palabra}").chars().collect();
        let mut i = 0;
        while i < s.len() {
            let j = (i + 1..=s.len()).rev().find(|&j| tokens.contains(&s[i..j].iter().collect::<String>()))?;
            out.push(s[i..j].iter().collect());
            i = j;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn con_mayuscula(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|p| p.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Escribe %LOCALAPPDATA%\Veu\vocabulario.txt. None si la lista está vacía.
pub fn preparar(lista: &[String], dir_modelo: &Path) -> Result<Option<PathBuf>, String> {
    let lista: Vec<&str> = lista.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if lista.is_empty() {
        return Ok(None);
    }
    let tokens = leer_tokens(dir_modelo)?;
    let mut lineas = Vec::new();
    for p in lista {
        // también al principio de una frase, con mayúscula
        let mut formas = vec![p.to_owned(), con_mayuscula(p)];
        formas.dedup();
        for f in formas {
            match trocear(&f, &tokens) {
                Some(t) => lineas.push(t.join(" ")),
                None => crate::log!("vocabulario: no sé escribir «{f}» con los tokens del modelo"),
            }
        }
    }
    let ruta = crate::config::dir_datos().join("vocabulario.txt");
    std::fs::create_dir_all(crate::config::dir_datos()).map_err(|e| e.to_string())?;
    std::fs::write(&ruta, lineas.join("\n") + "\n").map_err(|e| format!("{}: {e}", ruta.display()))?;
    Ok(Some(ruta))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn trocea_por_el_mas_largo() {
        let t: HashSet<String> = ["▁No", "▁no", "el", "ia", "e", "l", "i", "a", "▁help", "▁des", "k"].iter().map(|s| s.to_string()).collect();
        assert_eq!(trocear("Noelia", &t).unwrap(), ["▁No", "el", "ia"]);
        assert_eq!(trocear("help desk", &t).unwrap(), ["▁help", "▁des", "k"]);
        assert!(trocear("Zoe", &t).is_none());
        assert_eq!(con_mayuscula("help desk"), "Help desk");
    }
}
