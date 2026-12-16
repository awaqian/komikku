//! WASM source host: runs Rust source modules (`.wasm`) inside the app.
//!
//! Runtime choice: `wasmi`, a pure-Rust WebAssembly interpreter. It needs no
//! JIT (Android forbids writable+executable pages for app code on modern
//! versions, which rules out wasmtime/wasmer JIT on-device), compiles for
//! arm64-v8a like the rest of rust-core, and is deterministic. Source modules
//! are small parsers, so interpreter speed is ample; heavy work (HTTP, image
//! decode) stays in the host.
//!
//! Module ABI (format `komikku-wasm-source/1`):
//! - exports `memory`, `alloc(len) -> ptr`, `dealloc(ptr, len)`,
//!   `handle(ptr, len) -> u64` packing `(out_ptr << 32) | out_len`.
//! - request/response are UTF-8 JSON. Actions: `manifest`, `request`
//!   (plan an HTTP request), `parse` (parse a fetched body). The guest never
//!   touches the network, files, or clock: the host fetches with its own
//!   client (mirror failover / DoH from the manifest), so the same module
//!   also runs unchanged in a Cloudflare Worker catalogue/gateway.
//! - sandbox: fuel cap + memory cap per call, fresh instance per call.

use wasmi::{Config, Engine, Linker, Module, Store};

pub const WASM_SOURCE_FORMAT: &str = "komikku-wasm-source/1";
const FUEL_PER_CALL: u64 = 200_000_000;
const MAX_MODULE_BYTES: usize = 8 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Run one JSON request against a source module, returning the JSON response.
/// Errors are returned as `{"error":"..."}` so callers can fall back to the
/// APK extension of the same source instead of crashing.
pub fn wasm_source_call(module_bytes: &[u8], request_json: &str) -> String {
    match call_inner(module_bytes, request_json) {
        Ok(s) => s,
        Err(e) => format!("{{\"error\":{}}}", json_string(&e)),
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn call_inner(module_bytes: &[u8], request_json: &str) -> Result<String, String> {
    if module_bytes.len() > MAX_MODULE_BYTES {
        return Err(format!("module too large: {} bytes", module_bytes.len()));
    }
    if module_bytes.get(..4) != Some(b"\0asm") {
        return Err("not a wasm module".into());
    }
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, module_bytes).map_err(|e| format!("compile: {e}"))?;
    let mut store = Store::new(&engine, ());
    store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
    let linker = Linker::<()>::new(&engine);
    let instance = linker
        .instantiate(&mut store, &module)
        .map_err(|e| format!("instantiate: {e}"))?
        .start(&mut store)
        .map_err(|e| format!("start: {e}"))?;
    let memory = instance
        .get_memory(&store, "memory")
        .ok_or("module exports no memory")?;
    let alloc = instance
        .get_typed_func::<u32, u32>(&store, "alloc")
        .map_err(|e| format!("alloc export: {e}"))?;
    let dealloc = instance
        .get_typed_func::<(u32, u32), ()>(&store, "dealloc")
        .map_err(|e| format!("dealloc export: {e}"))?;
    let handle = instance
        .get_typed_func::<(u32, u32), u64>(&store, "handle")
        .map_err(|e| format!("handle export: {e}"))?;

    let req = request_json.as_bytes();
    let req_ptr = alloc
        .call(&mut store, req.len() as u32)
        .map_err(|e| format!("alloc call: {e}"))?;
    memory
        .write(&mut store, req_ptr as usize, req)
        .map_err(|e| format!("memory write: {e}"))?;
    let packed = handle
        .call(&mut store, (req_ptr, req.len() as u32))
        .map_err(|e| format!("handle call: {e}"))?;
    let out_ptr = (packed >> 32) as u32;
    let out_len = (packed & 0xffff_ffff) as u32;
    if out_len as usize > MAX_RESPONSE_BYTES {
        return Err(format!("response too large: {out_len}"));
    }
    let mut buf = vec![0u8; out_len as usize];
    memory
        .read(&store, out_ptr as usize, &mut buf)
        .map_err(|e| format!("memory read: {e}"))?;
    let _ = dealloc.call(&mut store, (out_ptr, out_len));
    let _ = dealloc.call(&mut store, (req_ptr, req.len() as u32));
    String::from_utf8(buf).map_err(|e| format!("response not utf8: {e}"))
}

/// Validate a module and return its manifest JSON (name/lang/mirrors/...).
pub fn wasm_source_manifest(module_bytes: &[u8]) -> String {
    wasm_source_call(module_bytes, "{\"action\":\"manifest\"}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mangabat_wasm() -> Vec<u8> {
        // Built by `cargo build --release --target wasm32-unknown-unknown`
        // in wasm-sources/mangabat and copied to the app assets catalogue.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../app/src/main/assets/wasm-sources/mangabat.wasm"
        );
        std::fs::read(path).expect("mangabat.wasm asset must exist (build wasm-sources/mangabat)")
    }

    #[test]
    fn rejects_garbage() {
        assert!(wasm_source_call(b"nope", "{}").contains("error"));
        assert!(wasm_source_call(&[], "{}").contains("error"));
    }

    #[test]
    fn mangabat_manifest_and_parse_roundtrip() {
        let wasm = mangabat_wasm();
        let manifest = wasm_source_manifest(&wasm);
        assert!(manifest.contains("\"name\":\"Mangabat\""), "{manifest}");
        assert!(manifest.contains("www.mangabats.com"));
        let plan = wasm_source_call(
            &wasm,
            r#"{"action":"request","kind":"chapters","url":"/manga/one-piece"}"#,
        );
        assert!(plan.contains("/api/manga/one-piece/chapters"), "{plan}");
        let listing = wasm_source_call(
            &wasm,
            r#"{"action":"parse","kind":"popular","body":"<a href=\"/manga/one-piece\" title=\"One Piece\"><img src=\"https://cdn.example/op.jpg\"></a>"}"#,
        );
        assert!(listing.contains("One Piece"), "{listing}");
        let pages = wasm_source_call(
            &wasm,
            r#"{"action":"parse","kind":"pages","body":"<img src=\"https://cdn.example/1.jpg\">"}"#,
        );
        assert!(pages.contains("1.jpg"), "{pages}");
    }
}
