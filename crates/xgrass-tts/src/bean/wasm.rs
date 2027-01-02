//! Freestanding WASM instance (no JS imports) for 芝麻 / 绿豆.
//!
//! Cranelift JIT is required: `zhima_tts.wasm` uses SIMD (wasmi rejects it),
//! and the DSP vocoder is unusable in an interpreter — the models are <100 KB
//! and should synthesize in milliseconds.

use std::path::Path;

use wasmtime::{Engine, Instance, Memory, Module, Store};

pub struct WasmMod {
    store: Store<()>,
    instance: Instance,
    memory: Memory,
}

impl WasmMod {
    pub fn instantiate(wasm_bytes: &[u8]) -> Result<Self, String> {
        let mut config = wasmtime::Config::new();
        config.cranelift_opt_level(wasmtime::OptLevel::Speed);
        config.wasm_simd(true);
        let engine = Engine::new(&config).map_err(|error| format!("wasm engine: {error}"))?;
        let module = Module::new(&engine, wasm_bytes).map_err(|error| format!("wasm module: {error}"))?;
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[])
            .map_err(|error| format!("wasm instantiate: {error}"))?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| "wasm export `memory` is missing".to_string())?;
        Ok(Self {
            store,
            instance,
            memory,
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
        if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
            return Err(format!("{} is not a WebAssembly module", path.display()));
        }
        Self::instantiate(&bytes)
    }

    pub fn call0_i32(&mut self, name: &str) -> Result<i32, String> {
        let func = self
            .instance
            .get_typed_func::<(), i32>(&mut self.store, name)
            .map_err(|error| format!("{name}: {error}"))?;
        func.call(&mut self.store, ())
            .map_err(|error| format!("{name}: {error}"))
    }

    pub fn call0(&mut self, name: &str) -> Result<(), String> {
        let func = self
            .instance
            .get_typed_func::<(), ()>(&mut self.store, name)
            .map_err(|error| format!("{name}: {error}"))?;
        func.call(&mut self.store, ())
            .map_err(|error| format!("{name}: {error}"))
    }

    pub fn call1_i32(&mut self, name: &str, a: i32) -> Result<i32, String> {
        let func = self
            .instance
            .get_typed_func::<i32, i32>(&mut self.store, name)
            .map_err(|error| format!("{name}: {error}"))?;
        func.call(&mut self.store, a)
            .map_err(|error| format!("{name}: {error}"))
    }

    pub fn call2_i32(&mut self, name: &str, a: i32, b: i32) -> Result<i32, String> {
        let func = self
            .instance
            .get_typed_func::<(i32, i32), i32>(&mut self.store, name)
            .map_err(|error| format!("{name}: {error}"))?;
        func.call(&mut self.store, (a, b))
            .map_err(|error| format!("{name}: {error}"))
    }

    pub fn call_i32_f32(&mut self, name: &str, a: i32, b: f32) -> Result<i32, String> {
        let func = self
            .instance
            .get_typed_func::<(i32, f32), i32>(&mut self.store, name)
            .map_err(|error| format!("{name}: {error}"))?;
        func.call(&mut self.store, (a, b))
            .map_err(|error| format!("{name}: {error}"))
    }

    pub fn alloc(&mut self, n: usize) -> Result<i32, String> {
        let ptr = self.call1_i32("wasm_alloc", i32::try_from(n).unwrap_or(i32::MAX))?;
        if ptr == 0 {
            return Err("wasm_alloc returned null".into());
        }
        Ok(ptr)
    }

    pub fn write_bytes(&mut self, ptr: i32, bytes: &[u8]) -> Result<(), String> {
        let start = usize::try_from(ptr).map_err(|_| "wasm pointer is negative")?;
        let end = start
            .checked_add(bytes.len())
            .ok_or_else(|| "wasm write overflow".to_string())?;
        let mem = self.memory.data_mut(&mut self.store);
        if end > mem.len() {
            return Err("wasm write is out of bounds".into());
        }
        mem[start..end].copy_from_slice(bytes);
        Ok(())
    }

    pub fn write_cstr(&mut self, text: &str) -> Result<i32, String> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        let ptr = self.alloc(bytes.len())?;
        self.write_bytes(ptr, &bytes)?;
        Ok(ptr)
    }

    pub fn read_bytes(&self, ptr: i32, len: usize) -> Result<Vec<u8>, String> {
        let start = usize::try_from(ptr).map_err(|_| "wasm pointer is negative")?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| "wasm read overflow".to_string())?;
        let mem = self.memory.data(&self.store);
        if end > mem.len() {
            return Err("wasm read is out of bounds".into());
        }
        Ok(mem[start..end].to_vec())
    }

    pub fn read_f32s(&self, ptr: i32, n: usize) -> Result<Vec<f32>, String> {
        let bytes = self.read_bytes(ptr, n.saturating_mul(4))?;
        Ok(bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes(chunk.try_into().expect("4 bytes")))
            .collect())
    }

    pub fn write_f32s(&mut self, ptr: i32, values: &[f32]) -> Result<(), String> {
        let mut bytes = Vec::with_capacity(values.len() * 4);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.write_bytes(ptr, &bytes)
    }

    pub fn load_blob(&mut self, load_export: &str, bytes: &[u8]) -> Result<(), String> {
        self.call0("wasm_reset_all")?;
        let ptr = self.alloc(bytes.len())?;
        self.write_bytes(ptr, bytes)?;
        let ok = self.call2_i32(
            load_export,
            ptr,
            i32::try_from(bytes.len()).unwrap_or(i32::MAX),
        )?;
        if ok == 0 {
            return Err(format!("{load_export} rejected the model bytes"));
        }
        Ok(())
    }

    pub fn pass_text(&mut self, text: &str) -> Result<i32, String> {
        self.call0("wasm_reset")?;
        self.write_cstr(text)
    }
}
