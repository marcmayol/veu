//! Veu: dictado por voz en cualquier ventana de Windows, 100 % local y en CPU.
//!
//! Mantén pulsado el atajo (por defecto, la barra espaciadora), habla y suelta: el texto
//! aparece donde esté el cursor. Una pulsación corta del espacio sigue escribiendo un
//! espacio. Esc mientras escucha cancela.
//!
//! Abrir veu.exe desde cualquier carpeta lo instala para el usuario actual y lo arranca.

#![windows_subsystem = "windows"]

mod app;
mod atajo;
mod audio;
mod aviso;
mod config;
mod instalar;
mod recursos;
mod registro;
mod sherpa;
mod texto;
mod vocabulario;
mod win;

use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Threading::CreateMutexW;

const AYUDA: &str = "Veu: dictado por voz local.

Uso:
  veu                        lo instala (si hace falta) y lo arranca en la bandeja
  veu transcribir <wav>      transcribe un fichero de audio (prueba del motor)
  veu preparar               descarga el motor y el modelo si faltan
  veu config                 dice dónde están la configuración, el registro y el modelo
  veu desinstalar            lo quita del equipo (la configuración se queda)
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        registro::iniciar(false);
        if !instalar::es_la_instalada() && std::env::var_os("VEU_SIN_INSTALAR").is_none() {
            let cfg = config::Config::cargar();
            if let Err(e) = instalar::instalar(cfg.arrancar_con_windows) {
                crate::log!("no se pudo instalar: {e}");
                mensaje(&format!("No se pudo instalar Veu:\n\n{e}"));
            }
            return;
        }
        let nombre: Vec<u16> = "Local\\VeuDictado\0".encode_utf16().collect();
        unsafe {
            CreateMutexW(std::ptr::null(), 0, nombre.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return; // ya hay uno en marcha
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
            let (bin, modelo) = recursos::preparar()?;
            sherpa::cargar(&bin)?;
            let t = std::time::Instant::now();
            let fichero = vocabulario::preparar(&cfg.vocabulario, &modelo)?;
            let rec = sherpa::Reconocedor::nuevo(&modelo, cfg.hilos, fichero.as_deref().map(|f| (f, cfg.peso_vocabulario)))?;
            eprintln!("modelo cargado en {:.1} s", t.elapsed().as_secs_f32());
            let audio = audio::leer_wav(ruta)?;
            let t = std::time::Instant::now();
            let texto = texto::pulir(&rec.transcribir(&audio), &cfg);
            eprintln!("{:.1} s de audio en {:.2} s", audio.len() as f32 / audio::SR as f32, t.elapsed().as_secs_f32());
            println!("{texto}");
        }
        "preparar" => {
            let (bin, modelo) = recursos::preparar()?;
            println!("motor:  {}\nmodelo: {}", bin.display(), modelo.display());
        }
        "config" => {
            println!("configuración: {}", config::ruta_config().display());
            println!("registro:      {}", config::ruta_log().display());
            println!("programa:      {}", instalar::exe_instalado().display());
            println!("motor:         {:?}", recursos::buscar_motor());
            println!("modelo:        {:?}", recursos::buscar_modelo());
        }
        "desinstalar" => {
            instalar::desinstalar();
            println!("Veu desinstalado.");
        }
        "ayuda" | "-h" | "--help" => print!("{AYUDA}"),
        otro => return Err(format!("no conozco «{otro}»\n\n{AYUDA}")),
    }
    Ok(())
}
