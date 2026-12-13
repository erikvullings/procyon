//! The one ONNX Runtime environment of the worker process. ONNX Runtime allows a single environment
//! per process, so every ONNX engine (the faces pack and the developer E5 bundle) shares this one.

use std::sync::OnceLock;

/// The shared environment, created on first use; a creation failure is kept and reported each time.
pub(crate) fn environment() -> Result<&'static ort::environment::Environment, String> {
    static ENVIRONMENT: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| ort::init().build().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::environment;

    #[test]
    fn every_onnx_engine_in_the_process_shares_one_environment() {
        let first = environment().expect("the ONNX Runtime environment is created");
        let second = environment().expect("the ONNX Runtime environment is reused");
        assert!(std::ptr::eq(first, second));
    }
}
