//! Windows graphics instance configuration, applied before wgpu can initialize any driver.

use eframe::{
    NativeOptions,
    egui_wgpu::WgpuSetup,
    wgpu::{self, Backends, DeviceType, Dx12Compiler},
};

/// The backends tried, in order, when `WGPU_BACKEND` names none.
const PROBE_ORDER: [Backends; 3] = [Backends::DX12, Backends::VULKAN, Backends::GL];

/// The first of [`PROBE_ORDER`] with a graphics card, given the device types each one found.
/// DirectX 12 also lists Microsoft's software rasterizer (WARP, [`DeviceType::Cpu`]); on a card
/// with no DirectX 12 driver (GeForce GT 730 Fermi, Intel HD before Haswell) wgpu drew the whole
/// window with it, and UbotCAD lagged from the moment it opened (UBOT CAD góp ý 10/11). Vulkan
/// or OpenGL still reach the card there. With no card anywhere, DirectX 12 (WARP) remains.
pub fn pick_backends(found: &[(Backends, Vec<DeviceType>)]) -> Backends {
    found.iter().find(|(_, types)| types.iter().any(|t| *t != DeviceType::Cpu)).map_or(Backends::DX12, |(b, _)| *b)
}

/// Probe [`PROBE_ORDER`] until one finds a graphics card (see [`pick_backends`]). OpenGL is only
/// created when neither DirectX 12 nor Vulkan has a card: initializing it can crash AMD's driver
/// (see [`configure`]), and an AMD card that old has nothing else.
pub fn probe_backends(compiler: &Dx12Compiler) -> Backends {
    let mut found = Vec::new();
    for backends in PROBE_ORDER {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        desc.backend_options.dx12.shader_compiler = compiler.clone();
        let instance = wgpu::Instance::new(desc);
        let adapters = block_on(instance.enumerate_adapters(backends));
        let infos: Vec<wgpu::AdapterInfo> = adapters.iter().map(wgpu::Adapter::get_info).collect();
        log::info!(
            "graphics probe {backends:?}: {}",
            if infos.is_empty() {
                "no adapter".to_string()
            } else {
                infos.iter().map(|i| format!("{} ({:?})", i.name, i.device_type)).collect::<Vec<_>>().join(", ")
            }
        );
        found.push((backends, infos.iter().map(|i| i.device_type).collect()));
        if infos.iter().any(|i| i.device_type != DeviceType::Cpu) {
            return backends;
        }
    }
    log::warn!("graphics probe: no DirectX 12, Vulkan or OpenGL graphics card; drawing in software");
    pick_backends(&found)
}

/// `CADCRAFT_SOFTWARE_RENDERER=1`: draw with Microsoft's software rasterizer (WARP) on DirectX
/// 12, as a machine with no usable graphics card driver does, to measure the worst case.
pub fn use_software_renderer(options: &mut NativeOptions) {
    if let WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup {
        create.instance_descriptor.backends = Backends::DX12;
        create.native_adapter_selector = Some(std::sync::Arc::new(|adapters, _| {
            adapters.iter().find(|a| a.get_info().device_type == DeviceType::Cpu).cloned().ok_or_else(|| "no software adapter".to_string())
        }));
        log::info!("Windows graphics: software renderer (CADCRAFT_SOFTWARE_RENDERER)");
    }
}

