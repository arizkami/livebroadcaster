//! Which GPU and graphics API draw the window and preview: picked from [`PreviewSettings`] when
//! Rune asks for a device.

use parking_lot::Mutex;
use rune_gpu::{AdapterInfo, Backend, DeviceType};

use crate::model::{GpuBackend, PreviewSettings};

/// What the last pick saw: every GPU's name, and the label of the one in use.
static SEEN: Mutex<(Vec<String>, Option<String>)> = Mutex::new((Vec::new(), None));

/// Discrete before integrated before anything else; on Windows DX12 before Vulkan (flip-model
/// presentation: even frame pacing with vsync, where a windowed Vulkan swapchain is composited by
/// DWM and drops to ~40 fps at 60 Hz).
fn rank(info: &AdapterInfo) -> (u8, u8) {
    let device = match info.device_type {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::VirtualGpu => 2,
        DeviceType::Other => 3,
        DeviceType::Cpu => 4,
    };
    let api = match info.backend {
        Backend::Dx12 if cfg!(windows) => 0,
        Backend::Vulkan | Backend::Metal => 1,
        _ => 2,
    };
    (device, api)
}

/// A label for an adapter: "NVIDIA GeForce GTX 1060 3GB · Vulkan · DiscreteGpu".
fn label(info: &AdapterInfo) -> String {
    format!("{} · {:?} · {:?}", info.name, info.backend, info.device_type)
}

/// The GPU's own name: OpenGL called it "NVIDIA GeForce GTX 1060 3GB/PCIe/SSE2", and settings
/// saved then may still say so.
fn base(name: &str) -> &str {
    name.split('/').next().unwrap_or(name).trim()
}

fn wants(backend: GpuBackend, info: &AdapterInfo) -> bool {
    match backend {
        // Rune has no OpenGL backend; settings saved by older versions may ask for it.
        GpuBackend::Auto | GpuBackend::Gl => true,
        // A settings file from Windows may still say DX12. That API does not exist elsewhere.
        GpuBackend::Dx12 => info.backend == Backend::Dx12 || !cfg!(windows),
        GpuBackend::Vulkan => info.backend == Backend::Vulkan,
    }
}

/// The adapter to use: the chosen GPU and API if they are there, else as close as possible.
pub fn pick(p: &PreviewSettings, adapters: &[AdapterInfo]) -> Option<usize> {
    let best = |usable: &dyn Fn(&AdapterInfo) -> bool| {
        adapters.iter().enumerate().filter(|(_, a)| usable(a)).min_by_key(|(_, a)| rank(a)).map(|(i, _)| i)
    };
    let named = |a: &AdapterInfo| p.adapter.as_ref().is_some_and(|n| base(&a.name).eq_ignore_ascii_case(base(n)));
    let chosen = best(&|a| named(a) && wants(p.backend, a)).or_else(|| best(&named));
    if let (Some(name), None) = (&p.adapter, chosen) {
        log::warn!("preview GPU \"{name}\" is not available; picking automatically");
    }
    let picked = chosen.or_else(|| best(&|a| wants(p.backend, a))).or_else(|| best(&|_| true));
    let mut names: Vec<String> = adapters.iter().map(|a| base(&a.name).to_string()).collect();
    names.sort();
    names.dedup();
    let using = picked.map(|i| label(&adapters[i]));
    if let Some(l) = &using {
        log::info!("preview GPU: {l}");
    }
    *SEEN.lock() = (names, using);
    picked
}

/// The GPU drawing the window, once one was picked.
pub fn in_use() -> Option<String> {
    SEEN.lock().1.clone()
}

/// Names of the GPUs there are.
pub fn names() -> Vec<String> {
    SEEN.lock().0.clone()
}
