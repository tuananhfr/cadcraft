//! UbotCAD's DWG reader for web pages that only need DXF out of a DWG (UbotBuild's drawing viewer,
//! planning, concept, estimate and compare screens). It is `cadcraft-dwg` and nothing else — the
//! same DWG → ASCII DXF conversion `cadcraft-cli convert` runs on the server — so a page and the
//! server read a drawing the same way, at under half the size of the whole editor.
//!
//! Build: `cargo build -p cadcraft-dwg-wasm --release --target wasm32-unknown-unknown`, then
//! `wasm-bindgen --target web --out-name cadcraft_dwg` and `wasm-opt -Oz`; UbotBuild keeps the output in
//! `frontend/app/src/lib/dwg/engine` with a `build.json` recording how. A panic aborts the instance (wasm32 has no
//! unwinding), so callers run it in a worker they can throw away.

use wasm_bindgen::prelude::*;

/// A DWG read into ASCII DXF, with notes on what the reader left out (records it skipped).
#[wasm_bindgen]
pub struct Conversion {
    dxf: Vec<u8>,
    notes: Vec<String>,
    version: String,
}

#[wasm_bindgen]
impl Conversion {
    /// The DXF bytes (moves them out: a second call returns nothing).
    #[wasm_bindgen(js_name = takeDxf)]
    pub fn take_dxf(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.dxf)
    }

    /// What the read left out, one sentence each (empty when the whole file was read).
    #[wasm_bindgen(getter)]
    pub fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    /// The DWG version code, e.g. "AC1032".
    #[wasm_bindgen(getter)]
    pub fn version(&self) -> String {
        self.version.clone()
    }
}

/// The DWG version code of a file ("AC1021"), or `undefined` when the bytes aren't a DWG.
#[wasm_bindgen(js_name = dwgVersion)]
pub fn dwg_version(bytes: &[u8]) -> Option<String> {
    cadcraft_dwg::version(bytes)
}

/// Read a DWG into ASCII DXF within the web limits (90 MB of DWG, 640 MB of DXF).
#[wasm_bindgen(js_name = dwgToDxf)]
pub fn dwg_to_dxf(bytes: &[u8]) -> Result<Conversion, JsError> {
    let Some(version) = cadcraft_dwg::version(bytes) else {
        return Err(JsError::new("DWG: the file is not an AutoCAD drawing (no AC10xx header)"));
    };
    let (dxf, notes) = cadcraft_dwg::dwg_to_dxf_noted(bytes, cadcraft_dwg::Limits::WEB).map_err(|e| JsError::new(&e))?;
    Ok(Conversion { dxf, notes, version })
}
