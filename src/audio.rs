//! Graba el micrófono a 16 kHz mono mientras dictas.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

pub const SR: usize = 16000;

/// Nivel del micro (RMS en f32, guardado como bits) para que la pastilla palpite.
pub static NIVEL: AtomicU32 = AtomicU32::new(0);

pub fn nivel() -> f32 {
    f32::from_bits(NIVEL.load(Ordering::Relaxed))
}

/// Pasa a 16 kHz con un filtro sinc enventanado (Blackman), cortando por debajo de 8 kHz
/// para que lo de arriba no se cuele como ruido. Hay que pasarle la grabación entera:
/// a trozos, los bordes de cada trozo meterían saltos.
pub fn a_16k(x: &[f32], sr: u32) -> Vec<f32> {
    let sr = sr as usize;
    if sr == SR || x.is_empty() {
        return x.to_vec();
    }
    let paso = sr as f64 / SR as f64;
    // corte relativo a la frecuencia de entrada: 7,6 kHz si bajamos, o el Nyquist de la entrada si subimos
    let corte = (0.95 * SR as f64 / 2.0).min(0.95 * sr as f64 / 2.0) / sr as f64;
    const MEDIO: i64 = 24; // muestras de entrada a cada lado, en la escala de salida
    let ancho = (MEDIO as f64 * paso.max(1.0)).ceil() as i64;
    let n = (x.len() as f64 / paso) as usize;
    let sinc = |t: f64| if t.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t) };
    (0..n)
        .map(|i| {
            let t = i as f64 * paso;
            let c = t.floor() as i64;
            let (mut s, mut w) = (0.0f64, 0.0f64);
            for j in (c - ancho + 1)..=(c + ancho) {
                if j < 0 || j as usize >= x.len() {
                    continue;
                }
                let d = j as f64 - t;
                let v = (d / ancho as f64 + 1.0) / 2.0; // 0..1 a lo ancho de la ventana
                if !(0.0..=1.0).contains(&v) {
                    continue;
                }
                let ventana = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * v).cos() + 0.08 * (4.0 * std::f64::consts::PI * v).cos();
                let k = 2.0 * corte * sinc(2.0 * corte * d) * ventana;
                s += x[j as usize] as f64 * k;
                w += k;
            }
            if w.abs() > 1e-9 { (s / w) as f32 } else { 0.0 }
        })
        .collect()
}

pub struct Grabacion {
    _stream: cpal::Stream,
    datos: Arc<Mutex<Vec<f32>>>,
    sr: u32,
}

fn dispositivo(microfono: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if let Some(parte) = microfono.map(str::to_lowercase).filter(|p| !p.is_empty()) {
        if let Ok(devs) = host.input_devices() {
            for d in devs {
                let nombre = d.description().map(|x| x.name().to_owned()).unwrap_or_default();
                if nombre.to_lowercase().contains(&parte) {
                    return Ok(d);
                }
            }
        }
        crate::log!("no encuentro un micrófono con «{parte}»; uso el predeterminado");
    }
    host.default_input_device().ok_or_else(|| "no hay micrófono".into())
}

fn abrir<T>(dev: &cpal::Device, config: cpal::StreamConfig, datos: Arc<Mutex<Vec<f32>>>) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = config.channels.max(1) as usize;
    dev.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _| {
            let mono: Vec<f32> = data
                .chunks(ch)
                .map(|c| c.iter().map(|s| <f32 as FromSample<T>>::from_sample_(*s)).sum::<f32>() / ch as f32)
                .collect();
            if !mono.is_empty() {
                let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
                NIVEL.store(rms.to_bits(), Ordering::Relaxed);
            }
            // a su frecuencia original: se pasa a 16 kHz de una vez al parar
            datos.lock().unwrap().extend_from_slice(&mono);
        },
        |e| crate::log!("micrófono: {e}"),
        None,
    )
    .map_err(|e| e.to_string())
}

impl Grabacion {
    pub fn empezar(microfono: Option<&str>) -> Result<Self, String> {
        let dev = dispositivo(microfono)?;
        let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
        let sc = cfg.config();
        let sr = sc.sample_rate;
        let datos = Arc::new(Mutex::new(Vec::with_capacity(sr as usize * 30)));
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => abrir::<f32>(&dev, sc, datos.clone()),
            SampleFormat::I16 => abrir::<i16>(&dev, sc, datos.clone()),
            SampleFormat::I32 => abrir::<i32>(&dev, sc, datos.clone()),
            otro => Err(format!("formato {otro:?} no soportado")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Grabacion { _stream: stream, datos, sr })
    }

    /// Para y devuelve el audio a 16 kHz mono.
    pub fn parar(self) -> Vec<f32> {
        let (datos, sr) = (self.datos.clone(), self.sr);
        drop(self);
        NIVEL.store(0, Ordering::Relaxed);
        let bruto = std::mem::take(&mut *datos.lock().unwrap());
        a_16k(&bruto, sr)
    }
}

/// Lee un .wav cualquiera y lo deja a 16 kHz mono.
pub fn leer_wav(ruta: &std::path::Path) -> Result<Vec<f32>, String> {
    let mut lector = hound::WavReader::open(ruta).map_err(|e| format!("{}: {e}", ruta.display()))?;
    let spec = lector.spec();
    let muestras: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => lector.samples::<f32>().flatten().collect(),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            lector.samples::<i32>().flatten().map(|s| s as f32 / max).collect()
        }
    };
    let ch = spec.channels.max(1) as usize;
    let mono: Vec<f32> = muestras.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
    Ok(a_16k(&mono, spec.sample_rate))
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn de_48k_a_16k() {
        let x: Vec<f32> = (0..4800).map(|i| i as f32).collect();
        assert_eq!(super::a_16k(&x, 48000).len(), 1600);
        assert_eq!(super::a_16k(&x, 44100).len(), 1741);
    }

    fn tono(hz: f32, sr: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / sr as f32).sin()).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        let x = &x[200..x.len() - 200]; // sin los bordes
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn deja_la_voz_y_quita_lo_que_no_cabe() {
        for sr in [48000, 44100] {
            // 1 kHz pasa entero (rms de un seno = 0,707)
            let voz = super::a_16k(&tono(1000.0, sr, sr as usize), sr);
            assert!((rms(&voz) - 0.707).abs() < 0.02, "{sr}: {}", rms(&voz));
            // 12 kHz no cabe en 16 kHz: sin filtro volvería como un pitido de 4 kHz
            let agudo = super::a_16k(&tono(12000.0, sr, sr as usize), sr);
            assert!(rms(&agudo) < 0.01, "{sr}: {}", rms(&agudo));
        }
    }
}
