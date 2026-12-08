#![cfg(feature = "import-test")]
#![allow(dead_code)]

//! Whether this driver will take the guest's memory as a storage buffer.
//!
//! A console module reaches the title's memory through one storage buffer, and
//! copying a 64 KiB window is the thing these tests would replace: an
//! `AHardwareBuffer` mapped once, imported as device memory, and bound as the
//! buffer the shader indexes.
//!
//! Diagnostic only, under `VICTORY_IMPORT_TEST=1`. `smoke` answers "will the
//! driver import it at all", by usage mask; `read_back` answers the question that
//! decides the memory model — whether a shader reads bytes the CPU wrote.

use anyhow::{Result, bail};
use ash::vk;
use std::ffi::c_void;

/// `AHardwareBuffer_Desc`, the whole of it: the driver reads it as written.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Desc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub format: u32,
    pub usage: u64,
    pub stride: u32,
    pub rfu0: u32,
    pub rfu1: u64,
}

/// `AHARDWAREBUFFER_FORMAT_BLOB`: plain bytes, the only format a storage buffer
/// can come from.
const FORMAT_BLOB: u32 = 0x21;
const USAGE_GPU_DATA_BUFFER: u64 = 0x0000_0200;
const USAGE_CPU_WRITE_OFTEN: u64 = 0x0000_0040;
const USAGE_CPU_READ_OFTEN: u64 = 0x0000_0020;

#[link(name = "android")]
unsafe extern "C" {
    fn AHardwareBuffer_allocate(desc: *const Desc, out: *mut *mut c_void) -> i32;
    fn AHardwareBuffer_lock(
        buffer: *mut c_void,
        usage: u64,
        fence: i32,
        rect: *const c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn AHardwareBuffer_unlock(buffer: *mut c_void, fence: *mut i32) -> i32;
    fn AHardwareBuffer_release(buffer: *mut c_void);
}

/// The compute module that copies two dwords of an imported range out.
const READ_MODULE: &[u8] = include_bytes!("import_read.spv");

/// The module's words, in the layout `ShaderModuleCreateInfo` wants.
pub fn module_words() -> &'static [u32] {
    static WORDS: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        READ_MODULE
            .chunks_exact(4)
            .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
            .collect()
    })
}

/// Tries every usage mask that could carry the guest's memory, at one size.
///
/// # Safety
///
/// The device is alive and was created with
/// `VK_ANDROID_external_memory_android_hardware_buffer` enabled.
pub unsafe fn smoke(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    size: u64,
) {
    let variants: [(&str, u64); 4] = [
        ("gpu", USAGE_GPU_DATA_BUFFER),
        (
            "gpu+cpu",
            USAGE_GPU_DATA_BUFFER | USAGE_CPU_WRITE_OFTEN | USAGE_CPU_READ_OFTEN,
        ),
        ("gpu+cpu-w", USAGE_GPU_DATA_BUFFER | USAGE_CPU_WRITE_OFTEN),
        ("cpu", USAGE_CPU_WRITE_OFTEN | USAGE_CPU_READ_OFTEN),
    ];
    for (label, usage) in variants {
        tracing::warn!(size, label, "import-test begin");
        match unsafe { import_once(instance, device, memory, size, usage) } {
            Ok(line) => tracing::warn!(size, label, line = %line, "import"),
            Err(failure) => {
                tracing::warn!(size, label, failure = %format!("{failure:#}"), "import refused")
            }
        }
    }
}

unsafe fn allocate(size: u64, usage: u64) -> Result<*mut c_void> {
    let desc = Desc {
        width: u32::try_from(size).unwrap_or(u32::MAX),
        height: 1,
        layers: 1,
        format: FORMAT_BLOB,
        usage,
        ..Desc::default()
    };
    let mut buffer: *mut c_void = std::ptr::null_mut();
    let made = unsafe { AHardwareBuffer_allocate(&desc, &mut buffer) };
    if made != 0 || buffer.is_null() {
        bail!("AHardwareBuffer_allocate: {made}");
    }
    Ok(buffer)
}

