//! La app: el hook de teclado en su hilo, la grabación en otro, la transcripción en
//! otro, y la bandeja y la pastilla en el hilo principal.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage,
};

use crate::atajo::{self, Atajo, Evento};
use crate::audio::{self, Grabacion, SR};
use crate::aviso::{self, AMBAR, GRIS, ROJO, VERDE};
use crate::config::{Config, TERMINALES, ruta_config};
use crate::sherpa::Reconocedor;
use crate::{instalar, recursos, sherpa, texto, vocabulario, win};

// ------------------------------------------------------------------ motor

type Listo = Option<Result<Arc<Reconocedor>, String>>;

#[derive(Default)]
struct Motor {
    estado: Mutex<Listo>,
    cv: Condvar,
}

impl Motor {
    /// Carga el modelo con el vocabulario de `cfg`. Si ya había uno, se sigue usando
    /// hasta que el nuevo está listo.
    fn cargar(&self, cfg: &Config) {
        let t = Instant::now();
        let r = recursos::preparar().and_then(|(bin, modelo)| {
            sherpa::cargar(&bin)?;
            let fichero = vocabulario::preparar(&cfg.vocabulario, &modelo)?;
            let rec = Reconocedor::nuevo(&modelo, cfg.hilos, fichero.as_deref().map(|f| (f, cfg.peso_vocabulario)))?;
            crate::log!(
                "modelo cargado de {} en {:.1} s, vocabulario de {} palabras",
                modelo.display(),
                t.elapsed().as_secs_f32(),
                cfg.vocabulario.len()
            );
            Ok(Arc::new(rec))
        });
        if let Err(e) = &r {
            crate::log!("no se pudo cargar el modelo: {e}");
        }
        let mut g = self.estado.lock().unwrap();
        if r.is_err() && matches!(*g, Some(Ok(_))) {
            return; // nos quedamos con el que funcionaba
        }
        *g = Some(r);
        self.cv.notify_all();
    }

    fn listo(&self) -> bool {
        self.estado.lock().unwrap().is_some()
    }

    fn esperar(&self) -> Result<Arc<Reconocedor>, String> {
        let mut g = self.estado.lock().unwrap();
        while g.is_none() {
            g = self.cv.wait(g).unwrap();
        }
        g.as_ref().unwrap().clone()
    }
}

// ------------------------------------------------------------------ hilos

static ACTIVO: AtomicBool = AtomicBool::new(true);

fn hilo_dictado(rx: Receiver<Evento>, cfg: Arc<Mutex<Config>>, motor: Arc<Motor>, a_texto: Sender<Vec<f32>>) {
    let mut grab: Option<Grabacion> = None;
    for ev in rx {
        match ev {
            Evento::Empezar => {
                if !motor.listo() {
                    crate::log!("dictado antes de que el modelo esté listo");
                }
                let mic = cfg.lock().unwrap().microfono.clone();
                match Grabacion::empezar(mic.as_deref()) {
                    Ok(g) => {
                        grab = Some(g);
                        let texto = if motor.listo() { "Escuchando…   Esc cancela" } else { "Escuchando… (Veu aún está cargando)" };
                        aviso::mostrar(texto, ROJO, true);
                    }
                    Err(e) => {
                        crate::log!("micrófono: {e}");
                        aviso::avisar(&format!("Sin micrófono: {e}"), GRIS, 2500);
                    }
                }
            }
            Evento::Terminar => {
                let Some(g) = grab.take() else { continue };
                let mut audio = g.parar();
                if let Some(wav) = std::env::var_os("VEU_PRUEBA_WAV") {
                    // solo para pruebas automáticas
                    match audio::leer_wav(&PathBuf::from(wav)) {
                        Ok(a) => audio = a,
                        Err(e) => crate::log!("VEU_PRUEBA_WAV: {e}"),
                    }
                }
                if audio.len() < SR * 3 / 10 {
                    aviso::ocultar(0);
                    continue;
                }
                aviso::mostrar("Escribiendo…", AMBAR, false);
                let _ = a_texto.send(audio);
            }
            Evento::Cancelar => {
                if let Some(g) = grab.take() {
                    g.parar();
                }
                aviso::avisar("Cancelado", GRIS, 700);
            }
            Evento::Conmutar => {
                let activo = !ACTIVO.load(Ordering::Relaxed);
                ACTIVO.store(activo, Ordering::Relaxed);
                atajo::con(|a| a.activo = activo);
                if activo {
                    aviso::avisar("Veu activado", VERDE, 1200);
                } else {
                    aviso::avisar("Veu desactivado", GRIS, 1200);
                }
            }
        }
    }
}

