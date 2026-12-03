//! Registro mínimo: una línea con fecha por mensaje en %LOCALAPPDATA%\Veu\veu.log.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static FICHERO: Mutex<Option<File>> = Mutex::new(None);
static TAMBIEN_CONSOLA: AtomicBool = AtomicBool::new(false);

pub fn iniciar(consola: bool) {
    TAMBIEN_CONSOLA.store(consola, Ordering::Relaxed);
    let ruta = crate::config::ruta_log();
    if let Some(dir) = ruta.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Que no crezca sin fin: si pasa de 2 MB, empieza de cero.
    if std::fs::metadata(&ruta).map(|m| m.len() > 2_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&ruta);
    }
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(ruta) {
        *FICHERO.lock().unwrap() = Some(f);
    }
    std::panic::set_hook(Box::new(|info| {
        escribir(&format!("ERROR pánico: {info}"));
    }));
}

pub fn escribir(msg: &str) {
    let linea = format!("{} {msg}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    if let Ok(mut g) = FICHERO.lock() {
        if let Some(f) = g.as_mut() {
            let _ = f.write_all(linea.as_bytes());
        }
    }
    if TAMBIEN_CONSOLA.load(Ordering::Relaxed) {
        eprint!("{linea}");
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::registro::escribir(&format!($($t)*)) };
}
