//! Motor TinyASR (paquete en-es-it-pt), compilado dentro del exe. El modelo está en
//! `modelo\`, junto al exe.

use std::path::Path;

use tinyasr::{DEFAULT_BEAM, Models, Transcription};

use crate::audio::SR;
use crate::config::Config;

/// Sin silencio alrededor, TinyASR se come principios y a veces no devuelve nada.
const SILENCIO: [f32; SR / 2] = [0.0; SR / 2];

pub struct Reconocedor {
    modelos: Models,
    vocabulario: Vec<String>,
    peso: f32,
}

impl Reconocedor {
    pub fn nuevo(dir: &Path, cfg: &Config) -> Result<Self, String> {
        let mut modelos = Models::load_file(dir.join("en-es-it-pt.tzf"), dir.join("silero_vad.onnx"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        modelos.set_threads(cfg.hilos.max(1) as usize);
        Ok(Self { modelos, vocabulario: cfg.vocabulario.clone(), peso: cfg.peso_vocabulario })
    }

    pub fn transcribir(&self, audio: &[f32]) -> Result<String, String> {
        let mut t = Transcription::new(&self.modelos, "es", DEFAULT_BEAM)?;
        let frases: Vec<&str> = self.vocabulario.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        t.set_context_phrases(&frases, self.peso);
        t.push(&SILENCIO);
        t.push(audio);
        t.push(&SILENCIO);
        t.finish();
        let mut texto = String::new();
        for p in t.flatten() {
            if !p.join && !texto.is_empty() {
                texto.push(' ');
            }
            texto.push_str(p.text.trim());
        }
        Ok(texto)
    }
}