fn hilo_texto(rx: Receiver<Vec<f32>>, cfg: Arc<Mutex<Config>>, motor: Arc<Motor>) {
    for audio in rx {
        let rec = match motor.esperar() {
            Ok(r) => r,
            Err(e) => {
                aviso::avisar(&format!("Error del modelo: {e}"), GRIS, 4000);
                continue;
            }
        };
        let t = Instant::now();
        let bruto = rec.transcribir(&audio);
        let c = cfg.lock().unwrap().clone();
        let texto = texto::pulir(&bruto, &c);
        crate::log!("{:.1} s de audio en {:.2} s: {texto:?}", audio.len() as f32 / SR as f32, t.elapsed().as_secs_f32());
        if c.guardar_audio {
            guardar_grabacion(&audio, &bruto);
        }
        if !texto.is_empty() {
            if let Err(e) = win::pegar(&texto) {
                crate::log!("pegar: {e}");
                aviso::avisar(&format!("Error: {e}"), GRIS, 3000);
                continue;
            }
        }
        aviso::ocultar(0);
    }
}

/// Guarda el dictado (wav de 16 kHz y lo que entendió) y deja solo los 50 últimos.
fn guardar_grabacion(audio: &[f32], texto: &str) {
    let dir = crate::config::dir_datos().join("grabaciones");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let base = dir.join(chrono::Local::now().format("%Y%m%d-%H%M%S").to_string());
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    if let Ok(mut w) = hound::WavWriter::create(base.with_extension("wav"), spec) {
        for &s in audio {
            let _ = w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        let _ = w.finalize();
    }
    let _ = std::fs::write(base.with_extension("txt"), texto);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut wavs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "wav")).collect();
        wavs.sort();
        let sobran = wavs.len().saturating_sub(50);
        for p in &wavs[..sobran] {
            let _ = std::fs::remove_file(p);
            let _ = std::fs::remove_file(p.with_extension("txt"));
        }
    }
}

// ------------------------------------------------------------------ icono

/// Círculo de color con un micrófono blanco. RGBA, `lado`×`lado`, con antialiasing.
pub fn pintar_icono(color: [u8; 3], lado: u32) -> Vec<u8> {
    const SS: u32 = 4;
    let escala = 64.0 / lado as f32;
    let mut px = Vec::with_capacity((lado * lado * 4) as usize);
    let blanco_en = |x: f32, y: f32| -> bool {
        // cápsula del micro: rectángulo redondeado 24..40 × 14..40, radio 8
        let cx = x.clamp(32.0, 32.0);
        let cy = y.clamp(22.0, 32.0);
        let capsula = (x - cx).hypot(y - cy) <= 8.0;
        // arco inferior: elipse centrada en (32,36), radios 15×12, grosor 4
        let (dx, dy) = ((x - 32.0) / 15.0, (y - 36.0) / 12.0);
        let r = dx.hypot(dy);
        let arco = y >= 36.0 && (r - 1.0).abs() * 13.5 <= 2.0;
        // pie
        let pie = (x - 32.0).abs() <= 2.0 && (47.0..=54.0).contains(&y);
        capsula || arco || pie
    };
    for y in 0..lado {
        for x in 0..lado {
            let (mut fondo, mut blanco) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = (x as f32 + (sx as f32 + 0.5) / SS as f32) * escala;
                    let fy = (y as f32 + (sy as f32 + 0.5) / SS as f32) * escala;
                    if (fx - 32.0).hypot(fy - 32.0) > 28.0 {
                        continue;
                    }
                    if blanco_en(fx, fy) {
                        blanco += 1;
                    } else {
                        fondo += 1;
                    }
                }
            }
            let total = (SS * SS) as f32;
            let cubre = (fondo + blanco) as f32 / total;
            let w = if fondo + blanco > 0 { blanco as f32 / (fondo + blanco) as f32 } else { 0.0 };
            for c in color {
                px.push((c as f32 * (1.0 - w) + 255.0 * w).round() as u8);
            }
            px.push((cubre * 255.0).round() as u8);
        }
    }
    px
}