/// Imports the AHB, binds a storage buffer over it, and says what the driver
/// reported. No dispatch: this is the "will it import" half.
unsafe fn import_once(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    size: u64,
    usage: u64,
) -> Result<String> {
    let ahb = unsafe { allocate(size, usage)? };
    let android =
        ash::android::external_memory_android_hardware_buffer::Device::new(instance, device);
    let mut properties = vk::AndroidHardwareBufferPropertiesANDROID::default();
    if let Err(failure) =
        unsafe { android.get_android_hardware_buffer_properties(ahb.cast(), &mut properties) }
    {
        unsafe { AHardwareBuffer_release(ahb) };
        bail!("properties: {failure}");
    }
    let (buffer, imported, needs, type_index) =
        match unsafe { import_buffer(device, memory, ahb, size, &properties) } {
            Ok(made) => made,
            Err(failure) => {
                unsafe { AHardwareBuffer_release(ahb) };
                return Err(failure);
            }
        };
    unsafe {
        device.free_memory(imported, None);
        device.destroy_buffer(buffer, None);
        AHardwareBuffer_release(ahb);
    }
    let flags = memory.memory_types[type_index as usize].property_flags;
    Ok(format!(
        "imported align={} type={type_index} size={} allocation={} host_visible={} device_local={}",
        needs.alignment,
        needs.size,
        properties.allocation_size,
        flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE),
        flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
    ))
}

/// A storage buffer over the imported AHB, and the memory it was bound to.
unsafe fn import_buffer(
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    ahb: *mut c_void,
    size: u64,
    properties: &vk::AndroidHardwareBufferPropertiesANDROID<'_>,
) -> Result<(vk::Buffer, vk::DeviceMemory, vk::MemoryRequirements, u32)> {
    let mut external = vk::ExternalMemoryBufferCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::ANDROID_HARDWARE_BUFFER_ANDROID);
    let create = vk::BufferCreateInfo::default()
        .size(size)
        .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .push_next(&mut external);
    let buffer = unsafe { device.create_buffer(&create, None) }?;
    let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let shared = needs.memory_type_bits & properties.memory_type_bits;
    let mut chosen = None;
    for index in 0..memory.memory_type_count {
        if shared & (1 << index) != 0 {
            chosen = Some(index);
            break;
        }
    }
    let Some(type_index) = chosen else {
        unsafe { device.destroy_buffer(buffer, None) };
        bail!(
            "no shared memory type (buffer 0x{:x}, import 0x{:x})",
            needs.memory_type_bits,
            properties.memory_type_bits
        );
    };
    let mut import = vk::ImportAndroidHardwareBufferInfoANDROID::default()
        .buffer(ahb.cast::<vk::AHardwareBuffer>());
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(needs.size)
        .memory_type_index(type_index)
        .push_next(&mut dedicated)
        .push_next(&mut import);
    let imported = match unsafe { device.allocate_memory(&allocate, None) } {
        Ok(imported) => imported,
        Err(failure) => {
            unsafe { device.destroy_buffer(buffer, None) };
            bail!("allocate_memory: {failure}");
        }
    };
    if let Err(failure) = unsafe { device.bind_buffer_memory(buffer, imported, 0) } {
        unsafe {
            device.free_memory(imported, None);
            device.destroy_buffer(buffer, None);
        }
        bail!("bind_buffer_memory: {failure}");
    }
    Ok((buffer, imported, needs, type_index))
}

/// Whether the GPU reads the bytes the CPU wrote into an imported AHB.
///
/// The usage mask that would make this official (`GPU_DATA_BUFFER`) is refused on
/// this device, so the import is a CPU-usage BLOB — the only mask gralloc will
/// allocate. This writes two dwords at the ends of the range through the CPU
/// mapping and has a one-thread compute module copy them into a host-visible
/// buffer: `ok` is the whole question the memory model rests on.
///
/// # Safety
///
/// The device and queue are alive, `family` is that queue's family, and nothing
/// the caller owns is using them.
pub unsafe fn read_back(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    family: u32,
    size: u64,
) {
    match unsafe { read_once(instance, device, memory, queue, family, size) } {
        Ok(line) => tracing::warn!(size, line = %line, "import-read"),
        Err(failure) => tracing::warn!(size, failure = %format!("{failure:#}"), "import-read refused"),
    }
}

