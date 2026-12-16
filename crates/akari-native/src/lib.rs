//! Safe wrapper around the C native layer (`native/include/akari_native.h`).
//!
//! The shared library is chosen at runtime: the CUDA build is tried first and the
//! CPU build is the fallback (for example on first boot, before the NVIDIA driver
//! is installed, or in a virtual machine).

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

pub const ABI_VERSION: i32 = 1;

#[repr(C)]
struct LoadParams {
    model_path: *const c_char,
    n_ctx: i32,
    n_batch: i32,
    n_gpu_layers: i32,
    n_threads: i32,
    flash_attn: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SampleParams {
    pub temperature: f32,
    pub top_p: f32,
    pub min_p: f32,
    pub top_k: i32,
    pub presence_penalty: f32,
    pub repeat_penalty: f32,
    pub max_tokens: i32,
    pub seed: u32,
}

impl Default for SampleParams {
    fn default() -> Self {
        // Qwen's recommended settings for thinking mode
        Self {
            temperature: 0.6,
            top_p: 0.95,
            min_p: 0.0,
            top_k: 20,
            presence_penalty: 0.0,
            repeat_penalty: 1.0,
            max_tokens: 8192,
            seed: 0xA4A21,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GenResult {
    pub n_prompt: i32,
    pub n_reused: i32,
    pub n_generated: i32,
    pub prompt_ms: f64,
    pub gen_ms: f64,
    pub stop_reason: i32,
}

impl GenResult {
    pub fn tokens_per_second(&self) -> f64 {
        if self.gen_ms > 0.0 {
            self.n_generated as f64 * 1000.0 / self.gen_ms
        } else {
            0.0
        }
    }
    pub fn stop_label(&self) -> &'static str {
        match self.stop_reason {
            0 => "eog",
            1 => "max_tokens",
            2 => "cancelled",
            3 => "context_full",
            _ => "error",
        }
    }
}

type ProgressCb = extern "C" fn(f32, *mut c_void) -> c_int;
type TokenCb = extern "C" fn(*const c_char, i32, *mut c_void) -> c_int;

#[derive(Clone, Copy)]
struct Fns {
    abi_version: unsafe extern "C" fn() -> i32,
    backend_name: unsafe extern "C" fn() -> *const c_char,
    llama_version: unsafe extern "C" fn() -> *const c_char,
    init: unsafe extern "C" fn(i32),
    load: unsafe extern "C" fn(*const LoadParams, Option<ProgressCb>, *mut c_void, *mut c_char, usize) -> *mut c_void,
    free: unsafe extern "C" fn(*mut c_void),
    info_json: unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> i32,
    chat_template: unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> i32,
    count_tokens: unsafe extern "C" fn(*mut c_void, *const c_char) -> i32,
    generate: unsafe extern "C" fn(*mut c_void, *const c_char, *const SampleParams, Option<TokenCb>, *mut c_void, *mut GenResult) -> i32,
    cancel: unsafe extern "C" fn(*mut c_void),
    reset: unsafe extern "C" fn(*mut c_void),
    gpu_stats_json: unsafe extern "C" fn(*mut c_char, usize) -> i32,
}

/// One loaded copy of `libakari_native_<backend>.so`.
pub struct NativeLib {
    _lib: libloading::Library,
    fns: Fns,
    backend: String,
    llama_version: String,
    path: PathBuf,
}

unsafe impl Send for NativeLib {}
unsafe impl Sync for NativeLib {}

macro_rules! sym {
    ($lib:expr, $name:literal) => {{
        let s: libloading::Symbol<_> = unsafe { $lib.get(concat!($name, "\0").as_bytes()) }
            .with_context(|| format!("missing symbol {}", $name))?;
        *s
    }};
}

impl NativeLib {
    /// Opens the first library that loads, in the order given by `backends`
    /// (e.g. `["cuda", "cpu"]`). Returns the library and the errors of the ones that failed.
    pub fn open_best(dir: &Path, backends: &[&str], log_level: i32) -> (Option<Arc<NativeLib>>, Vec<String>) {
        let mut errors = Vec::new();
        for b in backends {
            let path = dir.join(format!("libakari_native_{b}.so"));
            match Self::open(&path, log_level) {
                Ok(lib) => return (Some(Arc::new(lib)), errors),
                Err(e) => errors.push(format!("{b}: {e:#}")),
            }
        }
        (None, errors)
    }

    pub fn open(path: &Path, log_level: i32) -> Result<NativeLib> {
        let lib = unsafe { libloading::Library::new(path) }
            .with_context(|| format!("cannot load {}", path.display()))?;
        let fns = Fns {
            abi_version: sym!(lib, "akn_abi_version"),
            backend_name: sym!(lib, "akn_backend_name"),
            llama_version: sym!(lib, "akn_llama_version"),
            init: sym!(lib, "akn_init"),
            load: sym!(lib, "akn_load"),
            free: sym!(lib, "akn_free"),
            info_json: sym!(lib, "akn_info_json"),
            chat_template: sym!(lib, "akn_chat_template"),
            count_tokens: sym!(lib, "akn_count_tokens"),
            generate: sym!(lib, "akn_generate"),
            cancel: sym!(lib, "akn_cancel"),
            reset: sym!(lib, "akn_reset"),
            gpu_stats_json: sym!(lib, "akn_gpu_stats_json"),
        };
        let abi = unsafe { (fns.abi_version)() };
        if abi != ABI_VERSION {
            bail!("ABI version mismatch: library {abi}, expected {ABI_VERSION}");
        }
        unsafe { (fns.init)(log_level) };
        let backend = unsafe { CStr::from_ptr((fns.backend_name)()) }.to_string_lossy().into_owned();
        let llama_version = unsafe { CStr::from_ptr((fns.llama_version)()) }.to_string_lossy().into_owned();
        Ok(NativeLib { _lib: lib, fns, backend, llama_version, path: path.to_path_buf() })
    }

    pub fn backend(&self) -> &str {
        &self.backend
    }

    pub fn llama_version(&self) -> &str {
        &self.llama_version
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// NVML statistics for every NVIDIA GPU, or `None` when NVML is not installed.
    pub fn gpu_stats(&self) -> Option<Value> {
        let mut buf = vec![0u8; 8192];
        let n = unsafe { (self.fns.gpu_stats_json)(buf.as_mut_ptr() as *mut c_char, buf.len()) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        serde_json::from_slice(&buf).ok()
    }

    /// Loads a GGUF model. `progress` receives 0..1 and returns false to abort.
    pub fn load_model(
        self: &Arc<Self>,
        model: &Path,
        opts: &LoadOptions,
        mut progress: impl FnMut(f32) -> bool,
    ) -> Result<Engine> {
        let cpath = CString::new(model.to_string_lossy().as_bytes())?;
        let params = LoadParams {
            model_path: cpath.as_ptr(),
            n_ctx: opts.n_ctx,
            n_batch: opts.n_batch,
            n_gpu_layers: opts.n_gpu_layers,
            n_threads: opts.n_threads,
            flash_attn: opts.flash_attn,
        };
        let mut err = vec![0u8; 512];
        let mut cb: &mut dyn FnMut(f32) -> bool = &mut progress;
        let user = &mut cb as *mut &mut dyn FnMut(f32) -> bool as *mut c_void;
        let ptr = unsafe {
            (self.fns.load)(&params, Some(progress_tramp), user, err.as_mut_ptr() as *mut c_char, err.len())
        };
        if ptr.is_null() {
            let msg = unsafe { CStr::from_ptr(err.as_ptr() as *const c_char) }.to_string_lossy().into_owned();
            bail!("{}", if msg.is_empty() { "model load failed".to_string() } else { msg });
        }
        Ok(Engine { lib: self.clone(), ptr, gen_lock: Mutex::new(()) })
    }
}

#[derive(Debug, Clone)]
pub struct LoadOptions {
    pub n_ctx: i32,
    pub n_batch: i32,
    pub n_gpu_layers: i32,
    pub n_threads: i32,
    pub flash_attn: i32,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self { n_ctx: 32768, n_batch: 2048, n_gpu_layers: -1, n_threads: 0, flash_attn: -1 }
    }
}

extern "C" fn progress_tramp(p: f32, user: *mut c_void) -> c_int {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let cb = unsafe { &mut *(user as *mut &mut dyn FnMut(f32) -> bool) };
        cb(p)
    }));
    matches!(res, Ok(true)) as c_int
}

struct TokenState<'a> {
    pending: Vec<u8>,
    on_text: &'a mut dyn FnMut(&str) -> bool,
}