fn icono(color: [u8; 3]) -> Icon {
    Icon::from_rgba(pintar_icono(color, 32), 32, 32).expect("icono")
}

// ------------------------------------------------------------------ bandeja

fn fecha_config() -> Option<SystemTime> {
    std::fs::metadata(ruta_config()).and_then(|m| m.modified()).ok()
}

fn texto_atajo(cfg: &Config) -> String {
    format!("Dictar: mantén «{}»", cfg.atajo)
}

fn texto_activado(cfg: &Config) -> String {
    if cfg.activar_desactivar.trim().is_empty() { "Activado".into() } else { format!("Activado ({})", cfg.activar_desactivar) }
}

pub fn correr() {
    let cfg0 = Config::cargar();
    let cfg = Arc::new(Mutex::new(cfg0.clone()));
    instalar::arranque_con_windows(cfg0.arrancar_con_windows);

    // Otro veu.exe (al instalar una versión nueva) nos pide salir con este evento
    let nombre: Vec<u16> = instalar::EVENTO_SALIR.encode_utf16().chain(std::iter::once(0)).collect();
    let salir = unsafe { CreateEventW(std::ptr::null(), 1, 0, nombre.as_ptr()) } as usize;

    let motor = Arc::new(Motor::default());
    {
        let (m, c) = (motor.clone(), cfg0.clone());
        std::thread::spawn(move || m.cargar(&c));
    }
    let (tx_ev, rx_ev) = mpsc::channel();
    let (tx_audio, rx_audio) = mpsc::channel();
    {
        let (c, m) = (cfg.clone(), motor.clone());
        std::thread::spawn(move || hilo_dictado(rx_ev, c, m, tx_audio));
    }
    {
        let (c, m) = (cfg.clone(), motor.clone());
        std::thread::spawn(move || hilo_texto(rx_audio, c, m));
    }
    match Atajo::nuevo(&cfg0, tx_ev.clone()) {
        Ok(a) => {
            std::thread::spawn(move || atajo::bucle(a));
        }
        Err(e) => {
            crate::log!("atajo: {e}");
            aviso::avisar(&format!("Atajo no válido en veu.json: {e}"), GRIS, 6000);
        }
    }

    aviso::crear();

    let i_atajo = MenuItem::new(texto_atajo(&cfg0), false, None);
    let i_activo = CheckMenuItem::new(texto_activado(&cfg0), true, true, None);
    let i_terminal = CheckMenuItem::new("Dictar también en terminales", true, cfg0.dictar_en_terminales(), None);
    let i_arranque = CheckMenuItem::new("Arrancar con Windows", true, cfg0.arrancar_con_windows, None);
    let i_config = MenuItem::new("Configuración…", true, None);
    let i_registro = MenuItem::new("Ver el registro", true, None);
    let i_salir = MenuItem::new("Salir", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &i_atajo,
        &i_activo,
        &i_terminal,
        &PredefinedMenuItem::separator(),
        &i_arranque,
        &i_config,
        &i_registro,
        &PredefinedMenuItem::separator(),
        &i_salir,
    ]);
    let bandeja = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Veu · cargando…")
        .with_icon(icono(AMBAR))
        .build()
        .expect("icono de la bandeja");
    crate::log!("Veu {} arrancado, atajo={}", env!("CARGO_PKG_VERSION"), cfg0.atajo);

    let mut fecha = fecha_config();
    let mut ultima_revision = Instant::now();
    let mut visto = (String::new(), [0u8; 3]);
    loop {
        unsafe {
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 100, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if salir != 0 && WaitForSingleObject(salir as _, 0) == 0 {
                crate::log!("Veu cerrado para actualizarse");
                return;
            }
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == *i_activo.id() {
                let _ = tx_ev.send(Evento::Conmutar);
            } else if ev.id == *i_terminal.id() {
                let si = i_terminal.is_checked();
                let mut c = cfg.lock().unwrap();
                let mut excl: Vec<String> =
                    c.excluir_apps.iter().filter(|a| !TERMINALES.iter().any(|t| t.eq_ignore_ascii_case(a))).cloned().collect();
                if !si {
                    excl.extend(TERMINALES.iter().map(|t| t.to_string()));
                }
                c.excluir_apps = excl.clone();
                atajo::con(|a| a.excluir = excl.iter().map(|x| x.to_lowercase()).collect());
                Config::guardar_campo("excluir_apps", json!(excl));
                fecha = fecha_config();
            } else if ev.id == *i_arranque.id() {
                let si = i_arranque.is_checked();
                instalar::arranque_con_windows(si);
                cfg.lock().unwrap().arrancar_con_windows = si;
                Config::guardar_campo("arrancar_con_windows", json!(si));
                fecha = fecha_config();
            } else if ev.id == *i_config.id() {
                let _ = std::process::Command::new("notepad.exe").arg(ruta_config()).spawn();
            } else if ev.id == *i_registro.id() {
                let _ = std::process::Command::new("notepad.exe").arg(crate::config::ruta_log()).spawn();
            } else if ev.id == *i_salir.id() {
                crate::log!("Veu cerrado");
                return;
            }
        }
        // Si cambias veu.json, se aplica al guardarlo, sin reiniciar
        if ultima_revision.elapsed() >= Duration::from_secs(1) {
            ultima_revision = Instant::now();
            let ahora = fecha_config();
            if ahora != fecha {
                fecha = ahora;
                let nueva = Config::cargar();
                match atajo::recargar(&nueva) {
                    Ok(()) => {
                        crate::log!("configuración recargada");
                        aviso::avisar("Configuración aplicada", VERDE, 1200);
                    }
                    Err(e) => aviso::avisar(&format!("Atajo no válido en veu.json: {e}"), GRIS, 4000),
                }
                i_atajo.set_text(texto_atajo(&nueva));
                i_activo.set_text(texto_activado(&nueva));
                i_terminal.set_checked(nueva.dictar_en_terminales());
                i_arranque.set_checked(nueva.arrancar_con_windows);
                instalar::arranque_con_windows(nueva.arrancar_con_windows);
                let antes = cfg.lock().unwrap().clone();
                if antes.vocabulario != nueva.vocabulario || antes.peso_vocabulario != nueva.peso_vocabulario || antes.hilos != nueva.hilos {
                    // el modelo se rehace en segundo plano; mientras, sigue el de antes
                    let (m, c) = (motor.clone(), nueva.clone());
                    std::thread::spawn(move || m.cargar(&c));
                }
                *cfg.lock().unwrap() = nueva;
            }
        }
        // icono y descripción
        let activo = ACTIVO.load(Ordering::Relaxed);
        i_activo.set_checked(activo);
        let descarga = recursos::ESTADO.lock().unwrap().clone();
        let (tip, color) = match motor.estado.lock().unwrap().as_ref() {
            None if !descarga.is_empty() => (format!("Veu · {descarga}"), AMBAR),
            None => ("Veu · cargando el modelo…".into(), AMBAR),
            Some(Err(e)) => (format!("Veu · error: {e}"), GRIS),
            Some(Ok(_)) if !activo => ("Veu · desactivado".into(), GRIS),
            Some(Ok(_)) => (format!("Veu · dictado local · mantén «{}»", cfg.lock().unwrap().atajo), ROJO),
        };
        if (tip.clone(), color) != visto {
            if color != visto.1 {
                let _ = bandeja.set_icon(Some(icono(color)));
            }
            let _ = bandeja.set_tooltip(Some(tip.chars().take(127).collect::<String>()));
            visto = (tip, color);
        }
    }
}
