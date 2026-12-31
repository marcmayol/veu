//! Veu: dictado por voz en cualquier ventana de Windows, 100 % local y en CPU.
//!
//! Mantén pulsado el atajo (por defecto, la barra espaciadora), habla y suelta: el texto
//! aparece donde esté el cursor. Una pulsación corta del espacio sigue escribiendo un
//! espacio. Esc mientras escucha cancela.
//!
//! VERSIÓN DE PRUEBA con TinyASR: no se instala; configuración, registro y modelo van junto al exe.

#![windows_subsystem = "windows"]

mod app;
mod atajo;
mod audio;
mod aviso;
mod config;
mod registro;
mod texto;
mod tiny;
mod win;

use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Threading::CreateMutexW;

const AYUDA: &str = "Veu: dictado por voz local.

Uso:
  veu                        lo arranca en la bandeja
  veu transcribir <wav>      transcribe un fichero de audio (prueba del motor)
  veu config                 dice dónde están la configuración, el registro y el modelo
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        registro::iniciar(false);
        let nombre: Vec<u16> = "Local\\VeuDictado\0".encode_utf16().collect();
        unsafe {
            CreateMutexW(std::ptr::null(), 0, nombre.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                mensaje("Ya hay un Veu abierto. Ciérralo desde su icono de la bandeja y vuelve a abrir este.");
                return;
            }
        }
        app::correr();
        return;
    }
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    registro::iniciar(true);
    if let Err(e) = linea_de_ordenes(&args) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn mensaje(texto: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let t: Vec<u16> = texto.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = "Veu\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

fn linea_de_ordenes(args: &[String]) -> Result<(), String> {
    match args[0].as_str() {
        "transcribir" => {
            let ruta = args.get(1).map(Path::new).ok_or("uso: veu transcribir <wav>")?;
            let cfg = config::Config::cargar();
            let t = std::time::Instant::now();
            let rec = tiny::Reconocedor::nuevo(&config::dir_modelo(), &cfg)?;
            eprintln!("modelo cargado en {:.1} s", t.elapsed().as_secs_f32());
            let audio = audio::leer_wav(ruta)?;
            let t = std::time::Instant::now();
            let texto = texto::pulir(&rec.transcribir(&audio)?, &cfg);
            eprintln!("{:.1} s de audio en {:.2} s", audio.len() as f32 / audio::SR as f32, t.elapsed().as_secs_f32());
            println!("{texto}");
        }
        "config" => {
            println!("configuración: {}", config::ruta_config().display());
            println!("registro:      {}", config::ruta_log().display());
            println!("modelo:        {}", config::dir_modelo().display());
        }
        "ayuda" | "-h" | "--help" => print!("{AYUDA}"),
        otro => return Err(format!("no conozco «{otro}»\n\n{AYUDA}")),
    }
    Ok(())
}
