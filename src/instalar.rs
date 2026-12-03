//! Instalación sin administrador y sin instalador aparte: al abrir veu.exe desde
//! cualquier sitio (Descargas, por ejemplo) se copia a %LOCALAPPDATA%\Programs\Veu,
//! se pone en el menú Inicio y en «Aplicaciones instaladas», y arranca desde allí.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

use crate::config::{dir_datos, dir_programa};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const DESINSTALAR: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Veu";
pub const EVENTO_SALIR: &str = "Local\\VeuSalir";

pub fn exe_instalado() -> PathBuf {
    dir_programa().join("veu.exe")
}

/// ¿Este proceso es la copia instalada?
pub fn es_la_instalada() -> bool {
    let Ok(yo) = std::env::current_exe() else { return true };
    let a = std::fs::canonicalize(&yo).unwrap_or(yo);
    let b = std::fs::canonicalize(exe_instalado()).unwrap_or_else(|_| exe_instalado());
    a == b
}

fn acceso_menu_inicio() -> PathBuf {
    let ap = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    ap.join(r"Microsoft\Windows\Start Menu\Programs\Veu.lnk")
}

/// Acceso directo de la versión en Python, en la carpeta Inicio.
fn acceso_viejo() -> PathBuf {
    let ap = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    ap.join(r"Microsoft\Windows\Start Menu\Programs\Startup\Veu.lnk")
}

/// Pone o quita Veu de los programas que arrancan al iniciar sesión.
pub fn arranque_con_windows(si: bool) {
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_SET_VALUE) else { return };
    let r = if si {
        k.set_value("Veu", &format!("\"{}\"", exe_instalado().display()))
    } else {
        k.delete_value("Veu").or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
    };
    if let Err(e) = r {
        crate::log!("arrancar con Windows: {e}");
    }
}

/// Pide a un Veu que esté abierto que se cierre, y espera a que lo haga.
fn cerrar_el_abierto() {
    use windows_sys::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    let nombre: Vec<u16> = EVENTO_SALIR.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, nombre.as_ptr());
        if h.is_null() {
            return;
        }
        SetEvent(h);
        windows_sys::Win32::Foundation::CloseHandle(h);
    }
    // Espera a poder sobrescribir el exe; si no se cierra solo (una versión colgada), se cierra a la fuerza
    if !esperar_libre(Duration::from_secs(5)) {
        crate::log!("el Veu abierto no se cierra: lo cierro a la fuerza");
        matar_instalado();
        esperar_libre(Duration::from_secs(3));
    }
    std::thread::sleep(Duration::from_millis(300));
}

fn esperar_libre(cuanto: Duration) -> bool {
    let fin = Instant::now() + cuanto;
    loop {
        let libre = !exe_instalado().exists() || std::fs::OpenOptions::new().write(true).open(exe_instalado()).is_ok();
        if libre {
            return true;
        }
        if Instant::now() >= fin {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Cierra los procesos cuyo ejecutable es la copia instalada.
fn matar_instalado() {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    };
    let objetivo = exe_instalado().display().to_string().to_lowercase();
    let yo = std::process::id();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut hay = Process32FirstW(snap, &mut pe) != 0;
        while hay {
            if pe.th32ProcessID != yo {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pe.th32ProcessID);
                if !h.is_null() {
                    let mut buf = [0u16; 520];
                    let mut n = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0
                        && String::from_utf16_lossy(&buf[..n as usize]).to_lowercase() == objetivo
                    {
                        TerminateProcess(h, 0);
                    }
                    CloseHandle(h);
                }
            }
            hay = Process32NextW(snap, &mut pe) != 0;
        }
        CloseHandle(snap);
    }
}

fn registrar_desinstalador(exe: &Path) -> std::io::Result<()> {
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(DESINSTALAR)?;
    k.set_value("DisplayName", &"Veu")?;
    k.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"))?;
    k.set_value("Publisher", &"Marc Mayol")?;
    k.set_value("DisplayIcon", &format!("{},0", exe.display()))?;
    k.set_value("InstallLocation", &dir_programa().display().to_string())?;
    k.set_value("UninstallString", &format!("\"{}\" desinstalar", exe.display()))?;
    k.set_value("NoModify", &1u32)?;
    k.set_value("NoRepair", &1u32)?;
    let tam = std::fs::metadata(exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    k.set_value("EstimatedSize", &tam)?;
    Ok(())
}

/// Copia este exe a su sitio, crea los accesos y lo arranca desde allí.
pub fn instalar(arrancar_con_windows: bool) -> Result<(), String> {
    let yo = std::env::current_exe().map_err(|e| e.to_string())?;
    let destino = exe_instalado();
    std::fs::create_dir_all(dir_programa()).map_err(|e| e.to_string())?;
    cerrar_el_abierto();
    std::fs::copy(&yo, &destino).map_err(|e| format!("no puedo copiar Veu a {}: {e}", destino.display()))?;

    let lnk = acceso_menu_inicio();
    if let Some(d) = lnk.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    match mslnk::ShellLink::new(&destino) {
        Ok(mut l) => {
            l.set_name(Some("Veu: dictado por voz local".into()));
            l.set_working_dir(Some(dir_programa().display().to_string()));
            l.set_icon_location(Some(destino.display().to_string()));
            if let Err(e) = l.create_lnk(&lnk) {
                crate::log!("acceso del menú Inicio: {e}");
            }
        }
        Err(e) => crate::log!("acceso del menú Inicio: {e}"),
    }
    if let Err(e) = registrar_desinstalador(&destino) {
        crate::log!("registro en Aplicaciones instaladas: {e}");
    }
    arranque_con_windows(arrancar_con_windows);
    if acceso_viejo().exists() {
        let _ = std::fs::remove_file(acceso_viejo());
        crate::log!("quitado el arranque de la versión en Python");
    }
    std::process::Command::new(&destino).current_dir(dir_programa()).spawn().map_err(|e| e.to_string())?;
    crate::log!("instalado en {}", destino.display());
    Ok(())
}

/// Lo quita todo: accesos, registro, programa, motor y modelo (la configuración se queda).
pub fn desinstalar() {
    cerrar_el_abierto();
    arranque_con_windows(false);
    let _ = std::fs::remove_file(acceso_menu_inicio());
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(DESINSTALAR);
    // El exe no se puede borrar a sí mismo: lo hace cmd cuando este proceso ya ha salido.
    let orden = format!(
        "ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\" & rmdir /s /q \"{}\"",
        dir_programa().display(),
        dir_datos().display()
    );
    let _ = std::process::Command::new("cmd.exe").args(["/c", &orden]).creation_flags(0x0800_0000).spawn();
}