/// Run a future that completes without waiting (wgpu's native adapter enumeration).
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// Default to DirectX 12 with FXC before creating the wgpu instance. Explicit
/// `WGPU_BACKEND` and `WGPU_DX12_COMPILER` choices, read by the caller, take precedence.
pub fn configure(options: &mut NativeOptions, backend_override: Option<Backends>, compiler_override: Option<Dx12Compiler>) {
    if let WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup {
        // eframe's default includes GL. Creating that backend can crash inside AMD's
        // atio6axx.dll before adapter selection or any Rust error handling runs, so the
        // window never appears. Choosing an adapter afterwards is too late: only leaving GL
        // out of the instance avoids it. This matches the verified WGPU_BACKEND=dx12
        // workaround without mutating process environment variables.
        create.instance_descriptor.backends = backend_override.unwrap_or(Backends::DX12);
        // Auto can load another program's dxcompiler.dll without a matching dxil.dll.
        // That fails wgpu's indirect-validation pipeline and loses the device before
        // the first frame (issue #608). FXC uses the Windows-provided compiler runtime.
        create.instance_descriptor.backend_options.dx12.shader_compiler = compiler_override.unwrap_or(Dx12Compiler::Fxc);
        log::info!(
            "Windows graphics: backends={:?}, DX12 compiler={:?}",
            create.instance_descriptor.backends,
            create.instance_descriptor.backend_options.dx12.shader_compiler
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured_backends(backend_override: Option<Backends>) -> Backends {
        let mut options = NativeOptions::default();
        configure(&mut options, backend_override, None);
        let WgpuSetup::CreateNew(create) = options.wgpu_options.wgpu_setup else {
            panic!("default native options must create a wgpu instance");
        };
        create.instance_descriptor.backends
    }

    #[test]
    fn windows_default_initializes_only_dx12() {
        // eframe's own default (PRIMARY | GL) would initialize OpenGL as well.
        let WgpuSetup::CreateNew(eframe_default) = NativeOptions::default().wgpu_options.wgpu_setup else {
            panic!("default native options must create a wgpu instance");
        };
        assert!(eframe_default.instance_descriptor.backends.contains(Backends::GL));
        assert_eq!(configured_backends(None), Backends::DX12);
    }

    #[test]
    fn windows_default_uses_fxc_instead_of_searching_for_dxc() {
        let mut options = NativeOptions::default();
        if let WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup {
            // Auto can find an unrelated DXC without its matching DXIL runtime (issue #608).
            create.instance_descriptor.backend_options.dx12.shader_compiler = Dx12Compiler::Auto;
        }
        configure(&mut options, None, None);
        let WgpuSetup::CreateNew(create) = options.wgpu_options.wgpu_setup else {
            panic!("default native options must create a wgpu instance");
        };
        assert!(matches!(create.instance_descriptor.backend_options.dx12.shader_compiler, Dx12Compiler::Fxc));
    }

    #[test]
    fn explicit_compiler_and_backend_overrides_are_preserved() {
        let backends = Backends::VULKAN | Backends::DX12;
        for compiler in
            [Dx12Compiler::Fxc, Dx12Compiler::Auto, Dx12Compiler::StaticDxc, Dx12Compiler::DynamicDxc { dxc_path: "custom/dxcompiler.dll".into() }]
        {
            let mut options = NativeOptions::default();
            configure(&mut options, Some(backends), Some(compiler.clone()));
            let WgpuSetup::CreateNew(create) = options.wgpu_options.wgpu_setup else {
                panic!("default native options must create a wgpu instance");
            };
            assert_eq!(create.instance_descriptor.backends, backends);
            match (compiler, create.instance_descriptor.backend_options.dx12.shader_compiler) {
                (Dx12Compiler::Fxc, Dx12Compiler::Fxc)
                | (Dx12Compiler::Auto, Dx12Compiler::Auto)
                | (Dx12Compiler::StaticDxc, Dx12Compiler::StaticDxc) => {}
                (Dx12Compiler::DynamicDxc { dxc_path: expected }, Dx12Compiler::DynamicDxc { dxc_path: actual }) => {
                    assert_eq!(actual, expected);
                }
                (expected, actual) => panic!("compiler override changed from {expected:?} to {actual:?}"),
            }
        }
    }

    #[test]
    fn the_first_backend_with_a_graphics_card_is_chosen() {
        use DeviceType::*;
        let dx12_card = [(Backends::DX12, vec![DiscreteGpu, Cpu])];
        assert_eq!(pick_backends(&dx12_card), Backends::DX12);
        // A card with no DirectX 12 driver: DirectX 12 lists only WARP, Vulkan the card.
        let fermi = [(Backends::DX12, vec![Cpu]), (Backends::VULKAN, vec![]), (Backends::GL, vec![DiscreteGpu])];
        assert_eq!(pick_backends(&fermi), Backends::GL);
        let kepler = [(Backends::DX12, vec![Cpu]), (Backends::VULKAN, vec![DiscreteGpu])];
        assert_eq!(pick_backends(&kepler), Backends::VULKAN);
        // No card at all: DirectX 12 with WARP still draws.
        assert_eq!(pick_backends(&[(Backends::DX12, vec![Cpu]), (Backends::VULKAN, vec![]), (Backends::GL, vec![])]), Backends::DX12);
        assert_eq!(pick_backends(&[]), Backends::DX12);
    }

    #[test]
    fn explicit_backend_override_is_preserved() {
        for backends in [Backends::VULKAN, Backends::GL, Backends::DX12, Backends::VULKAN | Backends::DX12, Backends::empty()] {
            assert_eq!(configured_backends(Some(backends)), backends);
        }
    }
}