impl TokenState<'_> {
    /// Emits the longest valid UTF-8 prefix of `pending`.
    fn drain(&mut self, flush: bool) -> bool {
        let mut keep_going = true;
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(s) => {
                    if !s.is_empty() {
                        keep_going = (self.on_text)(s);
                    }
                    self.pending.clear();
                    return keep_going;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    if valid > 0 {
                        let s = unsafe { std::str::from_utf8_unchecked(&self.pending[..valid]) }.to_owned();
                        self.pending.drain(..valid);
                        keep_going = (self.on_text)(&s);
                    }
                    match e.error_len() {
                        Some(bad) => {
                            // invalid bytes: replace and continue
                            self.pending.drain(..bad);
                            keep_going = (self.on_text)("\u{FFFD}") && keep_going;
                        }
                        None => {
                            if flush && !self.pending.is_empty() {
                                self.pending.clear();
                                keep_going = (self.on_text)("\u{FFFD}") && keep_going;
                            }
                            return keep_going;
                        }
                    }
                }
            }
        }
    }
}

extern "C" fn token_tramp(piece: *const c_char, len: i32, user: *mut c_void) -> c_int {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let st = unsafe { &mut *(user as *mut TokenState) };
        let bytes = unsafe { std::slice::from_raw_parts(piece as *const u8, len.max(0) as usize) };
        st.pending.extend_from_slice(bytes);
        st.drain(false)
    }));
    matches!(res, Ok(true)) as c_int
}

