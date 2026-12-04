use candle_core::Device;

/// The device that runs the models: the GPU the crate was built for when
/// the machine has a usable one, else the CPU. candle does not fall back
/// by itself: asking for a GPU that is not there is an error.
pub(crate) fn device() -> Device {
    #[cfg(feature = "cuda")]
    match Device::new_cuda(0) {
        Ok(device) => return device,
        Err(error) => tracing::warn!("no usable CUDA GPU, models run on the CPU: {error}"),
    }
    #[cfg(feature = "metal")]
    match Device::new_metal(0) {
        Ok(device) => return device,
        Err(error) => tracing::warn!("no usable Metal GPU, models run on the CPU: {error}"),
    }
    Device::Cpu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(any(feature = "cuda", feature = "metal")))]
    fn a_build_without_a_gpu_feature_runs_on_the_cpu() {
        assert!(device().is_cpu());
    }
}
