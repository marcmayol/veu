//! Configuración en %APPDATA%\Veu\veu.json. Se crea la primera vez con los valores
//! por defecto y una explicación de cada campo (las claves que empiezan por «_»).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};

pub const TERMINALES: [&str; 7] =
    ["WindowsTerminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "wezterm-gui.exe", "alacritty.exe"];

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Config {
    pub atajo: String,
    pub mantener_ms: u64,
    pub punto_final: bool,
    pub reemplazos: BTreeMap<String, String>,
    pub vocabulario: Vec<String>,
    pub peso_vocabulario: f32,
    pub excluir_apps: Vec<String>,
    pub activar_desactivar: String,
    pub hilos: i32,
    pub microfono: Option<String>,
    pub arrancar_con_windows: bool,
    pub guardar_audio: bool,
}

impl Default for Config {
    fn default() -> Self {
        let reemplazos = [("Campous", "Compose"), ("que histore", "keystore"), ("que historie", "keystore"), ("camit", "commit"), ("Lora", "LoRA")];
        Config {
            atajo: "espacio".into(),
            mantener_ms: 350,
            punto_final: true,
            reemplazos: reemplazos.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            vocabulario: Vec::new(),
            peso_vocabulario: 1.5,
            excluir_apps: TERMINALES.iter().map(|t| t.to_string()).collect(),
            activar_desactivar: "ctrl+alt+espacio".into(),
            hilos: 4,
            microfono: None,
            arrancar_con_windows: true,
            guardar_audio: false,
        }
    }
}

fn defecto() -> Value {
    json!({
        "atajo": "espacio",
        "_atajo": "Una tecla sola ('espacio', 'f8', 'bloq mayus'...) se mantiene pulsada para dictar y si la tocas rápido hace lo de siempre. O una combinación: 'alt+espacio', 'ctrl+win', 'ctrl+shift+d'...",
        "mantener_ms": 350,
        "_mantener_ms": "Cuánto hay que mantener una tecla sola para que empiece a escuchar.",
        "punto_final": true,
        "_punto_final": "false quita el punto del final (cómodo para buscadores).",
        "reemplazos": {
            "Campous": "Compose",
            "que histore": "keystore",
            "que historie": "keystore",
            "camit": "commit",
            "Lora": "LoRA"
        },
        "_reemplazos": "Palabra o frase que entiende mal -> la buena. No distingue mayúsculas.",
        "vocabulario": [],
        "_vocabulario": "Nombres y palabras que usas y Veu no conoce, escritos como los quieres: [\"Itziar\", \"LangChain\", \"help desk\"]. Veu los prefiere al reconocer. Úsalo cuando cada vez entiende algo distinto; si siempre se equivoca igual, basta un reemplazo.",
        "peso_vocabulario": 1.5,
        "_peso_vocabulario": "Cuánto prefiere el vocabulario. Súbelo (2, 3) si aún no lo coge; bájalo si mete esas palabras donde no van.",
        "excluir_apps": TERMINALES,
        "_excluir_apps": "Programas donde Veu no hace nada. Por defecto los terminales, donde Claude Code y otros agentes ya tienen su propio dictado. [] para dictar en todas partes.",
        "activar_desactivar": "ctrl+alt+espacio",
        "_activar_desactivar": "Combinación que enciende y apaga Veu. \"\" para no usar ninguna.",
        "hilos": 4,
        "microfono": null,
        "_microfono": "null = el predeterminado de Windows; o parte de su nombre.",
        "arrancar_con_windows": true,
        "guardar_audio": false,
        "_guardar_audio": "true guarda los 50 últimos dictados (audio y texto) en %LOCALAPPDATA%\\Veu\\grabaciones, para probar mejoras con tu voz. No salen de tu PC."
    })
}

fn appdata(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// %LOCALAPPDATA%\Veu: motor, modelo y registro.
pub fn dir_datos() -> PathBuf {
    appdata("LOCALAPPDATA").join("Veu")
}

/// Donde se instala el programa.
pub fn dir_programa() -> PathBuf {
    appdata("LOCALAPPDATA").join("Programs").join("Veu")
}

pub fn ruta_config() -> PathBuf {
    appdata("APPDATA").join("Veu").join("veu.json")
}

pub fn ruta_log() -> PathBuf {
    dir_datos().join("veu.log")
}

fn leer_disco() -> Option<Value> {
    let texto = std::fs::read_to_string(ruta_config()).ok()?;
    match serde_json::from_str(texto.trim_start_matches('\u{feff}')) {
        Ok(v) => Some(v),
        Err(e) => {
            crate::log!("veu.json no se puede leer: {e}");
            None
        }
    }
}

fn escribir_disco(v: &Value) {
    let ruta = ruta_config();
    if let Some(d) = ruta.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(v) {
        let _ = std::fs::write(ruta, t);
    }
}

impl Config {
    pub fn cargar() -> Self {
        if !ruta_config().exists() {
            // La versión en Python guardaba veu.json junto a veu.py, en %USERPROFILE%\Veu
            let vieja = appdata("USERPROFILE").join("Veu").join("veu.json");
            let mut v = defecto();
            if let Some(antigua) = std::fs::read_to_string(&vieja).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                if let (Some(o), Some(a)) = (v.as_object_mut(), antigua.as_object()) {
                    for (k, val) in a {
                        o.insert(k.clone(), val.clone());
                    }
                }
                crate::log!("configuración traída de {}", vieja.display());
            }
            escribir_disco(&v);
        }
        let mut v = defecto();
        if let (Some(o), Some(Value::Object(d))) = (v.as_object_mut(), leer_disco()) {
            // Las opciones nuevas de una versión nueva se añaden al fichero para que se vean
            let faltan = o.keys().any(|k| !d.contains_key(k));
            for (k, val) in d {
                o.insert(k, val);
            }
            if faltan {
                escribir_disco(&v);
            }
        }
        serde_json::from_value(v).unwrap_or_else(|e| {
            crate::log!("veu.json tiene un valor no válido ({e}); uso los de por defecto");
            Config::default()
        })
    }

    /// Cambia un campo en el fichero sin tocar el resto (ni los comentarios).
    pub fn guardar_campo(clave: &str, valor: Value) {
        let mut v = leer_disco().unwrap_or_else(defecto);
        if let Some(o) = v.as_object_mut() {
            o.insert(clave.to_owned(), valor);
        }
        escribir_disco(&v);
    }

    pub fn dictar_en_terminales(&self) -> bool {
        !TERMINALES.iter().any(|t| self.excluir_apps.iter().any(|a| a.eq_ignore_ascii_case(t)))
    }
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn por_defecto() {
        let c = super::Config::default();
        assert_eq!(c.atajo, "espacio");
        assert_eq!(c.mantener_ms, 350);
        assert!(!c.dictar_en_terminales());
        // el fichero que se escribe la primera vez dice lo mismo
        let f: super::Config = serde_json::from_value(super::defecto()).unwrap();
        assert_eq!(f.reemplazos, c.reemplazos);
        assert_eq!(f.excluir_apps, c.excluir_apps);
        assert_eq!(f.activar_desactivar, c.activar_desactivar);
    }
}