unsafe fn read_once(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    family: u32,
    size: u64,
) -> Result<String> {
    const LAST_WORD: u64 = 16383;
    let first = 0x1234_5678u32;
    let last = 0x9ABC_DEF0u32;
    if size < 65536 {
        bail!("a range this small has no word at {LAST_WORD}");
    }

    let ahb = unsafe { allocate(size, USAGE_CPU_WRITE_OFTEN | USAGE_CPU_READ_OFTEN)? };

    // The CPU pattern, with the lock codes kept: a mapping that does not
    // round-trip on the CPU would make the GPU half meaningless.
    let (mut write_lock, mut read_lock, mut cpu_ok) = (-1, -1, false);
    let mut at: *mut c_void = std::ptr::null_mut();
    write_lock = unsafe {
        AHardwareBuffer_lock(
            ahb,
            USAGE_CPU_WRITE_OFTEN,
            -1,
            std::ptr::null(),
            (&raw mut at).cast(),
        )
    };
    if write_lock == 0 && !at.is_null() {
        unsafe {
            std::ptr::write_volatile(at.cast::<u32>(), first);
            std::ptr::write_volatile(at.cast::<u8>().add((LAST_WORD * 4) as usize).cast::<u32>(), last);
            AHardwareBuffer_unlock(ahb, std::ptr::null_mut());
        }
        let mut back: *mut c_void = std::ptr::null_mut();
        read_lock = unsafe {
            AHardwareBuffer_lock(
                ahb,
                USAGE_CPU_READ_OFTEN,
                -1,
                std::ptr::null(),
                (&raw mut back).cast(),
            )
        };
        if read_lock == 0 && !back.is_null() {
            let seen_first = unsafe { std::ptr::read_volatile(back.cast::<u32>()) };
            let seen_last = unsafe {
                std::ptr::read_volatile(
                    back.cast::<u8>().add((LAST_WORD * 4) as usize).cast::<u32>(),
                )
            };
            cpu_ok = seen_first == first && seen_last == last;
            unsafe { AHardwareBuffer_unlock(ahb, std::ptr::null_mut()) };
        }
    }

    let android =
        ash::android::external_memory_android_hardware_buffer::Device::new(instance, device);
    let mut properties = vk::AndroidHardwareBufferPropertiesANDROID::default();
    if let Err(failure) =
        unsafe { android.get_android_hardware_buffer_properties(ahb.cast(), &mut properties) }
    {
        unsafe { AHardwareBuffer_release(ahb) };
        bail!("properties: {failure}");
    }
    let (source, imported, needs, type_index) =
        match unsafe { import_buffer(device, memory, ahb, size, &properties) } {
            Ok(made) => made,
            Err(failure) => {
                unsafe { AHardwareBuffer_release(ahb) };
                return Err(failure);
            }
        };

    let teardown = |sink: Option<(vk::Buffer, vk::DeviceMemory)>,
                    extras: Option<(vk::CommandPool, vk::DescriptorPool, vk::Pipeline, vk::PipelineLayout, vk::DescriptorSetLayout, vk::ShaderModule, vk::Fence)>| {
        unsafe {
            if let Some((command_pool, pool, pipeline, layout, set_layout, module, fence)) = extras {
                device.destroy_fence(fence, None);
                device.destroy_command_pool(command_pool, None);
                device.destroy_descriptor_pool(pool, None);
                device.destroy_pipeline(pipeline, None);
                device.destroy_pipeline_layout(layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.destroy_shader_module(module, None);
            }
            if let Some((sink, sink_memory)) = sink {
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            device.free_memory(imported, None);
            device.destroy_buffer(source, None);
            AHardwareBuffer_release(ahb);
        }
    };

    // The readback buffer: host visible and coherent, so the mapped read after
    // the fence is the GPU's own value.
    let sink_create = vk::BufferCreateInfo::default()
        .size(8)
        .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let sink = match unsafe { device.create_buffer(&sink_create, None) } {
        Ok(sink) => sink,
        Err(failure) => {
            teardown(None, None);
            bail!("create readback buffer: {failure}");
        }
    };
    let sink_needs = unsafe { device.get_buffer_memory_requirements(sink) };
    let mut sink_type = None;
    for index in 0..memory.memory_type_count {
        let flags = memory.memory_types[index as usize].property_flags;
        if sink_needs.memory_type_bits & (1 << index) != 0
            && flags.contains(
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )
        {
            sink_type = Some(index);
            break;
        }
    }
    let Some(sink_type) = sink_type else {
        unsafe { device.destroy_buffer(sink, None) };
        teardown(None, None);
        bail!("no host-visible memory for the readback");
    };
    let sink_memory = match unsafe {
        device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(sink_needs.size)
                .memory_type_index(sink_type),
            None,
        )
    } {
        Ok(memory) => memory,
        Err(failure) => {
            unsafe { device.destroy_buffer(sink, None) };
            teardown(None, None);
            bail!("allocate readback memory: {failure}");
        }
    };
    if let Err(failure) = unsafe { device.bind_buffer_memory(sink, sink_memory, 0) } {
        unsafe {
            device.free_memory(sink_memory, None);
            device.destroy_buffer(sink, None);
        }
        teardown(None, None);
        bail!("bind readback memory: {failure}");
    }

    // Two storage buffers and the one-thread module.
    let bindings = [
        vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
        vk::DescriptorSetLayoutBinding::default()
            .binding(1)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
    ];
    let set_layout = match unsafe {
        device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
            None,
        )
    } {
        Ok(layout) => layout,
        Err(failure) => {
            unsafe {
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_descriptor_set_layout: {failure}");
        }
    };
    let layouts = [set_layout];
    let pipeline_layout = match unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
            None,
        )
    } {
        Ok(layout) => layout,
        Err(failure) => {
            unsafe {
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_pipeline_layout: {failure}");
        }
    };
    let module = match unsafe {
        device.create_shader_module(
            &vk::ShaderModuleCreateInfo::default().code(module_words()),
            None,
        )
    } {
        Ok(module) => module,
        Err(failure) => {
            unsafe {
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_shader_module: {failure}");
        }
    };
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(module)
        .name(c"main");
    let pipeline = match unsafe {
        device.create_compute_pipelines(
            vk::PipelineCache::null(),
            &[vk::ComputePipelineCreateInfo::default()
                .stage(stage)
                .layout(pipeline_layout)],
            None,
        )
    } {
        Ok(made) => made[0],
        Err((_, failure)) => {
            unsafe {
                device.destroy_shader_module(module, None);
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_compute_pipelines: {failure}");
        }
    };

    let pool = match unsafe {
        device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(1)
                .pool_sizes(&[vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(2)]),
            None,
        )
    } {
        Ok(pool) => pool,
        Err(failure) => {
            unsafe {
                device.destroy_pipeline(pipeline, None);
                device.destroy_shader_module(module, None);
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_descriptor_pool: {failure}");
        }
    };
    let set = match unsafe {
        device.allocate_descriptor_sets(
            &vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(pool)
                .set_layouts(&layouts),
        )
    } {
        Ok(sets) => sets[0],
        Err(failure) => {
            unsafe {
                device.destroy_descriptor_pool(pool, None);
                device.destroy_pipeline(pipeline, None);
                device.destroy_shader_module(module, None);
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("allocate_descriptor_sets: {failure}");
        }
    };
    let source_info = [vk::DescriptorBufferInfo::default()
        .buffer(source)
        .offset(0)
        .range(size)];
    let sink_info = [vk::DescriptorBufferInfo::default()
        .buffer(sink)
        .offset(0)
        .range(8)];
    let writes = [
        vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&source_info),
        vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(1)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&sink_info),
    ];
    unsafe { device.update_descriptor_sets(&writes, &[]) };

    let command_pool = match unsafe {
        device.create_command_pool(
            &vk::CommandPoolCreateInfo::default().queue_family_index(family),
            None,
        )
    } {
        Ok(pool) => pool,
        Err(failure) => {
            unsafe {
                device.destroy_descriptor_pool(pool, None);
                device.destroy_pipeline(pipeline, None);
                device.destroy_shader_module(module, None);
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_command_pool: {failure}");
        }
    };
    let fence = match unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) } {
        Ok(fence) => fence,
        Err(failure) => {
            unsafe {
                device.destroy_command_pool(command_pool, None);
                device.destroy_descriptor_pool(pool, None);
                device.destroy_pipeline(pipeline, None);
                device.destroy_shader_module(module, None);
                device.destroy_pipeline_layout(pipeline_layout, None);
                device.destroy_descriptor_set_layout(set_layout, None);
                device.free_memory(sink_memory, None);
                device.destroy_buffer(sink, None);
            }
            teardown(None, None);
            bail!("create_fence: {failure}");
        }
    };

    let submitted = unsafe { dispatch(device, queue, family, command_pool, fence, pipeline, pipeline_layout, set) };
    let read = match submitted {
        Ok(()) => unsafe {
            device
                .map_memory(sink_memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
                .map(|mapped| {
                    let pair = {
                        let words = std::slice::from_raw_parts(mapped.cast::<u32>(), 2);
                        (words[0], words[1])
                    };
                    device.unmap_memory(sink_memory);
                    pair
                })
        },
        Err(failure) => Err(failure),
    };

    let extras = Some((
        command_pool,
        pool,
        pipeline,
        pipeline_layout,
        set_layout,
        module,
        fence,
    ));
    let flags = memory.memory_types[type_index as usize].property_flags;
    let answer = read.map(|(seen_first, seen_last)| {
        format!(
            "cpu_ok={cpu_ok} lock_w={write_lock} lock_r={read_lock} align={} type={type_index} \
             host_visible={} host_coherent={} device_local={} readback=0x{seen_first:08x},0x{seen_last:08x} \
             expected=0x{first:08x},0x{last:08x} ok={}",
            needs.alignment,
            flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE),
            flags.contains(vk::MemoryPropertyFlags::HOST_COHERENT),
            flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL),
            seen_first == first && seen_last == last
        )
    });
    teardown(Some((sink, sink_memory)), extras);
    answer.map_err(|failure| anyhow::anyhow!("readback: {failure}"))
}

