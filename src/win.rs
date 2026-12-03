//! Lo que se le pide a Windows: simular teclas, el portapapeles y qué programa está delante.

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// dwExtraInfo de nuestras pulsaciones simuladas, para que el hook las deje pasar.
pub const MARCA: usize = 0x5645_5521;

pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_MENU: u32 = 0x12;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_ESCAPE: u32 = 0x1B;
/// Tecla sin asignar: evita que Alt o Win soltados solos abran el menú o Inicio.
pub const VK_RELLENO: u32 = 0xE8;

pub fn pulsada(vk: u32) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

pub fn algun_modificador() -> bool {
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_SHIFT].iter().any(|&v| pulsada(v))
}

/// Envía (vk, soltar) en orden, marcadas para que el hook las ignore.
pub fn enviar(teclas: &[(u32, bool)]) {
    let v: Vec<INPUT> = teclas
        .iter()
        .map(|&(vk, arriba)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk as u16, wScan: 0, dwFlags: if arriba { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: MARCA },
            },
        })
        .collect();
    unsafe {
        SendInput(v.len() as u32, v.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Nombre del ejecutable de la ventana que está delante, en minúsculas («notepad.exe»).
pub fn app_delante() -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        if !ok {
            return String::new();
        }
        let ruta = String::from_utf16_lossy(&buf[..n as usize]);
        ruta.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

// ------------------------------------------------------------------ portapapeles

const CF_UNICODETEXT: u32 = 13;

fn abrir_portapapeles() -> bool {
    for _ in 0..20 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn leer_portapapeles() -> Option<String> {
    if !abrir_portapapeles() {
        return None;
    }
    unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        let r = if h.is_null() {
            None
        } else {
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                None
            } else {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(h);
                Some(s)
            }
        };
        CloseClipboard();
        r
    }
}

fn poner_portapapeles(texto: &str) -> Result<(), String> {
    if !abrir_portapapeles() {
        return Err("el portapapeles está ocupado".into());
    }
    unsafe {
        EmptyClipboard();
        let w: Vec<u16> = texto.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = w.len() * 2;
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            GlobalUnlock(h);
            if SetClipboardData(CF_UNICODETEXT, h as HANDLE).is_null() {
                GlobalFree(h);
            }
        }
        // Que el dictado no quede en el historial de Win+V ni se sincronice
        let nombre: Vec<u16> = "ExcludeClipboardContentFromMonitorProcessing\0".encode_utf16().collect();
        let fmt = RegisterClipboardFormatW(nombre.as_ptr());
        let h2 = GlobalAlloc(GMEM_MOVEABLE, 4);
        if !h2.is_null() && SetClipboardData(fmt, h2 as HANDLE).is_null() {
            GlobalFree(h2);
        }
        CloseClipboard();
    }
    Ok(())
}

/// Escribe el texto donde esté el cursor: lo pone en el portapapeles, pulsa Ctrl+V y
/// deja el portapapeles como estaba.
pub fn pegar(texto: &str) -> Result<(), String> {
    // Espera a que sueltes los modificadores, o Ctrl+V llegaría como Ctrl+Alt+V
    let fin = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < fin && algun_modificador() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let anterior = leer_portapapeles();
    poner_portapapeles(texto)?;
    enviar(&[(VK_CONTROL, false), (0x56, false), (0x56, true), (VK_CONTROL, true)]);
    // Teams y otras apps Electron leen el portapapeles con retraso
    std::thread::sleep(Duration::from_millis(350));
    if let Some(a) = anterior {
        let _ = poner_portapapeles(&a);
    }
    Ok(())
}
