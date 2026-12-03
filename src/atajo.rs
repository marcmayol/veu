//! Hook de teclado global. Dos modos:
//! - tecla sola: mantenerla = dictar; una pulsación corta, o teclear otra tecla mientras
//!   tanto, hace lo de siempre (el espacio escribe un espacio).
//! - combinación: con los modificadores pulsados, la tecla principal dicta mientras la mantienes.
//!
//! Esc mientras escucha cancela. Otra combinación enciende y apaga Veu.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::Duration;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::win::{self, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RELLENO, VK_RWIN, VK_SHIFT, enviar, pulsada};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Evento {
    Empezar,
    Terminar,
    Cancelar,
    Conmutar,
}

/// Una tecla o combinación ya traducida: modificadores (vk con el que se comprueba, vks que
/// cuentan como esa tecla), tecla principal y los vks que cuentan como ella.
#[derive(Clone, Debug, PartialEq)]
pub struct Combinacion {
    pub mods: Vec<(u32, Vec<u32>)>,
    pub vk: u32,
    pub conjunto: Vec<u32>,
}

fn modificador(nombre: &str) -> Option<(u32, Vec<u32>)> {
    Some(match nombre {
        "ctrl" | "control" => (VK_CONTROL, vec![0xA2, 0xA3, VK_CONTROL]),
        "alt" => (VK_MENU, vec![0xA4, 0xA5, VK_MENU]),
        "shift" | "mayus" | "mayús" => (VK_SHIFT, vec![0xA0, 0xA1, VK_SHIFT]),
        "win" => (VK_LWIN, vec![VK_LWIN, VK_RWIN]),
        _ => return None,
    })
}

fn tecla(nombre: &str) -> Option<u32> {
    let vk = match nombre {
        "espacio" | "space" => 0x20,
        "enter" | "intro" => 0x0D,
        "tab" => 0x09,
        "bloq mayus" | "bloq mayús" | "capslock" => 0x14,
        "insert" => 0x2D,
        "pausa" | "pause" => 0x13,
        "inicio" | "home" => 0x24,
        "fin" | "end" => 0x23,
        "menu" | "menú" => 0x5D,
        "bloq despl" | "scrolllock" => 0x91,
        _ => {
            if let Some(n) = nombre.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
                if (1..=24).contains(&n) {
                    return Some(0x6F + n);
                }
            }
            let mut cs = nombre.chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) if c.is_ascii_lowercase() => c.to_ascii_uppercase() as u32,
                (Some(c), None) if c.is_ascii_digit() => c as u32,
                _ => return None,
            }
        }
    };
    Some(vk)
}