unsafe fn dispatch(
    device: &ash::Device,
    queue: vk::Queue,
    family: u32,
    command_pool: vk::CommandPool,
    fence: vk::Fence,
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set: vk::DescriptorSet,
) -> std::result::Result<(), vk::Result> {
    let _ = family;
    let command = unsafe {
        device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )
    }?[0];
    unsafe {
        device.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())?;
        device.cmd_bind_pipeline(command, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_bind_descriptor_sets(
            command,
            vk::PipelineBindPoint::COMPUTE,
            layout,
            0,
            &[set],
            &[],
        );
        device.cmd_dispatch(command, 1, 1, 1);
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ);
        device.cmd_pipeline_barrier(
            command,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &[barrier],
            &[],
            &[],
        );
        device.end_command_buffer(command)?;
    }
    let commands = [command];
    let submit = vk::SubmitInfo::default().command_buffers(&commands);
    unsafe {
        device.queue_submit(queue, &[submit], fence)?;
        // A finite wait: a device that never signals must report itself instead
        // of silencing the whole run on the startup path.
        if let Err(failure) = device.wait_for_fences(&[fence], true, 5_000_000_000) {
            tracing::warn!(failure = %failure, "import-read timeout");
            return Err(failure);
        }
    }
    Ok(())
}

/// The allocation matrix: sizes against usage masks, every descriptor field set
/// explicitly. `EINVAL` from `AHardwareBuffer_allocate` is also what a wrong
/// format, height or layer count returns, so this varies size and usage only and
/// pins `format=0x21`, `width=bytes`, `height=1`, `layers=1`, `stride=0`.
///
/// # Safety
///
/// The device is alive, created with the AHB extension, and nothing else is using
/// the queue.
pub unsafe fn matrix(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    family: u32,
) {
    let sizes = [1u64 << 16, 4 << 20, 64 << 20, 256 << 20];
    let usages: [(&str, u64); 2] = [
        ("gpu", USAGE_GPU_DATA_BUFFER),
        ("gpu+cpu-w", USAGE_GPU_DATA_BUFFER | USAGE_CPU_WRITE_OFTEN),
    ];
    let mut any_gpu = false;
    for size in sizes {
        for (label, usage) in usages {
            let mut desc = Desc {
                width: u32::try_from(size).unwrap_or(u32::MAX),
                height: 1,
                layers: 1,
                format: FORMAT_BLOB,
                usage,
                stride: 0,
                rfu0: 0,
                rfu1: 0,
            };
            let mut buffer: *mut c_void = std::ptr::null_mut();
            let made = unsafe { AHardwareBuffer_allocate(&desc, &mut buffer) };
            if made != 0 || buffer.is_null() {
                tracing::warn!(size, label, usage = format_args!("0x{usage:x}"), fmt = "0x21", result = made, "ahb");
                if made == 0 {
                    unsafe { AHardwareBuffer_release(buffer) };
                }
                continue;
            }
            // What the device made of it, and whether the import follows.
            desc = Desc::default();
            let android = ash::android::external_memory_android_hardware_buffer::Device::new(
                instance, device,
            );
            let mut properties = vk::AndroidHardwareBufferPropertiesANDROID::default();
            let imported = match unsafe {
                android.get_android_hardware_buffer_properties(buffer.cast(), &mut properties)
            } {
                Ok(()) => unsafe { import_buffer(device, memory, buffer, size, &properties) },
                Err(failure) => Err(anyhow::anyhow!("properties: {failure}")),
            };
            match imported {
                Ok((vk_buffer, device_memory, needs, type_index)) => {
                    any_gpu = true;
                    tracing::warn!(
                        size,
                        label,
                        usage = format_args!("0x{usage:x}"),
                        fmt = "0x21",
                        alignment = needs.alignment,
                        type_index,
                        allocation = properties.allocation_size,
                        result = "ok",
                        "ahb"
                    );
                    unsafe {
                        device.free_memory(device_memory, None);
                        device.destroy_buffer(vk_buffer, None);
                        AHardwareBuffer_release(buffer);
                    }
                }
                Err(failure) => {
                    tracing::warn!(
                        size,
                        label,
                        usage = format_args!("0x{usage:x}"),
                        fmt = "0x21",
                        result = "allocated, import refused",
                        failure = %format!("{failure:#}"),
                        "ahb"
                    );
                    unsafe { AHardwareBuffer_release(buffer) };
                }
            }
        }
    }
    // Only if the GPU-usage route lives: does a shader read what the CPU wrote.
    if any_gpu {
        for size in [1u64 << 16, 4 << 20] {
            unsafe { read_back(instance, device, memory, queue, family, size) };
        }
    }
}