/// A loaded model with its inference context.
pub struct Engine {
    lib: Arc<NativeLib>,
    ptr: *mut c_void,
    gen_lock: Mutex<()>,
}

// The C engine is only used by one generation at a time (gen_lock);
// akn_cancel is an atomic store and safe from any thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    pub fn backend(&self) -> &str {
        self.lib.backend()
    }

    pub fn info(&self) -> Value {
        let mut buf = vec![0u8; 4096];
        let n = unsafe { (self.lib.fns.info_json)(self.ptr, buf.as_mut_ptr() as *mut c_char, buf.len()) };
        if n <= 0 {
            return Value::Null;
        }
        buf.truncate(n as usize);
        serde_json::from_slice(&buf).unwrap_or(Value::Null)
    }

    pub fn chat_template(&self) -> Option<String> {
        let n = unsafe { (self.lib.fns.chat_template)(self.ptr, std::ptr::null_mut(), 0) };
        if n <= 0 {
            return None;
        }
        let mut buf = vec![0u8; n as usize + 1];
        unsafe { (self.lib.fns.chat_template)(self.ptr, buf.as_mut_ptr() as *mut c_char, buf.len()) };
        buf.truncate(n as usize);
        String::from_utf8(buf).ok()
    }

    pub fn count_tokens(&self, text: &str) -> Result<usize> {
        let c = CString::new(text.replace('\0', ""))?;
        let n = unsafe { (self.lib.fns.count_tokens)(self.ptr, c.as_ptr()) };
        if n < 0 {
            bail!("tokenization failed");
        }
        Ok(n as usize)
    }

    /// Runs a completion. `on_text` receives valid UTF-8 text and returns false to stop.
    pub fn generate(&self, prompt: &str, params: &SampleParams, on_text: &mut dyn FnMut(&str) -> bool) -> Result<GenResult> {
        let _guard = self.gen_lock.lock().map_err(|_| anyhow!("engine lock poisoned"))?;
        let c = CString::new(prompt.replace('\0', ""))?;
        let mut state = TokenState { pending: Vec::new(), on_text };
        let mut out = GenResult::default();
        let rc = unsafe {
            (self.lib.fns.generate)(
                self.ptr,
                c.as_ptr(),
                params,
                Some(token_tramp),
                &mut state as *mut TokenState as *mut c_void,
                &mut out,
            )
        };
        state.drain(true);
        if rc != 0 {
            bail!("generation failed ({})", out.stop_label());
        }
        Ok(out)
    }

    /// Asks a running `generate` to stop. Safe to call from any thread.
    pub fn cancel(&self) {
        unsafe { (self.lib.fns.cancel)(self.ptr) };
    }

    /// Clears the prefix cache.
    pub fn reset(&self) {
        let _guard = self.gen_lock.lock();
        unsafe { (self.lib.fns.reset)(self.ptr) };
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.lib.fns.free)(self.ptr) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_split_across_pieces() {
        let mut out = String::new();
        let mut cb = |s: &str| {
            out.push_str(s);
            true
        };
        let mut st = TokenState { pending: Vec::new(), on_text: &mut cb };
        let text = "灯り".as_bytes();
        for b in text {
            st.pending.push(*b);
            st.drain(false);
        }
        st.drain(true);
        drop(st);
        assert_eq!(out, "灯り");
    }
}
