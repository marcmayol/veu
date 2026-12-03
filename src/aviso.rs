//! Pastilla flotante abajo en el centro de la pantalla: un punto de color que palpita
//! con la voz y un texto. Nunca roba el foco (WS_EX_NOACTIVATE) y no sale en la barra
//! de tareas. Se dibuja con GDI desde el hilo de la interfaz.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DEFAULT_CHARSET, DeleteObject, DrawTextW,
    DT_LEFT, DT_SINGLELINE, DT_VCENTER, Ellipse, EndPaint, FW_NORMAL, FillRect, GetDC, GetTextExtentPoint32W, HFONT,
    InvalidateRect, PAINTSTRUCT, ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT, NULL_PEN,
    GetStockObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetSystemMetrics, HWND_TOPMOST, LWA_ALPHA, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN,
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const ROJO: [u8; 3] = [214, 40, 40];
pub const AMBAR: [u8; 3] = [224, 161, 0];
pub const VERDE: [u8; 3] = [46, 158, 79];
pub const GRIS: [u8; 3] = [136, 136, 136];

const FONDO: [u8; 3] = [27, 27, 31];
const LETRA: [u8; 3] = [242, 242, 242];

#[derive(Clone, PartialEq)]
struct Estado {
    texto: String,
    color: [u8; 3],
    /// El punto crece con el volumen del micro.
    palpitar: bool,
    visible: bool,
    ocultar_en: Option<Instant>,
}

static ESTADO: Mutex<Estado> =
    Mutex::new(Estado { texto: String::new(), color: ROJO, palpitar: false, visible: false, ocultar_en: None });

/// Muestra la pastilla con este texto hasta que se llame a `ocultar`.
pub fn mostrar(texto: &str, color: [u8; 3], palpitar: bool) {
    let mut e = ESTADO.lock().unwrap();
    e.texto = texto.to_owned();
    e.color = color;
    e.palpitar = palpitar;
    e.visible = true;
    e.ocultar_en = None;
}

/// La oculta dentro de `ms` milisegundos (0 = ya).
pub fn ocultar(ms: u64) {
    let mut e = ESTADO.lock().unwrap();
    e.ocultar_en = Some(Instant::now() + Duration::from_millis(ms));
}

/// Muestra un mensaje y lo quita solo.
pub fn avisar(texto: &str, color: [u8; 3], ms: u64) {
    mostrar(texto, color, false);
    ocultar(ms);
}

fn rgb(c: [u8; 3]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Ventana {
    hwnd: HWND,
    fuente: HFONT,
    dpi: u32,
    mostrado: Option<Estado>,
}

thread_local! {
    static V: std::cell::RefCell<Option<Ventana>> = const { std::cell::RefCell::new(None) };
}

fn esc(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

fn fuente(dpi: u32) -> HFONT {
    let nombre = w("Segoe UI");
    unsafe {
        CreateFontW(-esc(15, dpi), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, nombre.as_ptr())
    }
}

/// Crea la ventana (oculta). Llamar una vez desde el hilo de la interfaz.
pub fn crear() {
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let clase = w("VeuAviso");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_ventana),
            hInstance: inst,
            lpszClassName: clase.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            clase.as_ptr(),
            w("Veu").as_ptr(),
            WS_POPUP,
            -3000,
            -3000,
            10,
            10,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            crate::log!("no pude crear la pastilla: {}", std::io::Error::last_os_error());
            return;
        }
        SetLayeredWindowAttributes(hwnd, 0, 235, LWA_ALPHA);
        let dpi = GetDpiForWindow(hwnd).max(96);
        V.with(|v| *v.borrow_mut() = Some(Ventana { hwnd, fuente: fuente(dpi), dpi, mostrado: None }));
        SetTimer(hwnd, 1, 50, None);
    }
}

