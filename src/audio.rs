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

/// Pasa a 16 kHz. Si la frecuencia es múltiplo (48 kHz), promedia cada bloque.
pub fn a_16k(x: &[f32], sr: u32) -> Vec<f32> {
    let sr = sr as usize;
    if sr == SR {
        return x.to_vec();
    }
    if sr % SR == 0 {
        let k = sr / SR;
        return x.chunks_exact(k).map(|c| c.iter().sum::<f32>() / k as f32).collect();
    }
    let n = (x.len() as f64 * SR as f64 / sr as f64) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * sr as f64 / SR as f64;
            let j = p as usize;
            let f = (p - j as f64) as f32;
            let a = x.get(j).copied().unwrap_or(0.0);
            let b = x.get(j + 1).copied().unwrap_or(a);
            a + (b - a) * f
        })
        .collect()
}

pub struct Grabacion {
    _stream: cpal::Stream,
    datos: Arc<Mutex<Vec<f32>>>,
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
    let sr = config.sample_rate;
    dev.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _| {
            let mono: Vec<f32> = data
                .chunks(ch)
                .map(|c| c.iter().map(|s| <f32 as FromSample<T>>::from_sample_(*s)).sum::<f32>() / ch as f32)
                .collect();
            let x = a_16k(&mono, sr);
            if !x.is_empty() {
                let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
                NIVEL.store(rms.to_bits(), Ordering::Relaxed);
            }
            datos.lock().unwrap().extend_from_slice(&x);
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
        let datos = Arc::new(Mutex::new(Vec::with_capacity(SR * 30)));
        let sc = cfg.config();
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => abrir::<f32>(&dev, sc, datos.clone()),
            SampleFormat::I16 => abrir::<i16>(&dev, sc, datos.clone()),
            SampleFormat::I32 => abrir::<i32>(&dev, sc, datos.clone()),
            otro => Err(format!("formato {otro:?} no soportado")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Grabacion { _stream: stream, datos })
    }

    pub fn parar(self) -> Vec<f32> {
        let datos = self.datos.clone();
        drop(self);
        NIVEL.store(0, Ordering::Relaxed);
        std::mem::take(&mut *datos.lock().unwrap())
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
}
