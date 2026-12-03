//! El motor (sherpa-onnx, dos DLL) y el modelo (Parakeet TDT 0.6b v3 int8, ~640 MB).
//! Si ya están en el equipo (de Debrief o de la versión en Python) se usan esos; si no,
//! se descargan la primera vez a %LOCALAPPDATA%\Veu con curl.exe y tar.exe, que vienen
//! con Windows 10 y 11.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use crate::config::dir_datos;

const SHERPA: &str = "v2.0.3";
const BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";
const MODELO: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const SIN_VENTANA: u32 = 0x0800_0000; // CREATE_NO_WINDOW

/// Qué está haciendo ahora (para el icono de la bandeja). Vacío = nada.
pub static ESTADO: Mutex<String> = Mutex::new(String::new());

fn estado(s: &str) {
    *ESTADO.lock().unwrap() = s.to_owned();
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default()
}

fn dirs_motor() -> Vec<PathBuf> {
    vec![dir_datos().join("bin"), local().join("Debrief").join("bin")]
}

fn dirs_modelo() -> Vec<PathBuf> {
    let mut v = vec![dir_datos().join("modelos").join("parakeet"), local().join("Debrief").join("modelos").join("parakeet")];
    if let Some(h) = std::env::var_os("USERPROFILE") {
        v.push(PathBuf::from(h).join("Veu").join("modelo"));
    }
    v.push(PathBuf::from(r"D:\Veu\asr").join(MODELO));
    v
}

pub fn buscar_motor() -> Option<PathBuf> {
    dirs_motor().into_iter().find(|d| d.join("sherpa-onnx-c-api.dll").exists() && d.join("onnxruntime.dll").exists())
}

pub fn buscar_modelo() -> Option<PathBuf> {
    dirs_modelo().into_iter().find(|d| {
        ["tokens.txt", "encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx"].iter().all(|f| d.join(f).exists())
    })
}

fn descargar(url: &str, destino: &Path) -> Result<(), String> {
    crate::log!("descargando {url}");
    for intento in 1..=10 {
        // --ssl-no-revoke: algunos proxies corporativos no dejan comprobar la revocación
        // -C -: si la conexión se corta, sigue donde se quedó
        let st = Command::new("curl.exe")
            .args(["-sSL", "--ssl-no-revoke", "--retry", "3", "-C", "-", "-o"])
            .arg(destino)
            .arg(url)
            .creation_flags(SIN_VENTANA)
            .status()
            .map_err(|e| format!("no puedo ejecutar curl.exe: {e}"))?;
        if st.success() {
            return Ok(());
        }
        crate::log!("descarga cortada, reintento ({intento})");
    }
    Err(format!("no se pudo descargar {url}"))
}

fn descomprimir(fichero: &Path, en: &Path) -> Result<(), String> {
    let st = Command::new("tar.exe")
        .arg("-xjf")
        .arg(fichero)
        .arg("-C")
        .arg(en)
        .creation_flags(SIN_VENTANA)
        .status()
        .map_err(|e| format!("no puedo ejecutar tar.exe: {e}"))?;
    if st.success() { Ok(()) } else { Err(format!("no se pudo descomprimir {}", fichero.display())) }
}

fn copiar(de: &Path, a: &Path, ficheros: &[&str]) -> Result<(), String> {
    std::fs::create_dir_all(a).map_err(|e| e.to_string())?;
    for f in ficheros {
        std::fs::copy(de.join(f), a.join(f)).map_err(|e| format!("{f}: {e}"))?;
    }
    Ok(())
}

/// Devuelve (carpeta del motor, carpeta del modelo), descargando lo que falte.
pub fn preparar() -> Result<(PathBuf, PathBuf), String> {
    let motor = buscar_motor();
    let modelo = buscar_modelo();
    if let (Some(a), Some(b)) = (&motor, &modelo) {
        return Ok((a.clone(), b.clone()));
    }
    let tmp = dir_datos().join("descarga");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let r = (|| {
        let motor = match motor {
            Some(m) => m,
            None => {
                estado("Descargando el motor de voz…");
                let nombre = format!("sherpa-onnx-{SHERPA}-win-x64-shared-MT-Release-no-tts");
                let f = tmp.join("sherpa.tar.bz2");
                descargar(&format!("{BASE}/{SHERPA}/{nombre}.tar.bz2"), &f)?;
                descomprimir(&f, &tmp)?;
                let bin = dir_datos().join("bin");
                copiar(&tmp.join(&nombre).join("lib"), &bin, &["sherpa-onnx-c-api.dll", "onnxruntime.dll"])?;
                bin
            }
        };
        let modelo = match modelo {
            Some(m) => m,
            None => {
                estado("Descargando el modelo de voz (640 MB, solo la primera vez)…");
                let f = tmp.join("parakeet.tar.bz2");
                descargar(&format!("{BASE}/asr-models/{MODELO}.tar.bz2"), &f)?;
                estado("Descomprimiendo el modelo de voz…");
                descomprimir(&f, &tmp)?;
                let dir = dir_datos().join("modelos").join("parakeet");
                copiar(
                    &tmp.join(MODELO),
                    &dir,
                    &["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"],
                )?;
                dir
            }
        };
        Ok((motor, modelo))
    })();
    if r.is_ok() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    estado("");
    r
}
