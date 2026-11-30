//! ONNX 模型 I/O 规格探针（诊断用，非正式测试）。
//! 用法：cargo run --example onnx_io_probe -- <model.onnx> [model2.onnx] ...

use ort::session::Session;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env = lumina_lib::model_registry::build_ort_environment(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(),
    )?;
    for arg in std::env::args().skip(1) {
        let s = Session::builder(&env)?.commit_from_file(&arg)?;
        println!("== {}", arg);
        for i in s.inputs() {
            println!("  IN  {}  dtype={:?}", i.name(), i.dtype());
        }
        for o in s.outputs() {
            println!("  OUT {}  dtype={:?}", o.name(), o.dtype());
        }
    }
    Ok(())
}