/// dma-heap: memory that is both CPU-mappable and importable as a dma-buf.
///
/// `/dev/dma_heap/system` allocates from the same pool gralloc uses, and its
/// buffer is what `VK_KHR_external_memory_fd` imports. No `AHardwareBuffer`
/// usage mask is involved, which is the thing that closed that route.
///
/// # Safety
///
/// The device is alive, created with `VK_KHR_external_memory_fd`, and nothing
/// else is using the queue.
pub unsafe fn dma(instance: &ash::Instance, device: &ash::Device, memory: &vk::PhysicalDeviceMemoryProperties) {
    for size in [1u64 << 16, 4 << 20, 64 << 20] {
        match unsafe { dma_once(instance, device, memory, size) } {
            Ok(line) => tracing::warn!(size, line = %line, "dma-heap"),
            Err(failure) => tracing::warn!(size, failure = %format!("{failure:#}"), "dma-heap refused"),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct HeapAllocation {
    len: u64,
    fd: u32,
    fd_flags: u32,
    heap_flags: u64,
}

const DMA_HEAP_IOCTL_ALLOC: u64 = 0xC018_4800;

unsafe extern "C" {
    fn open(path: *const std::os::raw::c_char, flags: i32, ...) -> i32;
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn close(fd: i32) -> i32;
    fn dup(fd: i32) -> i32;
    fn mmap(addr: *mut c_void, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, length: usize) -> i32;
}

unsafe fn dma_once(
    instance: &ash::Instance,
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    size: u64,
) -> Result<String> {
    let path = c"/dev/dma_heap/system";
    // O_RDWR: mapping with PROT_WRITE on an O_RDONLY fd is EACCES, which is
    // exactly what the first run of this test got.
    let heap = unsafe { open(path.as_ptr(), 2) };
    if heap < 0 {
        let errno = std::io::Error::last_os_error();
        bail!("open /dev/dma_heap/system: {errno}");
    }
    let mut allocate = HeapAllocation { len: size, ..HeapAllocation::default() };
    let asked = unsafe { ioctl(heap, DMA_HEAP_IOCTL_ALLOC, &mut allocate) };
    unsafe { close(heap) };
    if asked != 0 {
        let errno = std::io::Error::last_os_error();
        bail!("DMA_HEAP_IOCTL_ALLOC len={size}: {errno}");
    }
    let fd = allocate.fd as i32;
    // CPU-mappable: the pattern goes in here, and the same pages are imported.
    let mapped = unsafe { mmap(std::ptr::null_mut(), size as usize, 3, 1, fd, 0) };
    if mapped as isize == -1 {
        let errno = std::io::Error::last_os_error();
        unsafe { close(fd) };
        bail!("mmap of the dma-buf: {errno}");
    }
    unsafe { std::ptr::write_volatile(mapped.cast::<u32>(), 0x5EED_1234) };
    let _ = unsafe { munmap(mapped, size as usize) };

    // The import: what memory types the driver says the dma-buf may live in.
    let external = ash::khr::external_memory_fd::Device::new(instance, device);
    let mut fd_properties = vk::MemoryFdPropertiesKHR::default();
    let shared = unsafe { dup(fd) };
    let queried = unsafe {
        (external.fp().get_memory_fd_properties_khr)(
            device.handle(),
            vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            shared,
            &mut fd_properties,
        )
    };
    unsafe { close(shared) };
    let queried = match queried {
        vk::Result::SUCCESS => Ok(()),
        other => Err(other),
    };
    if let Err(failure) = queried {
        unsafe { close(fd) };
        bail!("get_memory_fd_properties: {failure}");
    }

    let mut handles = vk::ExternalMemoryBufferCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let create = vk::BufferCreateInfo::default()
        .size(size)
        .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .push_next(&mut handles);
    let buffer = unsafe { device.create_buffer(&create, None) }?;
    let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
    let common = needs.memory_type_bits & fd_properties.memory_type_bits;
    let mut type_index = None;
    for index in 0..memory.memory_type_count {
        if common & (1 << index) != 0 {
            type_index = Some(index);
            break;
        }
    }
    let Some(type_index) = type_index else {
        unsafe {
            device.destroy_buffer(buffer, None);
            close(fd);
        }
        bail!("no shared memory type (buffer 0x{:x} fd 0x{:x})", needs.memory_type_bits, fd_properties.memory_type_bits);
    };
    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(fd);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(needs.size)
        .memory_type_index(type_index)
        .push_next(&mut dedicated)
        .push_next(&mut import);
    let imported = match unsafe { device.allocate_memory(&allocate, None) } {
        Ok(imported) => imported,
        Err(failure) => {
            unsafe {
                device.destroy_buffer(buffer, None);
                close(fd);
            }
            bail!("allocate_memory from a dma-buf: {failure}");
        }
    };
    let bound = unsafe { device.bind_buffer_memory(buffer, imported, 0) };
    let flags = memory.memory_types[type_index as usize].property_flags;
    unsafe {
        device.free_memory(imported, None);
        device.destroy_buffer(buffer, None);
        close(fd);
    }
    bound.map_err(|failure| anyhow::anyhow!("bind_buffer_memory: {failure}"))?;
    Ok(format!(
        "mmap=ok align={} type={type_index} size={} host_visible={} device_local={} ok=true",
        needs.alignment,
        needs.size,
        flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE),
        flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
    ))
}
