//! 开显卡。安装程序（`app/ariadne-setup`）用的也是这个文件。

use std::path::PathBuf;

use slint::wgpu_30::{WGPUConfiguration, wgpu};

/// 要一块什么样的。
pub struct Ask {
    /// 窗口要能透出后面的云母背景。Windows 上只有 DX12 走 DirectComposition 时画面才能带透明，
    /// 所以先试它。
    pub glass: bool,
    /// 编好的着色器留在哪个文件夹里，下次就不用再编；没有就不留。
    pub kept: Option<PathBuf>,
    /// 最大的贴图边长多少。
    pub side: u32,
}

/// 找显卡、开设备，只做一次。
///
/// 交给 Slint 自动做的话，它会把 Vulkan 和 DX12 都加载并探测两遍，窗口要晚一两秒才出来。
/// 所以一次只试一种；`WGPU_BACKEND` 可以指定。
///
/// 返回的第二项是窗口能不能透出后面的云母背景。
pub fn start(ask: &Ask) -> Result<(WGPUConfiguration, bool), String> {
    let order = match wgpu::Backends::from_env() {
        Some(b) if !b.is_empty() => vec![(b, false)],
        _ => {
            let dx = ask.glass.then_some((wgpu::Backends::DX12, true));
            let plain = [wgpu::Backends::VULKAN, wgpu::Backends::PRIMARY];
            dx.into_iter()
                .chain(plain.map(|b| (b, false)))
                .collect::<Vec<_>>()
        }
    };
    quicken(ask);
    let mut why = String::from(t!("没有可用的显卡"));
    for (i, (backends, glass)) in order.iter().enumerate() {
        let last = i + 1 == order.len();
        match pollster::block_on(open(*backends, *glass, last, ask.side)) {
            Ok(c) => return Ok((c, *glass)),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// DX12 上启动最慢的两件事：把用不上的显卡也初始化一遍，还有现编译着色器。只开 Windows 认为性能
/// 最高的那块（系统的“图形设置”里给这个程序指定过就用指定的），编好的着色器留着下次用。
fn quicken(ask: &Ask) {
    #[cfg(not(windows))]
    let _ = ask;
    #[cfg(windows)]
    {
        let _ = wgpu::hal::dx12::TUNING.set(wgpu::hal::dx12::Tuning {
            one_adapter: true,
            shader_cache: ask.kept.clone(),
            // 下面那一层留给窗口自己的背景（src/frame/corner.rs）。
            above: true,
        });
    }
}

async fn open(
    backends: wgpu::Backends,
    glass: bool,
    software_ok: bool,
    side: u32,
) -> Result<WGPUConfiguration, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.flags = wgpu::InstanceFlags::empty().with_env();
    desc.backends = backends;
    // 默认会先去 PATH 里找 dxcompiler.dll，找到谁家的都用；只用系统自带的编译器。
    desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    if glass {
        desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        // 系统的编译器优化起来很慢，窗口要晚出来一百多毫秒；显卡驱动反正会再优化一遍。
        desc.flags |= wgpu::InstanceFlags::DEBUG;
    }
    let instance = wgpu::Instance::new(desc);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|e| tf!("没有可用的显卡：{why}", why = e))?;
    if !software_ok && adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err(t!("仅有软件模拟的显卡").into());
    }
    // 三维模型要一次读好几块大数据，显卡给多少就要多少。
    let most = adapter.limits();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("ariadne"),
            // 默认会一次预留几百 MB；画面不大也不多，按需要拿就行。
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            // 默认上限的贴图边长不够放照片。
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: side,
                max_storage_buffers_per_shader_stage: most
                    .max_storage_buffers_per_shader_stage
                    .min(8),
                max_storage_buffer_binding_size: most.max_storage_buffer_binding_size,
                max_buffer_size: most.max_buffer_size,
                ..wgpu::Limits::downlevel_defaults()
            },
            ..Default::default()
        })
        .await
        .map_err(|e| tf!("无法初始化显卡：{why}", why = e))?;
    Ok(WGPUConfiguration::Manual {
        instance,
        adapter,
        device,
        queue,
    })
}