fn actualizar() {
    let mut e = ESTADO.lock().unwrap().clone();
    if e.ocultar_en.is_some_and(|t| Instant::now() >= t) {
        let mut g = ESTADO.lock().unwrap();
        g.visible = false;
        g.ocultar_en = None;
        e.visible = false;
    }
    V.with(|v| {
        let mut v = v.borrow_mut();
        let Some(v) = v.as_mut() else { return };
        unsafe {
            if !e.visible {
                if v.mostrado.as_ref().is_some_and(|m| m.visible) {
                    ShowWindow(v.hwnd, SW_HIDE);
                }
                v.mostrado = Some(e);
                return;
            }
            let cambia = v.mostrado.as_ref() != Some(&e);
            if cambia {
                // tamaño según el texto
                let dc = GetDC(v.hwnd);
                let antes = SelectObject(dc, v.fuente);
                let t: Vec<u16> = e.texto.encode_utf16().collect();
                let mut sz = SIZE { cx: 0, cy: 0 };
                GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
                SelectObject(dc, antes);
                ReleaseDC(v.hwnd, dc);
                let d = v.dpi;
                let ancho = esc(14 + 14 + 8 + 16, d) + sz.cx;
                let alto = esc(38, d);
                let x = (GetSystemMetrics(SM_CXSCREEN) - ancho) / 2;
                let y = GetSystemMetrics(SM_CYSCREEN) - alto - esc(90, d);
                let rgn = CreateRoundRectRgn(0, 0, ancho + 1, alto + 1, alto, alto);
                SetWindowRgn(v.hwnd, rgn, 1);
                SetWindowPos(v.hwnd, HWND_TOPMOST, x, y, ancho, alto, SWP_NOACTIVATE);
                if !v.mostrado.as_ref().is_some_and(|m| m.visible) {
                    ShowWindow(v.hwnd, SW_SHOWNOACTIVATE);
                }
                v.mostrado = Some(e.clone());
            }
            if cambia || e.palpitar {
                InvalidateRect(v.hwnd, std::ptr::null(), 0);
            }
        }
    });
}

fn pintar(hwnd: HWND) {
    // BeginPaint/EndPaint siempre: si no, Windows repite WM_PAINT sin fin y el bucle no avanza
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    V.with(|v| {
        let Ok(v) = v.try_borrow() else { return };
        let Some(v) = v.as_ref() else { return };
        let Some(e) = v.mostrado.as_ref() else { return };
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);
            let fondo = CreateSolidBrush(rgb(FONDO));
            FillRect(dc, &r, fondo);
            DeleteObject(fondo);
            // punto
            let d = v.dpi;
            let n = if e.palpitar { (crate::audio::nivel() * 12.0).min(1.0) } else { 0.0 };
            let radio = (esc(5, d) as f32 + esc(2, d) as f32 * n) as i32;
            let cx = esc(14 + 7, d);
            let cy = (r.bottom - r.top) / 2;
            let pincel = CreateSolidBrush(rgb(e.color));
            let a = SelectObject(dc, pincel);
            let b = SelectObject(dc, GetStockObject(NULL_PEN));
            Ellipse(dc, cx - radio, cy - radio, cx + radio + 1, cy + radio + 1);
            SelectObject(dc, a);
            SelectObject(dc, b);
            DeleteObject(pincel);
            // texto
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, rgb(LETRA));
            let f = SelectObject(dc, v.fuente);
            let mut rt = RECT { left: esc(14 + 14 + 8, d), top: 0, right: r.right, bottom: r.bottom };
            let mut t: Vec<u16> = e.texto.encode_utf16().collect();
            DrawTextW(dc, t.as_mut_ptr(), t.len() as i32, &mut rt, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            SelectObject(dc, f);
        }
    });
    unsafe { EndPaint(hwnd, &ps) };
}

unsafe extern "system" fn proc_ventana(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            actualizar();
            0
        }
        WM_PAINT => {
            pintar(hwnd);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