pub fn parsear(texto: &str) -> Result<Combinacion, String> {
    let partes: Vec<String> = texto.split('+').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
    let Some(ultima) = partes.last() else { return Err("el atajo está vacío".into()) };
    let mut mods = vec![];
    for p in &partes[..partes.len() - 1] {
        mods.push(modificador(p).ok_or_else(|| format!("no conozco el modificador «{p}»"))?);
    }
    let (vk, conjunto) = if let Some((vk, c)) = modificador(ultima) {
        (vk, c)
    } else if let Some(vk) = tecla(ultima) {
        (vk, vec![vk])
    } else {
        return Err(format!("no conozco la tecla «{ultima}»"));
    };
    Ok(Combinacion { mods, vk, conjunto })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fase {
    Libre,
    Pendiente,
    Grabando,
}

pub struct Atajo {
    principal: Combinacion,
    conmutar: Option<Combinacion>,
    mantener: Duration,
    pub excluir: HashSet<String>,
    pub activo: bool,
    tragar_arriba: HashSet<u32>,
    fase: Fase,
    pulsacion: u64,
    salida: Sender<Evento>,
}

static ATAJO: Mutex<Option<Atajo>> = Mutex::new(None);

impl Atajo {
    pub fn nuevo(cfg: &crate::config::Config, salida: Sender<Evento>) -> Result<Self, String> {
        let conmutar = cfg.activar_desactivar.trim();
        Ok(Atajo {
            principal: parsear(&cfg.atajo)?,
            conmutar: if conmutar.is_empty() { None } else { Some(parsear(conmutar)?) },
            mantener: Duration::from_millis(cfg.mantener_ms),
            excluir: cfg.excluir_apps.iter().map(|a| a.to_lowercase()).collect(),
            activo: true,
            tragar_arriba: HashSet::new(),
            fase: Fase::Libre,
            pulsacion: 0,
            salida,
        })
    }

    fn excluida(&self) -> bool {
        !self.excluir.is_empty() && self.excluir.contains(&win::app_delante())
    }

    fn mandar(&self, e: Evento) {
        let _ = self.salida.send(e);
    }

    /// Devuelve true si hay que tragarse la tecla.
    fn tecla(&mut self, vk: u32, abajo: bool) -> bool {
        // --- activar / desactivar
        if !abajo && self.tragar_arriba.remove(&vk) {
            return true;
        }
        if let Some(c) = &self.conmutar {
            if abajo && c.conjunto.contains(&vk) && !c.mods.is_empty() && c.mods.iter().all(|(m, _)| pulsada(*m)) {
                self.tragar_arriba.insert(vk);
                enviar(&[(VK_RELLENO, false), (VK_RELLENO, true)]);
                self.mandar(Evento::Conmutar);
                return true;
            }
        }
        if !self.activo {
            return false;
        }
        // --- Esc cancela mientras escucha
        if self.fase == Fase::Grabando && vk == VK_ESCAPE && abajo {
            self.fase = Fase::Libre;
            self.mandar(Evento::Cancelar);
            return true;
        }

        let es_principal = self.principal.conjunto.contains(&vk);
        if self.principal.mods.is_empty() {
            return self.tecla_sola(vk, abajo, es_principal);
        }

        // --- modo combinación
        if es_principal && abajo {
            if self.fase == Fase::Grabando {
                return true;
            }
            if self.principal.mods.iter().all(|(m, _)| pulsada(*m)) && !self.excluida() {
                self.fase = Fase::Grabando;
                enviar(&[(VK_RELLENO, false), (VK_RELLENO, true)]);
                self.mandar(Evento::Empezar);
                return true;
            }
            return false;
        }
        if self.fase == Fase::Grabando && !abajo {
            let soltado_mod = self.principal.mods.iter().any(|(_, c)| c.contains(&vk));
            if es_principal || soltado_mod {
                self.fase = Fase::Libre;
                enviar(&[(VK_RELLENO, false), (VK_RELLENO, true)]);
                self.mandar(Evento::Terminar);
                return es_principal;
            }
        }
        false
    }

    fn tecla_sola(&mut self, vk: u32, abajo: bool, es_principal: bool) -> bool {
        let vk_p = self.principal.vk;
        if es_principal {
            if abajo {
                if self.fase == Fase::Libre {
                    if win::algun_modificador() || self.excluida() {
                        return false; // Ctrl+Espacio y compañía siguen funcionando
                    }
                    self.fase = Fase::Pendiente;
                    self.pulsacion += 1;
                    let (n, espera) = (self.pulsacion, self.mantener);
                    std::thread::spawn(move || {
                        std::thread::sleep(espera);
                        let mut g = ATAJO.lock().unwrap();
                        if let Some(a) = g.as_mut() {
                            if a.fase == Fase::Pendiente && a.pulsacion == n {
                                a.fase = Fase::Grabando;
                                a.mandar(Evento::Empezar);
                            }
                        }
                    });
                }
                return true; // las repeticiones también se tragan
            }
            return match self.fase {
                Fase::Pendiente => {
                    self.fase = Fase::Libre;
                    enviar(&[(vk_p, false), (vk_p, true)]); // toque corto = la tecla de siempre
                    true
                }
                Fase::Grabando => {
                    self.fase = Fase::Libre;
                    self.mandar(Evento::Terminar);
                    true
                }
                Fase::Libre => false,
            };
        }
        // otra tecla con la principal a medias: estabas escribiendo
        if self.fase == Fase::Pendiente && abajo {
            self.fase = Fase::Libre;
            enviar(&[(vk_p, false), (vk_p, true), (vk, false)]);
            return true;
        }
        false
    }
}

/// Aplica una configuración nueva sin reiniciar (conserva si está activado).
pub fn recargar(cfg: &crate::config::Config) -> Result<(), String> {
    let mut g = ATAJO.lock().unwrap();
    let Some(viejo) = g.as_ref() else { return Ok(()) };
    let mut nuevo = Atajo::nuevo(cfg, viejo.salida.clone())?;
    nuevo.activo = viejo.activo;
    *g = Some(nuevo);
    Ok(())
}

/// Cambia algo del atajo en marcha (encender/apagar, programas excluidos).
pub fn con<R>(f: impl FnOnce(&mut Atajo) -> R) -> Option<R> {
    ATAJO.lock().unwrap().as_mut().map(f)
}

unsafe extern "system" fn gancho(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode == 0 {
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if k.dwExtraInfo != win::MARCA {
            let abajo = wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN;
            let tragar = ATAJO.lock().ok().and_then(|mut g| g.as_mut().map(|a| a.tecla(k.vkCode, abajo))).unwrap_or(false);
            if tragar {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), ncode, wparam, lparam) }
}

/// Instala el hook y atiende sus mensajes. No vuelve.
pub fn bucle(atajo: Atajo) {
    *ATAJO.lock().unwrap() = Some(atajo);
    unsafe {
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(gancho), GetModuleHandleW(std::ptr::null()), 0);
        if h.is_null() {
            crate::log!("SetWindowsHookEx falló: {}", std::io::Error::last_os_error());
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn parsea_atajos() {
        assert_eq!(parsear("espacio").unwrap().vk, 0x20);
        let c = parsear("ctrl+alt+espacio").unwrap();
        assert_eq!(c.mods.len(), 2);
        assert_eq!(c.vk, 0x20);
        assert_eq!(parsear("F8").unwrap().vk, 0x77);
        assert_eq!(parsear("ctrl + shift + d").unwrap().vk, 'D' as u32);
        assert_eq!(parsear("ctrl+win").unwrap().conjunto, vec![VK_LWIN, VK_RWIN]);
        assert!(parsear("ctrl+nada").is_err());
    }
}
