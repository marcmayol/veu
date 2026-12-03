//! sherpa-onnx cargado en tiempo de ejecución desde sherpa-onnx-c-api.dll, sin
//! compilar nada de C/C++. Es el mismo enlace que usa Debrief.
//!
//! Las estructuras copian `sherpa-onnx/c-api/c-api.h` de la v2.0.3 campo a campo:
//! si se cambia de versión de la DLL, hay que revisarlas.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::sync::OnceLock;

type P = *const c_char;

#[repr(C)]
#[derive(Clone, Copy)]
struct Feat { sample_rate: i32, feature_dim: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct P1 { a: P }
#[repr(C)]
#[derive(Clone, Copy)]
struct P2 { a: P, b: P }
#[repr(C)]
#[derive(Clone, Copy)]
struct Transducer { encoder: P, decoder: P, joiner: P }
#[repr(C)]
#[derive(Clone, Copy)]
struct Whisper { encoder: P, decoder: P, language: P, task: P, tail_paddings: i32, token_ts: i32, segment_ts: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct SenseVoice { model: P, language: P, use_itn: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Moonshine { a: P, b: P, c: P, d: P, e: P }
#[repr(C)]
#[derive(Clone, Copy)]
struct Canary { encoder: P, decoder: P, src: P, tgt: P, use_pnc: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct FunAsrNano {
    encoder_adaptor: P, llm: P, embedding: P, tokenizer: P, system_prompt: P, user_prompt: P,
    max_new_tokens: i32, temperature: f32, top_p: f32, seed: i32, language: P, itn: i32, hotwords: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Qwen3 {
    conv_frontend: P, encoder: P, decoder: P, tokenizer: P,
    max_total_len: i32, max_new_tokens: i32, temperature: f32, top_p: f32, seed: i32, hotwords: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Cohere { encoder: P, decoder: P, language: P, use_punct: i32, use_itn: i32 }

#[repr(C)]
#[derive(Clone, Copy)]
struct ModelConfig {
    transducer: Transducer,
    paraformer: P1,
    nemo_ctc: P1,
    whisper: Whisper,
    tdnn: P1,
    tokens: P,
    num_threads: i32,
    debug: i32,
    provider: P,
    model_type: P,
    modeling_unit: P,
    bpe_vocab: P,
    telespeech_ctc: P,
    sense_voice: SenseVoice,
    moonshine: Moonshine,
    fire_red_asr: P2,
    dolphin: P1,
    zipformer_ctc: P1,
    canary: Canary,
    wenet_ctc: P1,
    omnilingual: P1,
    medasr: P1,
    funasr_nano: FunAsrNano,
    fire_red_asr_ctc: P1,
    qwen3_asr: Qwen3,
    cohere_transcribe: Cohere,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Lm { model: P, scale: f32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Hr { dict_dir: P, lexicon: P, rule_fsts: P }
#[repr(C)]
#[derive(Clone, Copy)]
struct CtcFst { graph: P, max_active: i32 }

#[repr(C)]
#[derive(Clone, Copy)]
struct RecognizerConfig {
    feat_config: Feat,
    model_config: ModelConfig,
    lm_config: Lm,
    decoding_method: P,
    max_active_paths: i32,
    hotwords_file: P,
    hotwords_score: f32,
    rule_fsts: P,
    rule_fars: P,
    blank_penalty: f32,
    hr: Hr,
    ctc_fst_decoder_config: CtcFst,
}

type Ptr = *const c_void;

struct Api {
    _lib: libloading::Library,
    create_recognizer: unsafe extern "C" fn(*const RecognizerConfig) -> Ptr,
    destroy_recognizer: unsafe extern "C" fn(Ptr),
    create_stream: unsafe extern "C" fn(Ptr) -> Ptr,
    destroy_stream: unsafe extern "C" fn(Ptr),
    accept_waveform: unsafe extern "C" fn(Ptr, i32, *const f32, i32),
    decode: unsafe extern "C" fn(Ptr, Ptr),
    result_json: unsafe extern "C" fn(Ptr) -> *const c_char,
    destroy_json: unsafe extern "C" fn(*const c_char),
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// Carga la DLL una vez (y onnxruntime.dll, que está en la misma carpeta).
pub fn cargar(dir: &Path) -> Result<(), String> {
    match API.get_or_init(|| unsafe { abrir(dir) }) {
        Ok(_) => Ok(()),
        Err(e) => Err(e.clone()),
    }
}

fn api() -> &'static Api {
    match API.get() {
        Some(Ok(a)) => a,
        _ => panic!("sherpa-onnx no está cargado"),
    }
}

unsafe fn abrir(dir: &Path) -> Result<Api, String> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library};
    let ruta = dir.join("sherpa-onnx-c-api.dll");
    let lib: libloading::Library = unsafe {
        Library::load_with_flags(&ruta, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
    }
    .map_err(|e| format!("no puedo cargar {}: {e}", ruta.display()))?
    .into();
    macro_rules! f {
        ($n:literal) => {
            *unsafe { lib.get(concat!($n, "\0").as_bytes()) }.map_err(|e| format!("falta {} en la DLL: {e}", $n))?
        };
    }
    Ok(Api {
        create_recognizer: f!("SherpaOnnxCreateOfflineRecognizer"),
        destroy_recognizer: f!("SherpaOnnxDestroyOfflineRecognizer"),
        create_stream: f!("SherpaOnnxCreateOfflineStream"),
        destroy_stream: f!("SherpaOnnxDestroyOfflineStream"),
        accept_waveform: f!("SherpaOnnxAcceptWaveformOffline"),
        decode: f!("SherpaOnnxDecodeOfflineStream"),
        result_json: f!("SherpaOnnxGetOfflineStreamResultAsJson"),
        destroy_json: f!("SherpaOnnxDestroyOfflineStreamResultJson"),
        _lib: lib,
    })
}

fn cstr(p: &Path) -> CString {
    CString::new(p.to_string_lossy().as_bytes()).unwrap_or_default()
}

/// Reconocedor Parakeet (transducer de NeMo). Se usa desde un solo hilo.
pub struct Reconocedor {
    ptr: Ptr,
}

unsafe impl Send for Reconocedor {}
unsafe impl Sync for Reconocedor {}

impl Reconocedor {
    /// `palabras`: fichero de hotwords ya troceado en tokens del modelo, y cuánto pesa.
    /// Con él se decodifica con modified_beam_search, que es el que las tiene en cuenta.
    pub fn nuevo(dir_modelo: &Path, hilos: i32, palabras: Option<(&Path, f32)>) -> Result<Self, String> {
        let enc = cstr(&dir_modelo.join("encoder.int8.onnx"));
        let dec = cstr(&dir_modelo.join("decoder.int8.onnx"));
        let join = cstr(&dir_modelo.join("joiner.int8.onnx"));
        let tokens = cstr(&dir_modelo.join("tokens.txt"));
        let tipo = c"nemo_transducer";
        let cpu = c"cpu";
        let greedy = c"greedy_search";
        let beam = c"modified_beam_search";
        let fichero = palabras.map(|(p, _)| cstr(p));
        let mut cfg: RecognizerConfig = unsafe { std::mem::zeroed() };
        cfg.feat_config = Feat { sample_rate: 16000, feature_dim: 80 };
        cfg.model_config.transducer = Transducer { encoder: enc.as_ptr(), decoder: dec.as_ptr(), joiner: join.as_ptr() };
        cfg.model_config.tokens = tokens.as_ptr();
        cfg.model_config.num_threads = hilos;
        cfg.model_config.provider = cpu.as_ptr();
        cfg.model_config.model_type = tipo.as_ptr();
        cfg.decoding_method = greedy.as_ptr();
        cfg.max_active_paths = 4;
        if let (Some(f), Some((_, peso))) = (&fichero, palabras) {
            cfg.decoding_method = beam.as_ptr();
            cfg.hotwords_file = f.as_ptr();
            cfg.hotwords_score = peso;
        }
        let ptr = unsafe { (api().create_recognizer)(&cfg) };
        if ptr.is_null() {
            return Err(format!("sherpa-onnx no pudo cargar el modelo de {}", dir_modelo.display()));
        }
        Ok(Self { ptr })
    }

    pub fn transcribir(&self, audio: &[f32]) -> String {
        let a = api();
        unsafe {
            let s = (a.create_stream)(self.ptr);
            (a.accept_waveform)(s, 16000, audio.as_ptr(), audio.len() as i32);
            (a.decode)(self.ptr, s);
            let j = (a.result_json)(s);
            let texto = if j.is_null() {
                String::new()
            } else {
                let json = CStr::from_ptr(j).to_string_lossy().into_owned();
                (a.destroy_json)(j);
                serde_json::from_str::<serde_json::Value>(&json)
                    .ok()
                    .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_owned))
                    .unwrap_or_default()
            };
            (a.destroy_stream)(s);
            texto.trim().to_owned()
        }
    }
}

impl Drop for Reconocedor {
    fn drop(&mut self) {
        unsafe { (api().destroy_recognizer)(self.ptr) }
    }
}
