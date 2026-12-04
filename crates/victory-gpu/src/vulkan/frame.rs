//! One of the title's closed command lists, run on the host's Vulkan device.
//!
//! The loader records every call the title makes on a command list and hands a
//! closed list over whole: the slot, the six arguments, and the instruction the
//! call came from. The title never calls `ExecuteCommandLists`, so a closed list
//! is the only place its frame work exists, and what runs it is here.
//!
//! What this is not: a D3D12 implementation. It runs the commands whose meaning
//! is proven by the call site and whose effect can be produced on Vulkan — a
//! render target bind, a clear, a pipeline state with a vertex and a pixel
//! stage, a root constant buffer, a root shader resource view, and a draw.
//! Everything else is counted and named, once, and never invented: a command
//! this file cannot run is a line in the log, not a pixel nobody can account
//! for.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Reads the title's memory without faulting: `(address, out)` returns whether
/// the bytes were there. The loader answers it from the process that owns the
/// guest's pages, so a bad pointer is a miss and not a signal -- a fault here
/// lands in the loader's handler, which is written for the guest and loops.
pub type Reader<'a> = &'a dyn Fn(u64, &mut [u8]) -> bool;
use std::ffi::CString;

use anyhow::{Context, Result, anyhow, bail};
use ash::vk;

use super::pipeline::{self, D3d12Blend, D3d12Depth, D3d12Raster, Graphics, Output, Stage, State, Target as Pass};
use super::{Image, descriptor};

/// The slots this executor acts on, by the Xbox list's numbering (the table the
/// Windows host installs, `crate::list`): the console's own methods start at
/// 0x198 for the clears, which is why the clear is 52 and not 46.
pub mod slot {
    pub const DRAW: u32 = 12;
    pub const DRAW_INDEXED: u32 = 13;
    pub const TOPOLOGY: u32 = 20;
    pub const VIEWPORT: u32 = 21;
    pub const SCISSOR: u32 = 22;
    pub const PIPELINE: u32 = 25;
    pub const ROOT_TABLE: u32 = 36;
    pub const ROOT_CBV: u32 = 42;
    pub const ROOT_SRV: u32 = 44;
    pub const INDEX_BUFFER: u32 = 47;
    pub const VERTEX_BUFFERS: u32 = 48;
    pub const TARGETS: u32 = 50;
    pub const CLEAR_TARGET: u32 = 52;
}

/// A resource the title committed, as the loader reported it.
#[derive(Clone, Copy, Debug)]
pub struct Resource {
    /// `D3D12_RESOURCE_DESC`, the 56 bytes the title wrote.
    pub description: [u8; 56],
    /// The memory this process owns for it. The guest's addresses are the
    /// host's: one address space, so a shader's texels are at this pointer.
    pub address: u64,
    pub bytes: u64,
}

impl Default for Resource {
    fn default() -> Self {
        Resource {
            description: [0u8; 56],
            address: 0,
            bytes: 0,
        }
    }
}

impl Resource {
    fn word(&self, at: usize) -> u32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&self.description[at..at + 4]);
        u32::from_le_bytes(b)
    }

    fn quad(&self, at: usize) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.description[at..at + 8]);
        u64::from_le_bytes(b)
    }

    /// 1 is a buffer, 2 a 1D texture, 3 a 2D texture.
    pub fn dimension(&self) -> u32 {
        self.word(0)
    }

    pub fn width(&self) -> u64 {
        self.quad(16)
    }

    pub fn height(&self) -> u32 {
        self.word(24)
    }

    /// The Microsoft format number.
    pub fn format(&self) -> u32 {
        self.word(32)
    }

    pub fn is_buffer(&self) -> bool {
        self.dimension() == 1
    }
}

/// One of the title's closed lists.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub slots: Vec<u32>,
    pub args: Vec<[u64; 6]>,
    pub from: Vec<u64>,
}

impl List {
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// One of the title's pipeline states: the blob it was created from, and the form
/// the loader said that blob is.
#[derive(Clone, Debug, Default)]
pub struct PipelineState {
    pub bytes: Vec<u8>,
    pub kind: PipelineKind,
}

/// Which of the two forms a pipeline blob arrived in.
///
/// The loader knows this at the call it makes and used to throw it away, which left
/// the host deciding from the length: a subobject stream of exactly the canonical
/// description's size was then silently read as a description. `Unknown` is a
/// loader that did not say, and is decided by length alone — what this host did
/// before the kind crossed the boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PipelineKind {
    #[default]
    Unknown,
    /// `D3D12_GRAPHICS_PIPELINE_STATE_DESC`, through `CreatePipelineState`.
    Description,
    /// A `{size, pointer}` subobject stream, through the device extension.
    Stream,
}

/// What running one list did, for the log and for the frame that shows it.
#[derive(Debug, Default)]
pub struct Report {
    pub commands: usize,
    pub clears: u32,
    pub draws: u32,
    /// What was recognised and deliberately not run, by slot, with the reason.
    pub skipped: Vec<(u32, String)>,
    pub clear_colour: Option<[f32; 4]>,
    pub extent: Option<vk::Extent2D>,
    /// The image the list filled, in the layout a sampler wants.
    pub target: Option<vk::ImageView>,
    /// One draw, described in the terms that decide whether a valid pipeline can
    /// still produce no pixels. Carried here because an event emitted at the draw
    /// itself does not reach the log, while events from the host do.
    pub draw_detail: Option<String>,
    /// The draw the list offered and the guard that refused it: a draw with no
    /// state bound, a state whose pipeline this host never built, and a pipeline
    /// that exists but whose draw still issued nothing look identical from the
    /// outside, and only the counters tell them apart.
    pub draws_unstated: u32,
    pub draws_unpiped: u32,
}

/// A translator from the title's DXIL to a SPIR-V module and its entry point.
pub type Translator<'a> = dyn Fn(&[u8]) -> Result<(Vec<u32>, String)> + 'a;

/// A program assembled in place of one whose container carries no code: the
/// stage (true for vertex) and the colour that state draws with.
pub type StandIn<'a> = &'a dyn Fn(bool, [f32; 3]) -> Result<(Vec<u32>, String)>;

/// Whether a container was stripped of its code: the `NOBC` marker with no
/// bitcode magic anywhere in the blob.
fn stripped(container: &[u8]) -> bool {
    const BITCODE: [u8; 4] = [0x42, 0x43, 0xc0, 0xde];
    container.windows(4).any(|window| window == b"NOBC")
        && !container.windows(4).any(|window| window == BITCODE)
}

/// Writes a state's description and its two programs where they can be read by hand.
///
/// A program that will not parse is a question about bytes, and no amount of logging
/// answers it: the bytes have to be on a disk. Inert unless `GDK_DUMP_STAGE` names a
/// stage (`vertex`, `pixel`, `all`) or one state (`0x...`), and it writes nothing when
/// it is not named, so an ordinary run has no new behaviour and no new I/O.
fn dump_stages(key: u64, description: &[u8], read: Reader<'_>, stages: [(&str, &[u8]); 2]) {
    let Ok(wanted) = std::env::var("GDK_DUMP_STAGE") else {
        return;
    };
    let wanted = wanted.trim().to_ascii_lowercase();
    let keyed = format!("0x{key:x}");
    if wanted != "all" && wanted != keyed && !stages.iter().any(|(name, _)| *name == wanted) {
        return;
    }
    let root = std::env::var("VICTORY_DATA_DIR").unwrap_or_else(|_| "/data/local/tmp".to_owned());
    let dir = std::path::Path::new(&root).join("dxil");
    if let Err(error) = std::fs::create_dir_all(&dir) {
        tracing::warn!(error = %error, dir = %dir.display(), "GDK_DUMP_STAGE cannot make its directory");
        return;
    }
    let description_path = dir.join(format!("state-0x{key:x}-description.bin"));
    match std::fs::write(&description_path, description) {
        Ok(()) => tracing::info!(path = %description_path.display(), bytes = description.len(),
                                 "GDK_DUMP_STAGE wrote a description"),
        Err(error) => tracing::warn!(error = %error, path = %description_path.display(),
                                     "GDK_DUMP_STAGE could not write a description"),
    }
    let _ = read;
    for (stage, bytes) in stages {
        if wanted != "all" && wanted != keyed && wanted != stage {
            continue;
        }
        let path = dir.join(format!("state-0x{key:x}-{stage}.bin"));
        match std::fs::write(&path, bytes) {
            Ok(()) => tracing::info!(stage, path = %path.display(), bytes = bytes.len(),
                                     "GDK_DUMP_STAGE wrote a program"),
            Err(error) => tracing::warn!(error = %error, stage, path = %path.display(),
                                         "GDK_DUMP_STAGE could not write a program"),
        }
    }
}

/// The colour a state draws with when its own program is missing: the state's
/// address picks a hue, so two states in one frame never look alike.
fn state_colour(key: u64) -> [f32; 3] {
    let hue = ((key >> 4) % 360) as f32;
    let (saturation, value) = (0.75f32, 0.95f32);
    let sector = hue / 60.0;
    let fraction = sector - sector.floor();
    let (p, q, t) = (
        value * (1.0 - saturation),
        value * (1.0 - saturation * fraction),
        value * (1.0 - saturation * (1.0 - fraction)),
    );
    match sector as u32 % 6 {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    }
}

struct Target {
    image: Image,
    extent: vk::Extent2D,
    layout: vk::ImageLayout,
    format: vk::Format,
}

/// A pipeline built from one of the title's descriptions, and what it keeps
/// alive: the pass, its framebuffers, the descriptor sets, and the memory those
/// sets point at.
struct Built {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    /// The push-constant block this pipeline's layout declares, in bytes: a
    /// console module's block carries the window base at dwords 32..33, so a
    /// draw that never pushes it reads whatever was there.
    push_constants: u32,
    sets: Vec<vk::DescriptorSet>,
    pass: vk::RenderPass,
    framebuffers: HashMap<u64, vk::Framebuffer>,
    buffers: Vec<(vk::Buffer, vk::DeviceMemory)>,
    images: Vec<Image>,
    formats: Vec<vk::Format>,
}

/// How big the console's window is. One binding covers every address a shader
/// reads; 64 KiB is enough for a stripped-down test's vertices and small enough
/// that an address outside it lands on a zero rather than on another object.
const WINDOW_BYTES: u64 = 1 << 16;

/// The console's GPU address window as one storage buffer: what every
/// translated console shader indexes into instead of a device address.
struct Window {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    bytes: u64,
}

/// What a console shader's push constants carry: the 32 user-data dwords, and
/// the tail that places the window in its binding.
#[derive(Clone, Copy)]
pub struct Console {
    /// Dwords 0..31 of the push-constant block, which the console's shader
    /// reads as s0..s31. A title fills these per draw from its root constants.
    pub user_data: [u32; 32],
    /// Dwords 32..33: the byte offset in the window at which console VA 0 lands.
    pub window_offset: u64,
}

impl Default for Console {
    fn default() -> Self {
        Console {
            user_data: [0; 32],
            window_offset: 0,
        }
    }
}

impl Console {
    /// The 144-byte push-constant block: 32 user-data dwords, then the window
    /// base (32..33) and the code base (34..35, which nothing here reads yet).
    fn block(&self) -> [u8; 144] {
        let mut words = [0u32; 36];
        words[..32].copy_from_slice(&self.user_data);
        words[32] = self.window_offset as u32;
        words[33] = (self.window_offset >> 32) as u32;
        let mut bytes = [0u8; 144];
        for (at, word) in words.iter().enumerate() {
            bytes[at * 4..at * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

/// The executor: one command buffer, and what it has made so far.
pub struct Executor {
    queue: vk::Queue,
    family: u32,
    pool: vk::CommandPool,
    command: vk::CommandBuffer,
    fence: vk::Fence,
    targets: HashMap<u64, Target>,
    pipelines: HashMap<u64, Built>,
    /// The target the last run drew into. A close hands over only what was added
    /// to the list since the previous close, so a run that binds no target is
    /// still drawing into the one an earlier run bound: a GPU would keep the
    /// state, and so does this.
    current: Option<(u64, vk::Extent2D)>,
    /// What one display frame's lists borrowed from the title's memory, freed
    /// when the frame is submitted rather than per list.
    held: Vec<(vk::Buffer, vk::DeviceMemory)>,
    /// The targets this frame drew into, transitioned once at submission.
    batched: Vec<(u64, vk::Image)>,
    /// How many draws the open batch has recorded, so a frame that submits an
    /// empty buffer says so instead of looking like a target that stayed black.
    batch_draws: u32,
    /// How many lists the open batch has taken, and how many times `run_into`
    /// was entered at all: a zero from a loop that never ran and a zero from a
    /// loop that ran on empty lists look identical without both.
    batch_lists: u32,
    batch_entries: u32,
    /// How many distinct targets the last submitted frame filled.
    batch_targets: u32,
    /// Whether anything at all was recorded into the open command buffer. An
    /// empty buffer is ended and never submitted: a frame with no work should
    /// not cost a queue submission and a fence wait.
    recorded: bool,
    /// The title's memory this frame has already copied into a buffer, by
    /// `(address, size)`. A frame's lists share their vertex buffers, and one
    /// copy per buffer per frame is the difference between a list costing
    /// microseconds and a list costing a megabyte copy.
    uploaded: HashMap<(u64, u64), vk::Buffer>,
    /// The window every console module's memory binding points at, made the
    /// first time a module asks for one.
    window: Option<Window>,
    /// What the push constants say about the window and the title's user data.
    console: Console,
}

impl Executor {
    /// # Safety
    ///
    /// `queue` must belong to `family`, and the device must be alive.
    pub unsafe fn new(device: &ash::Device, queue: vk::Queue, family: u32) -> Result<Self> {
        let create = vk::CommandPoolCreateInfo::default()
            .queue_family_index(family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let pool = unsafe { device.create_command_pool(&create, None) }
            .context("creating the frame command pool")?;
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let command = unsafe { device.allocate_command_buffers(&allocate) }
            .context("allocating the frame command buffer")?[0];
        let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }
            .context("creating the frame fence")?;
        Ok(Executor {
            queue,
            family,
            pool,
            command,
            fence,
            targets: HashMap::new(),
            pipelines: HashMap::new(),
            current: None,
            held: Vec::new(),
            batched: Vec::new(),
            batch_draws: 0,
            batch_lists: 0,
            batch_entries: 0,
            batch_targets: 0,
            recorded: false,
            uploaded: HashMap::new(),
            window: None,
            console: Console::default(),
        })
    }

    /// Runs one list. The target it filled is `VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL`
    /// when this returns, ready for the host's own pass to sample.
    ///
    /// # Safety
    ///
    /// `resources` and `states` are what the loader reported, every address in
    /// the list is memory this process owns, and the device is alive.
    #[allow(clippy::too_many_arguments)]
    /// Runs one list on its own: a begin, the list, a submit.
    ///
    /// A frame of the title is several hundred lists, and a submit and a fence
    /// wait per list throttles the title to ten lists a second while it records
    /// three hundred. `begin`, `run_into` and `flush` are the same thing without
    /// that throttle: one command buffer for the whole frame, one submission.
    pub unsafe fn run(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        list: &List,
        resources: &HashMap<u64, Resource>,
        states: &HashMap<u64, PipelineState>,
        translate: &Translator<'_>,
        stand_in: StandIn<'_>,
        read: Reader<'_>,
    ) -> Result<Report> {
        unsafe { self.begin(device)? };
        let report = unsafe { self.run_into(device, memory, list, resources, states, translate, stand_in, read)? };
        unsafe { self.flush(device)? };
        Ok(report)
    }

    /// Opens the command buffer one display frame's lists are recorded into.
    pub unsafe fn begin(&mut self, device: &ash::Device) -> Result<()> {
        unsafe { device.reset_command_buffer(self.command, vk::CommandBufferResetFlags::empty()) }
            .context("resetting the frame command buffer")?;
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        unsafe { device.begin_command_buffer(self.command, &begin) }
            .context("beginning the frame's command buffer")?;
        self.batched.clear();
        self.batch_draws = 0;
        self.batch_lists = 0;
        self.batch_entries = 0;
        self.batch_targets = 0;
        self.recorded = false;
        self.uploaded.clear();
        Ok(())
    }

    /// Puts `contents` at the front of the window a console module's memory
    /// binding points at, and says where in it console VA 0 lands.
    ///
    /// The translated modules reach the console's GPU address window through
    /// this one storage buffer, so what a shader reads at VA `v` is
    /// `window[window_offset + v]`. The buffer is made once and filled in
    /// place: a pipeline this host already built holds a descriptor set that
    /// names it, and replacing the buffer under that set would leave every
    /// built pipeline pointing at freed memory.
    ///
    /// # Safety
    ///
    /// The device is alive, and nothing that reads the window is in flight.
    pub unsafe fn set_window(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        contents: &[u8],
        console: Console,
    ) -> Result<()> {
        let (_, bytes) = unsafe { self.ensure_window(device, memory)? };
        let length = (contents.len() as u64).min(bytes);
        let allocated = self.window.as_ref().expect("just made").memory;
        unsafe {
            let mapped = device.map_memory(allocated, 0, length, vk::MemoryMapFlags::empty())?;
            std::ptr::copy_nonoverlapping(contents.as_ptr(), mapped.cast::<u8>(), length as usize);
            device.unmap_memory(allocated);
        }
        self.console = console;
        Ok(())
    }

    /// The window a module's memory binding points at, made once: 64 KiB of
    /// zeros, so a shader that reads an address it has no business reading gets
    /// a zero rather than a fault.
    unsafe fn ensure_window(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
    ) -> Result<(vk::Buffer, u64)> {
        if self.window.is_none() {
            let bytes = WINDOW_BYTES;
            let create = vk::BufferCreateInfo::default()
                .size(bytes)
                .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            let buffer = unsafe { device.create_buffer(&create, None) }
                .context("creating the console window")?;
            let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
            let allocated = unsafe {
                super::image::allocate(
                    device,
                    memory,
                    needs,
                    vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                    "the console window",
                )?
            };
            unsafe { device.bind_buffer_memory(buffer, allocated, 0) }?;
            self.window = Some(Window {
                buffer,
                memory: allocated,
                bytes,
            });
        }
        let window = self.window.as_ref().expect("just made");
        Ok((window.buffer, window.bytes))
    }

    /// Submits everything recorded since `begin`, waits for it, and frees what it
    /// borrowed from the title's memory.
    pub unsafe fn flush(&mut self, device: &ash::Device) -> Result<()> {
        self.batch_targets = self.batched.len() as u32;
        for (resource, image) in std::mem::take(&mut self.batched) {
            unsafe {
                self.transition(
                    device,
                    image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                )
            };
            if let Some(target) = self.targets.get_mut(&resource) {
                target.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
        }
        static FLUSHED: AtomicU64 = AtomicU64::new(0);
        let flushes = FLUSHED.fetch_add(1, Ordering::Relaxed);
        if flushes < 3 || flushes % 60 == 0 {
            tracing::info!(
                entries = self.batch_entries,
                lists = self.batch_lists,
                draws = self.batch_draws,
                targets = self.batched.len(),
                recorded = self.recorded,
                "the frame's batch is submitting"
            );
        }
        unsafe { device.end_command_buffer(self.command) }
            .context("ending the frame's command buffer")?;
        // Nothing was recorded: the buffer is ended so the next `begin` can
        // reset it, and no submission is made. A frame that drew nothing should
        // not cost a round trip through the queue.
        if !self.recorded {
            for (buffer, allocated) in std::mem::take(&mut self.held) {
                unsafe {
                    device.destroy_buffer(buffer, None);
                    device.free_memory(allocated, None);
                }
            }
            self.uploaded.clear();
            return Ok(());
        }
        let commands = [self.command];
        let submit = vk::SubmitInfo::default().command_buffers(&commands);
        unsafe { device.queue_submit(self.queue, &[submit], self.fence) }
            .context("submitting the title's frame")?;
        match unsafe { device.wait_for_fences(&[self.fence], true, 3_000_000_000) } {
            Ok(()) => {}
            Err(vk::Result::TIMEOUT) => return Err(anyhow!("the title's frame did not finish on the GPU within three seconds")),
            Err(error) => return Err(error).context("waiting for the title's frame"),
        }
        unsafe { device.reset_fences(&[self.fence]) }.context("resetting the frame fence")?;
        for (buffer, allocated) in std::mem::take(&mut self.held) {
            unsafe {
                device.destroy_buffer(buffer, None);
                device.free_memory(allocated, None);
            }
        }
        self.uploaded.clear();
        Ok(())
    }

    /// Records one list into the command buffer `begin` opened.
    pub unsafe fn run_into(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        list: &List,
        resources: &HashMap<u64, Resource>,
        states: &HashMap<u64, PipelineState>,
        translate: &Translator<'_>,
        stand_in: StandIn<'_>,
        read: Reader<'_>,
    ) -> Result<Report> {
        self.batch_entries += 1;
        let mut report = Report {
            commands: list.len(),
            ..Report::default()
        };
        if list.is_empty() {
            return Ok(report);
        }

        // Plan first: the attachment is bound once and cleared later, and both
        // have to be known before the pass begins.
        let mut target: Option<(u64, vk::Extent2D)> = self.current;
        let mut clear: Option<[f32; 4]> = None;
        let mut state: Option<u64> = None;
        /// One recorded draw with what was bound when it was recorded. `views_at`
        /// is how far the view list had grown, which is the set that was bound:
        /// the list only ever grows, so a prefix of it is the snapshot.
        struct Pending {
            state: Option<u64>,
            views_at: usize,
            index: Option<(u64, u64, u32)>,
            parameters: [u64; 4],
            indexed: bool,
        }
        let mut draws: Vec<Pending> = Vec::new();
        let mut root_cbv: Option<u64> = None;
        let mut root_srv: Option<u64> = None;
        let mut vertex_views: Vec<(u32, u64, u64, u64)> = Vec::new();
        let mut table: Option<u64> = None;
        let mut index_buffer: Option<(u64, u64, u32)> = None;

        for at in 0..list.len() {
            let slot = list.slots[at];
            let args = list.args[at];
            match slot {
                slot::TARGETS => {
                    // `(NumRenderTargets, pRenderTargetDescriptors,
                    // RTsSingleHandleToDescriptorRange, pDepthStencil)` at index
                    // 1, because index 0 is the command list itself.
                    let count = (args[1] & 0xFFFF).min(8);
                    if args[4] != 0 {
                        report.skipped.push((
                            slot::TARGETS,
                            "a depth attachment is bound; this host draws colour only".into(),
                        ));
                    }
                    for index in 0..count {
                        let Some(handle) = read_u64(read, args[2] + index * 8) else {
                            continue;
                        };
                        let Some(resource) = view_resource(read, handle) else {
                            continue;
                        };
                        let Some(entry) = resources.get(&resource) else {
                            // The two numbers that name the gap: the view the title
                            // bound, and the resource that view's record pointed at.
                            // What the id looks like *as memory*: the loader's own record is
                            // a 56-byte description, then the state, then the address of the
                            // pixels. A texture description parses as dimension 3 with a
                            // width, a height and a format; the falsifying half is a
                            // deliberate garbage address read the same way, which must fail,
                            // and the byte-for-byte compare against a known entry.
                            // The view's own 32 bytes, before any decode: a
                            // D3DDescriptor is {kind, 0, resource, extra, 0, 0}, so a
                            // first dword of 4 says this loader wrote it and +8 is a
                            // resource handle; anything else was written by the title.
                            let mut view_bytes = [0u8; 32];
                            let view_readable = read(handle, &mut view_bytes);
                            let view_dwords: Vec<String> = view_bytes
                                .chunks_exact(4)
                                .map(|at| {
                                    format!("{:08x}", u32::from_le_bytes([at[0], at[1], at[2], at[3]]))
                                })
                                .collect();
                            // The record's own first qword, read as a pointer: if the
                            // title keeps a description there, its first 56 bytes are the
                            // resource description and the host can resolve this bind
                            // without the loader. Held to the same standard as any other
                            // read: a garbage address must fail, and a known description
                            // must not be byte-identical by accident.
                            let described = u64::from_le_bytes([
                                view_bytes[0],
                                view_bytes[1],
                                view_bytes[2],
                                view_bytes[3],
                                view_bytes[4],
                                view_bytes[5],
                                view_bytes[6],
                                view_bytes[7],
                            ]);
                            let mut at_pointer = [0u8; 56];
                            let pointer_readable = read(described, &mut at_pointer);
                            let pointer_dwords: Vec<String> = at_pointer
                                .chunks_exact(4)
                                .map(|at| {
                                    format!("{:08x}", u32::from_le_bytes([at[0], at[1], at[2], at[3]]))
                                })
                                .collect();
                            let pointer_matches = resources
                                .values()
                                .filter(|entry| entry.description == at_pointer)
                                .count();
                            let mut record = [0u8; 72];
                            let readable = read(resource, &mut record);
                            let mut garbage = [0u8; 72];
                            let garbage_readable = read(0xdead_beef_0000, &mut garbage);
                            let dwords: Vec<String> = record
                                .chunks_exact(4)
                                .map(|at| {
                                    format!("{:08x}", u32::from_le_bytes([at[0], at[1], at[2], at[3]]))
                                })
                                .collect();
                            let mut same_as: Vec<String> = Vec::new();
                            for (other, entry) in resources.iter() {
                                if entry.description == record[..56] {
                                    same_as.push(format!("0x{other:x}"));
                                }
                            }
                            let known_handle = resources.keys().next().copied().unwrap_or(0);
                            let mut known_record = [0u8; 72];
                            let known_readable = read(known_handle, &mut known_record);
                            tracing::info!(
                                view = format_args!("0x{handle:x}"),
                                resource = format_args!("0x{resource:x}"),
                                known = resources.len(),
                                view_readable,
                                view_bytes = format_args!("{}", view_dwords.join(" ")),
                                described = format_args!("0x{described:x}"),
                                pointer_readable,
                                pointer_matches,
                                pointer_bytes = format_args!("{}", pointer_dwords.join(" ")),
                                readable,
                                garbage_readable,
                                known_handle = format_args!("0x{known_handle:x}"),
                                known_readable,
                                same_as = format_args!("[{}]", same_as.join(",")),
                                record = format_args!("{}", dwords.join(" ")),
                                "a target the title bound is not in its own table"
                            );
                            report.skipped.push((slot, format!("target 0x{resource:x} unrecorded")));
                            continue;
                        };
                        if entry.is_buffer() || entry.width() == 0 || entry.height() == 0 {
                            report
                                .skipped
                                .push((slot, format!("target 0x{resource:x} is not a texture")));
                            continue;
                        }
                        if count > 1 {
                            report.skipped.push((
                                slot,
                                format!("{count} targets bound; this host draws into the first"),
                            ));
                        }
                        target = Some((
                            resource,
                            vk::Extent2D {
                                width: entry.width() as u32,
                                height: entry.height(),
                            },
                        ));
                        break;
                    }
                }
                slot::CLEAR_TARGET => {
                    // `(View, ColorRGBA, NumRects, pRects)`: the handle is
                    // argument 1 and the colour is the four floats it points at.
                    if let Some(colour) = read_f32x4(read, args[2]) {
                        clear = Some(colour);
                        report.clear_colour = Some(colour);
                    }
                    // A clear names its own view, so a list that never calls
                    // OMSetRenderTargets still says which image it fills: the
                    // console's compute and upload lists are exactly that shape.
                    if target.is_none()
                        && let Some(resource) = view_resource(read, args[1])
                        && let Some(entry) = resources.get(&resource)
                        && !entry.is_buffer()
                        && entry.width() != 0
                        && entry.height() != 0
                    {
                        target = Some((
                            resource,
                            vk::Extent2D {
                                width: entry.width() as u32,
                                height: entry.height(),
                            },
                        ));
                    }
                }
                slot::PIPELINE => state = Some(args[1]),
                slot::DRAW | slot::DRAW_INDEXED => {
                    // Every draw the list records, in the order it recorded them.
                    // A list carries about 660, each with the pipeline state,
                    // vertex views and index buffer that were bound when the
                    // title recorded it, and every one is the title's own
                    // geometry.
                    draws.push(Pending {
                        state,
                        views_at: vertex_views.len(),
                        index: index_buffer,
                        parameters: [args[1], args[2], args[3], args[4]],
                        indexed: slot == slot::DRAW_INDEXED,
                    });
                }
                slot::VERTEX_BUFFERS => {
                    // `IASetVertexBuffers(first, count, views)`, each view a
                    // `(address, size, stride)` triple.
                    let first = (args[1] & 0xFFFF) as u32;
                    let count = ((args[1] >> 16) & 0xFFFF) as u32;
                    for index in 0..count.min(16) {
                        let view = args[3] + index as u64 * 24;
                        let Some(address) = read_u64(read, view) else {
                            break;
                        };
                        let Some(size) = read_u64(read, view + 8) else {
                            break;
                        };
                        let Some(stride) = read_u64(read, view + 16) else {
                            break;
                        };
                        vertex_views.push((first + index, address, size, stride));
                    }
                }
                slot::INDEX_BUFFER => {
                    // `(pView)`, a `D3D12_INDEX_BUFFER_VIEW` of
                    // `(BufferLocation, SizeInBytes, Format)`.
                    let view = args[1];
                    if view != 0
                        && let (Some(address), Some(size), Some(format)) = (
                            read_u64(read, view),
                            read_u64(read, view + 8),
                            read_u64(read, view + 16),
                        )
                    {
                        index_buffer = Some((address, size, format as u32));
                    }
                }
                slot::ROOT_CBV => root_cbv = Some(args[2]),
                slot::ROOT_TABLE => table = Some(args[2]),
                slot::ROOT_SRV => root_srv = Some(args[2]),
                _ => {}
            }
        }

        static STAGE: AtomicU64 = AtomicU64::new(0);
        let stage = |name: &str, detail: u64| {
            let count = STAGE.fetch_add(1, Ordering::Relaxed);
            if count < 16 {
                tracing::info!(step = name, detail = format_args!("0x{detail:x}"), "the title's list is at");
            }
        };
        stage("planned", list.len() as u64);
        let Some((resource, extent)) = target else {
            report
                .skipped
                .push((slot::TARGETS, "no render target this host can bind".into()));
            return Ok(report);
        };
        report.extent = Some(extent);
        self.current = Some((resource, extent));
        stage("target", resource);
        unsafe { self.make_target(device, memory, resource, resources, extent)? };
        stage("target made", resource);
        // Something is about to be recorded into the frame's command buffer, so
        // the frame has work and is worth submitting.
        self.recorded = true;
        let view = self.targets[&resource].image.view;

        // One pipeline per state the list binds, built once and kept: a list
        // binds one or two states across its hundreds of draws, never one per
        // draw, so the table is the cache and the build is the cost of the first
        // frame that names a state.
        let mut wanted: Vec<u64> = Vec::new();
        for pending in &draws {
            if let Some(key) = pending.state
                && !self.pipelines.contains_key(&key)
                && !wanted.contains(&key)
            {
                wanted.push(key);
            }
        }
        for key in wanted {
                match states.get(&key) {
                    None => report
                        .skipped
                        .push((slot::PIPELINE, format!("state 0x{key:x} unrecorded"))),
                    Some(pipeline) => {
                        static BUILT: AtomicU64 = AtomicU64::new(0);
                        if BUILT.fetch_add(1, Ordering::Relaxed) < 8 {
                            tracing::info!(state = format_args!("0x{key:x}"), bytes = pipeline.bytes.len(),
                                "building the title's pipeline state");
                        }
                        match unsafe {
                            self.build(
                                device,
                                memory,
                                key,
                                pipeline,
                                resources,
                                root_cbv,
                                root_srv,
                                table,
                                &vertex_views,
                                translate,
                                stand_in,
                                read,
                            )
                        } {
                            Ok(made) => {
                                static READY: AtomicU64 = AtomicU64::new(0);
                                if READY.fetch_add(1, Ordering::Relaxed) < 8 {
                                    tracing::info!(state = format_args!("0x{key:x}"),
                                        "the title's pipeline state is ready");
                                }
                                self.pipelines.insert(key, made);
                            }
                            Err(error) => {
                                // The pipeline is why the draws do not run, so its
                                // failure is named on its own line: the skip list is
                                // truncated to its first entries and a list with
                                // hundreds of target skips buries this one.
                                static FAILED: AtomicU64 = AtomicU64::new(0);
                                if FAILED.fetch_add(1, Ordering::Relaxed) < 8 {
                                    tracing::warn!(
                                        state = format_args!("0x{key:x}"),
                                        error = format_args!("{error:#}"),
                                        "the title's pipeline state could not be built"
                                    );
                                }
                                report
                                    .skipped
                                    .push((slot::PIPELINE, format!("state 0x{key:x}: {error:#}")));
                            }
                        }
                    }
                }
        }

        // Record into the command buffer `begin` opened.
        stage("recording", draws.len() as u64);

        let colour = match (test_clear(), clear) {
            (Some(forced), Some(_)) => forced,
            (_, clear) => clear.unwrap_or([0.0, 0.0, 0.0, 1.0]),
        };
        if clear.is_some() {
            report.clears += 1;
        }
        unsafe {
            device.cmd_clear_color_image(
                self.command,
                self.targets[&resource].image.image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                &vk::ClearColorValue { float32: colour },
                &[vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1)],
            );
        }

        let area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        };
        // D3D's clip space has y up and a Vulkan attachment has y down, so the
        // flip belongs to the viewport and not to the shaders: the translated
        // modules reproduce the console's clip space exactly, and a negative
        // height (core in Vulkan 1.1) is where that space meets a Vulkan target.
        // The host's own stand-ins are assembled without naga's
        // ADJUST_COORDINATE_SPACE for the same reason: one flip, here.
        let viewport = vk::Viewport {
            x: 0.0,
            y: extent.height as f32,
            width: extent.width as f32,
            height: -(extent.height as f32),
            min_depth: 0.0,
            max_depth: 1.0,
        };
        // The title's own vertex data, copied into buffers this frame owns: a
        // title may rewrite its staging memory the moment a recording call
        // returns, so the copy is what makes a draw repeatable. One upload per
        // distinct buffer, not per draw: hundreds of draws share a few buffers.
        let mut open: Option<vk::RenderPass> = None;
        let mut bound: Option<u64> = None;

        for pending in &draws {
            let Some(key) = pending.state else {
                report.draws_unstated += 1;
                continue;
            };
            let scope = &vertex_views[..pending.views_at];
            for (_, address, size, _) in scope {
                let length = (*size).clamp(1, 64 << 20);
                if !self.uploaded.contains_key(&(*address, length)) {
                    let (buffer, allocated) =
                        unsafe { self.upload(device, memory, *address, length)? };
                    self.held.push((buffer, allocated));
                    self.uploaded.insert((*address, length), buffer);
                }
            }
            let index = pending
                .index
                .map(|(address, size, format)| (address, size.clamp(2, 64 << 20), format));
            if let Some((address, length, _)) = index
                && !self.uploaded.contains_key(&(address, length))
            {
                let (buffer, allocated) = unsafe { self.upload(device, memory, address, length)? };
                self.held.push((buffer, allocated));
                self.uploaded.insert((address, length), buffer);
            }
            if !self.pipelines.contains_key(&key) {
                report.draws_unpiped += 1;
                continue;
            }
            // One framebuffer per (pipeline, target) and kept: a frame's lists
            // revisit the same targets hundreds of times, and a framebuffer that
            // is created and not kept is a framebuffer that is never destroyed.
            // That leak exhausted host memory once the drain started taking a
            // hundred lists a frame instead of one.
            let target_view = vk::Handle::as_raw(view);
            let framebuffer = match self
                .pipelines
                .get(&key)
                .and_then(|built| built.framebuffers.get(&target_view).copied())
            {
                Some(framebuffer) => framebuffer,
                None => {
                    let pass = self.pipelines[&key].pass;
                    let create = vk::FramebufferCreateInfo::default()
                        .render_pass(pass)
                        .attachments(std::slice::from_ref(&view))
                        .width(extent.width)
                        .height(extent.height)
                        .layers(1);
                    let made = unsafe { device.create_framebuffer(&create, None) }
                        .context("framebuffering the title's target")?;
                    if let Some(built) = self.pipelines.get_mut(&key) {
                        built.framebuffers.insert(target_view, made);
                    }
                    made
                }
            };
            let made = &self.pipelines[&key];
            let pass_begin = vk::RenderPassBeginInfo::default()
                .render_pass(made.pass)
                .framebuffer(framebuffer)
                .render_area(area);
            unsafe {
                if open != Some(made.pass) {
                    if open.is_some() {
                        device.cmd_end_render_pass(self.command);
                        bound = None;
                    }
                    device.cmd_begin_render_pass(self.command, &pass_begin, vk::SubpassContents::INLINE);
                    device.cmd_set_viewport(self.command, 0, &[viewport]);
                    device.cmd_set_scissor(self.command, 0, &[area]);
                    open = Some(made.pass);
                }
                if bound != Some(key) {
                    device.cmd_bind_pipeline(self.command, vk::PipelineBindPoint::GRAPHICS, made.pipeline);
                    if !made.sets.is_empty() {
                        device.cmd_bind_descriptor_sets(
                            self.command,
                            vk::PipelineBindPoint::GRAPHICS,
                            made.layout,
                            0,
                            &made.sets,
                            &[],
                        );
                    }
                    // Push constants are per pipeline layout, so a draw under a
                    // different one has to push them again. The console's block
                    // is the only one this host declares today: 32 user-data
                    // dwords and the tail that places the window.
                    if made.push_constants > 0 {
                        let block = self.console.block();
                        let size = (made.push_constants as usize).min(block.len());
                        if std::env::var_os("VICTORY_SHADER_TRACE").is_some() {
                            tracing::info!(
                                declared = made.push_constants,
                                pushed = size,
                                block = %block[..size]
                                    .iter()
                                    .map(|byte| format!("{byte:02x}"))
                                    .collect::<String>(),
                                "the console's push-constant block"
                            );
                        }
                        device.cmd_push_constants(
                            self.command,
                            made.layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            &block[..size],
                        );
                    }
                    bound = Some(key);
                }
                if !scope.is_empty() {
                    let buffers: Vec<vk::Buffer> = scope
                        .iter()
                        .map(|(_, address, size, _)| self.uploaded[&(*address, (*size).clamp(1, 64 << 20))])
                        .collect();
                    let offsets: Vec<u64> = vec![0; buffers.len()];
                    device.cmd_bind_vertex_buffers(self.command, 0, &buffers, &offsets);
                }
            }
            if report.draw_detail.is_none() {
                let first = scope.first().copied();
                let mut head = [0u8; 16];
                let sampled = first
                    .and_then(|(_, address, _, _)| read(address, &mut head).then_some(head))
                    .map(|bytes| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "))
                    .unwrap_or_else(|| "unreadable".into());
                report.draw_detail = Some(format!(
                    "build {} count {} instances {} start {} indexed {} buffers {} pipeline {:?} target {:?} first {} head {}",
                    crate::BUILD_STAMP,
                    pending.parameters[0],
                    pending.parameters[1],
                    pending.parameters[2],
                    pending.indexed,
                    scope.len(),
                    made.formats,
                    self.targets[&resource].format,
                    first.map(|(_, address, size, stride)| format!("0x{address:x} {size} {stride}")).unwrap_or_else(|| "none".into()),
                    sampled
                ));
            }
            unsafe {
                match index {
                    Some((address, length, format)) => {
                        let buffer = self.uploaded[&(address, length)];
                        let kind = if format == 42 {
                            vk::IndexType::UINT32
                        } else {
                            vk::IndexType::UINT16
                        };
                        device.cmd_bind_index_buffer(self.command, buffer, 0, kind);
                        device.cmd_draw_indexed(
                            self.command,
                            pending.parameters[0] as u32,
                            pending.parameters[1].max(1) as u32,
                            pending.parameters[2] as u32,
                            pending.parameters[3] as i32,
                            0,
                        );
                    }
                    None => {
                        device.cmd_draw(
                            self.command,
                            pending.parameters[0] as u32,
                            pending.parameters[1].max(1) as u32,
                            pending.parameters[2] as u32,
                            0,
                        );
                    }
                }
            }
            report.draws += 1;
        }
        unsafe {
            if open.is_some() {
                device.cmd_end_render_pass(self.command);
            }
        }

        // The layout transition belongs to the submission, not to the list: the
        // frame's lists share one command buffer and one queue submission, and a
        // target several lists filled is transitioned once.
        if !self.batched.iter().any(|(other, _)| *other == resource) {
            self.batched
                .push((resource, self.targets[&resource].image.image));
        }

        report.target = Some(view);
        self.batch_draws += report.draws;
        self.batch_lists += 1;
        Ok(report)
    }

    /// What the last submitted frame took and did, for the frame's own log.
    pub fn last_batch(&self) -> (u32, u32, u32, u32) {
        (
            self.batch_entries,
            self.batch_lists,
            self.batch_draws,
            self.batch_targets,
        )
    }

    /// What the target the last run drew into actually holds.
    ///
    /// The window was black for three nights while this log said the draws ran,
    /// and a screenshot cannot tell "the draws produced nothing" from "the
    /// window shows another image". This copies the target back and answers it
    /// in one line: the resource, how many pixels are not black, the colour that
    /// dominates, and a 16x16 downsample a person can read.
    pub unsafe fn target_summary(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
    ) -> Result<Option<Summary>> {
        let Some((resource, extent)) = self.current else {
            return Ok(None);
        };
        let Some(target) = self.targets.get(&resource) else {
            return Ok(None);
        };
        let image = target.image.image;
        let from = target.layout;
        let bytes = extent.width as u64 * extent.height as u64 * 4;
        let create = vk::BufferCreateInfo::default()
            .size(bytes)
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { device.create_buffer(&create, None) }
            .context("creating the readback buffer")?;
        let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
        let index = memory
            .memory_types
            .iter()
            .enumerate()
            .find(|(index, kind)| {
                needs.memory_type_bits & (1 << index) != 0
                    && kind
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT)
            })
            .map(|(index, _)| index as u32)
            .context("no host-visible memory for the readback")?;
        let allocate = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(index);
        let owned = unsafe { device.allocate_memory(&allocate, None) }
            .context("allocating the readback memory")?;
        unsafe { device.bind_buffer_memory(buffer, owned, 0) }
            .context("binding the readback memory")?;
        let result = (|| -> Result<Summary> {
            let reset = unsafe { device.reset_command_buffer(self.command, vk::CommandBufferResetFlags::empty()) };
            reset.context("resetting the readback command buffer")?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            unsafe { device.begin_command_buffer(self.command, &begin) }
                .context("beginning the readback")?;
            let to_source = vk::ImageMemoryBarrier::default()
                .old_layout(from)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .image(image)
                .subresource_range(vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1))
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ);
            unsafe {
                device.cmd_pipeline_barrier(
                    self.command,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_source],
                )
            };
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1))
                .image_extent(vk::Extent3D {
                    width: extent.width,
                    height: extent.height,
                    depth: 1,
                });
            unsafe {
                device.cmd_copy_image_to_buffer(
                    self.command,
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    buffer,
                    &[region],
                )
            };
            let back = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(image)
                .subresource_range(vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1))
                .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            unsafe {
                device.cmd_pipeline_barrier(
                    self.command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[back],
                )
            };
            unsafe { device.end_command_buffer(self.command) }
                .context("ending the readback")?;
            let commands = [self.command];
            let submit = vk::SubmitInfo::default().command_buffers(&commands);
            unsafe { device.queue_submit(self.queue, &[submit], self.fence) }
                .context("submitting the readback")?;
            unsafe { device.wait_for_fences(&[self.fence], true, 3_000_000_000) }
                .context("waiting for the readback")?;
            let pointer = unsafe { device.map_memory(owned, 0, bytes, vk::MemoryMapFlags::empty()) }
                .context("mapping the readback")?;
            let pixels = unsafe { std::slice::from_raw_parts(pointer as *const u8, bytes as usize) };
            let mut summary = Summary {
                resource,
                width: extent.width,
                height: extent.height,
                total: extent.width as u64 * extent.height as u64,
                black: 0,
                alpha_written: 0,
                dominant: [0u8; 3],
                sample: String::new(),
                pixels: pixels.to_vec(),
            };
            let mut counts: HashMap<[u8; 3], u64> = HashMap::new();
            for pixel in pixels.chunks_exact(4) {
                let colour = [pixel[0], pixel[1], pixel[2]];
                if pixel[3] != 0 {
                    summary.alpha_written += 1;
                }
                if colour == [0, 0, 0] {
                    summary.black += 1;
                } else {
                    *counts.entry(colour).or_default() += 1;
                }
            }
            if let Some((colour, _)) = counts.iter().max_by_key(|(_, count)| *count) {
                summary.dominant = *colour;
            }
            for row in 0..16u32 {
                for column in 0..16u32 {
                    let x = extent.width * column / 16 + extent.width / 32;
                    let y = extent.height * row / 16 + extent.height / 32;
                    let at = ((y as usize * extent.width as usize) + x as usize) * 4;
                    let pixel = &pixels[at..at + 4];
                    summary.sample.push_str(&format!("{:02x}{:02x}{:02x} ", pixel[0], pixel[1], pixel[2]));
                }
            }
            unsafe { device.unmap_memory(owned) };
            Ok(summary)
        })();
        unsafe { device.destroy_buffer(buffer, None) };
        unsafe { device.free_memory(owned, None) };
        result.map(Some)
    }

    /// The image a resource was made into, when this executor made one.
    pub fn image_for(&self, resource: u64) -> Option<vk::ImageView> {
        self.targets.get(&resource).map(|target| target.image.view)
    }

    /// The layout a target was left in. A shader that samples a target this
    /// executor drew into needs it to be SHADER_READ_ONLY_OPTIMAL, and a
    /// descriptor that declares that layout while the image is in another one is
    /// a sample the driver is free to answer with zero.
    pub fn layout_for(&self, resource: u64) -> Option<vk::ImageLayout> {
        self.targets.get(&resource).map(|target| target.layout)
    }

    /// The sampler the image behind this view was made with, when this host
    /// made the image: a view is sampled by the sampler that came with it, so
    /// a picture never mixes one creation's view with another's sampler.
    pub fn sampler_for(&self, view: vk::ImageView) -> Option<vk::Sampler> {
        self.targets
            .values()
            .find(|target| target.image.view == view)
            .map(|target| target.image.sampler)
    }

    unsafe fn make_target(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        resource: u64,
        resources: &HashMap<u64, Resource>,
        extent: vk::Extent2D,
    ) -> Result<()> {
        if self.targets.contains_key(&resource) {
            return Ok(());
        }
        let entry = resources
            .get(&resource)
            .ok_or_else(|| anyhow!("resource 0x{resource:x} is not recorded"))?;
        let format = format_of(entry.format())
            .ok_or_else(|| anyhow!("format {} has no Vulkan equivalent here", entry.format()))?;
        let image = unsafe {
            Image::target(device, memory, format, extent, vk::SampleCountFlags::TYPE_1)
                .with_context(|| format!("making a target for 0x{resource:x}"))?
        };
        // A new image is in no layout at all; the first use transitions from
        // UNDEFINED, and the clear that follows does not care what was there.
        self.targets.insert(
            resource,
            Target {
                image,
                extent,
                layout: vk::ImageLayout::UNDEFINED,
                format,
            },
        );
        Ok(())
    }

    unsafe fn transition(
        &self,
        device: &ash::Device,
        image: vk::Image,
        from: vk::ImageLayout,
        to: vk::ImageLayout,
    ) {
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                    | vk::AccessFlags::COLOR_ATTACHMENT_READ
                    | vk::AccessFlags::SHADER_READ,
            )
            .image(image)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            );
        unsafe {
            device.cmd_pipeline_barrier(
                self.command,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }

    /// A pipeline, its pass, and its descriptor sets, from one of the title's
    /// descriptions.
    #[allow(clippy::too_many_arguments)]
    unsafe fn build(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        key: u64,
        pipeline: &PipelineState,
        resources: &HashMap<u64, Resource>,
        root_cbv: Option<u64>,
        root_srv: Option<u64>,
        table: Option<u64>,
        vertex_views: &[(u32, u64, u64, u64)],
        translate: &Translator<'_>,
        stand_in: StandIn<'_>,
        read: Reader<'_>,
    ) -> Result<Built> {
        let description = &pipeline.bytes[..];
        // The title creates its pipeline states in two forms that are not
        // distinguishable by size: `CreatePipelineState` takes the 0x248-byte
        // graphics description, and the device extension takes a `{size, pointer}`
        // stream of subobjects that can be exactly that long. Reading one as the
        // other does not fail at the read: it feeds nonsense to the shader
        // translator and the render thread never comes back. The loader knows
        // which call a state came from and now says so; the length below is only
        // the fallback for a loader that did not.
        if description.len() == 0x248 {
            static WHOLE: AtomicU64 = AtomicU64::new(0);
            if WHOLE.fetch_add(1, Ordering::Relaxed) < 1 {
                let hex: String = description.iter().map(|byte| format!("{byte:02x}")).collect();
                tracing::info!(hex = %hex, "a graphics description, byte for byte");
            }
        }
        static RAW: AtomicU64 = AtomicU64::new(0);
        if RAW.fetch_add(1, Ordering::Relaxed) < 8 {
            let head: String = description
                .iter()
                .take(24)
                .map(|byte| format!("{byte:02x}"))
                .collect();
            tracing::info!(bytes = description.len(), head = %head, "the state, raw");
        }
        let converted;
        let form = shape(description.len(), pipeline.kind);
        let streamed = form == Shape::Stream;
        let sniffed = if description.len() == 0x248 {
            Some(sniff(description, read))
        } else {
            None
        };
        // The sniff is a check on the loader's kind, never a replacement for it.
        // A stream whose bytes name containers at 0x08/0x18, or a description that
        // names none, is a disagreement worth one loud line - and the kind still
        // decides, so the log says which signal won.
        if let Some(sniffed) = sniffed {
            let agrees = matches!(
                (form, sniffed),
                (Shape::Description, Sniff::Containers)
                    | (Shape::Stream, Sniff::Half)
                    | (Shape::Stream, Sniff::Unnamed)
            );
            if !agrees {
                static DISAGREED: AtomicU64 = AtomicU64::new(0);
                if DISAGREED.fetch_add(1, Ordering::Relaxed) < 8 {
                    tracing::warn!(
                        key = format_args!("0x{key:x}"),
                        bytes = description.len(),
                        kind = ?pipeline.kind,
                        sniff = ?sniffed,
                        walked = streamed,
                        "the loader's kind and the bytes disagree: the kind wins, the sniff is only a check"
                    );
                }
                // What the flag leaves open: a description read canonically whose
                // pairs name no container is either a layout this host has wrong or
                // a title that stores something else in those slots. Dump the blob
                // whole beside the heads it names, twice at most, so the answer
                // comes from the bytes rather than from another guess.
                static WHOLE: AtomicU64 = AtomicU64::new(0);
                if WHOLE.fetch_add(1, Ordering::Relaxed) < 2 {
                    for (index, part) in description.chunks(73).enumerate() {
                        tracing::warn!(
                            key = format_args!("0x{key:x}"),
                            at = format_args!("0x{:x}", index * 73),
                            hex = %part.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                            "the state that names no program, byte for byte"
                        );
                    }
                    let quad = |at: usize| {
                        u64::from_le_bytes(description[at..at + 8].try_into().expect("eight bytes"))
                    };
                    for (stage, at, len) in [
                        ("vertex", quad(0x08), quad(0x10)),
                        ("pixel", quad(0x18), quad(0x20)),
                    ] {
                        let mut head = [0u8; 64];
                        let read_ok = read(at, &mut head);
                        tracing::warn!(
                            key = format_args!("0x{key:x}"),
                            stage,
                            at = format_args!("0x{at:x}"),
                            len,
                            read_ok,
                            head = %head.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                            "the bytes the state's program slot names"
                        );
                    }
                }
            }
        }
        let description = if streamed {
            converted = unsafe { stream_description(description, read)? };
            &converted[..]
        } else {
            description
        };
        static DUMPED: AtomicU64 = AtomicU64::new(0);
        if DUMPED.fetch_add(1, Ordering::Relaxed) < 1 {
            let hex: String = description.iter().map(|byte| format!("{byte:02x}")).collect();
            tracing::info!(bytes = description.len(), hex = %hex, "the graphics description, byte for byte");
        }
        static SHAPES: AtomicU64 = AtomicU64::new(0);
        if SHAPES.fetch_add(1, Ordering::Relaxed) < 8 {
            let head: String = description
                .iter()
                .take(24)
                .map(|byte| format!("{byte:02x}"))
                .collect();
            tracing::info!(
                bytes = description.len(),
                head = %head,
                "the state description this host will parse"
            );
        }
        let state = Description { bytes: description };
        let (vertex_at, vertex_len) = state.vertex();
        let (pixel_at, pixel_len) = state.pixel();
        static HEADERS: AtomicU64 = AtomicU64::new(0);
        if HEADERS.fetch_add(1, Ordering::Relaxed) < 4 {
            // The offsets below are the ones this host assumes. The description's own
            // first words are printed beside them, because a layout read through the
            // wrong walk does not fail: it feeds a plausible pointer and a plausible
            // length to the translator, and the thing to check is whether the header
            // this state carries is the one the walk was written for.
            tracing::info!(
                key = format_args!("0x{key:x}"),
                bytes = description.len(),
                streamed,
                word0 = format_args!("0x{:08x}", state.word(0)),
                word4 = format_args!("0x{:08x}", state.word(4)),
                root = format_args!("0x{:x}", state.quad(0)),
                vertex = format_args!("0x{vertex_at:x}+{vertex_len}"),
                pixel = format_args!("0x{pixel_at:x}+{pixel_len}"),
                "the description's own header, beside the offsets this host reads"
            );
            // The sniff is never allowed to pass in silence: which branch a
            // description took, and the words that decided it, are in the log before
            // anything is translated - so a wrong rule shows up as a line to read,
            // not as a night of disassembly. A stream was already compared with the
            // kind above, and its bytes are not a description to narrate.
            if !streamed {
                match sniffed {
                    Some(Sniff::Containers) => tracing::info!(
                        key = format_args!("0x{key:x}"),
                        "a 584-byte description names DXBC at 0x08 and 0x18: the canonical walk is what it wants"
                    ),
                    Some(Sniff::Half) => tracing::warn!(
                        key = format_args!("0x{key:x}"),
                        vertex = format_args!("0x{vertex_at:x}+{vertex_len}"),
                        pixel = format_args!("0x{pixel_at:x}+{pixel_len}"),
                        "a 584-byte description names DXBC at only one of 0x08 and 0x18: one pair is not a program"
                    ),
                    Some(Sniff::Unnamed) => {
                        tracing::warn!(
                        key = format_args!("0x{key:x}"),
                        word0 = format_args!("0x{:08x}", state.word(0)),
                        vertex = format_args!("0x{vertex_at:x}+{vertex_len}"),
                        pixel = format_args!("0x{pixel_at:x}+{pixel_len}"),
                        "a 584-byte description names no DXBC at 0x08 or 0x18, and its first word is not a subobject tag: this host cannot walk it, and the shader stop is here rather than in the translator"
                    );
                        dump_record_shape(key, &state);
                    }
                    None => {}
                }
            }
        }
        if vertex_len == 0 || pixel_len == 0 {
            bail!("the state names no vertex or pixel program");
        }
        let elements = state.elements();
        let mut bindings: Vec<vk::VertexInputBindingDescription> = Vec::new();
        let mut attributes: Vec<vk::VertexInputAttributeDescription> = Vec::new();
        for (slot, _, _, stride) in vertex_views {
            if !bindings.iter().any(|binding| binding.binding == *slot) {
                bindings.push(
                    vk::VertexInputBindingDescription::default()
                        .binding(*slot)
                        .stride(*stride as u32)
                        .input_rate(vk::VertexInputRate::VERTEX),
                );
            }
        }
        for (index, (format, slot, offset, _)) in elements.iter().enumerate() {
            let Some(vk_format) = format_of(*format) else {
                bail!("input element {index} of its vertex stage has format {format}, which has no Vulkan form here");
            };
            if !bindings.iter().any(|binding| binding.binding == *slot) {
                bail!("its vertex stage reads slot {slot}, and the list bound no buffer there");
            }
            attributes.push(
                vk::VertexInputAttributeDescription::default()
                    .location(index as u32)
                    .binding(*slot)
                    .format(vk_format)
                    .offset(*offset),
            );
        }
        let input = (!attributes.is_empty()).then_some(pipeline::VertexInput {
            bindings: &bindings,
            attributes: &attributes,
        });
        static HEADED: AtomicU64 = AtomicU64::new(0);
        if HEADED.fetch_add(1, Ordering::Relaxed) < 1 {
            for (name, at, len) in [("vertex", vertex_at, vertex_len), ("pixel", pixel_at, pixel_len)] {
                let mut head = [0u8; 32];
                let read_ok = read(at, &mut head);
                tracing::info!(
                    stage = name,
                    at = format_args!("0x{at:x}"),
                    len,
                    read_ok,
                    head = %head.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "),
                    "the program the state names"
                );
                let mut whole = vec![0u8; (len as usize).min(4096)];
                if read(at, &mut whole) && whole.len() >= 32 {
                    let count = u32::from_le_bytes(whole[28..32].try_into().expect("four bytes")) as usize;
                    let mut chunks = String::new();
                    for index in 0..count.min(32) {
                        let entry = 32 + index * 4;
                        if entry + 4 > whole.len() {
                            break;
                        }
                        let offset = u32::from_le_bytes(
                            whole[entry..entry + 4].try_into().expect("four bytes"),
                        ) as usize;
                        if offset + 8 > whole.len() {
                            break;
                        }
                        let fourcc = String::from_utf8_lossy(&whole[offset..offset + 4]).to_string();
                        let size = u32::from_le_bytes(
                            whole[offset + 4..offset + 8].try_into().expect("four bytes"),
                        );
                        if !chunks.is_empty() {
                            chunks.push(' ');
                        }
                        chunks.push_str(&format!("{fourcc}@{offset}+{size}"));
                    }
                    tracing::info!(stage = name, chunks = %chunks, "the program's container");
                    for (index, part) in whole.chunks(256).enumerate() {
                        tracing::info!(
                            stage = name,
                            part = index,
                            hex = %part.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(""),
                            "the program's bytes"
                        );
                    }
                }
            }
        }
        static PROGRAM_HEADS: AtomicU64 = AtomicU64::new(0);
        let mut probe = [0u8; 4];
        let container = read(vertex_at, &mut probe) && probe == *b"DXBC";
        if !container && PROGRAM_HEADS.fetch_add(1, Ordering::Relaxed) < 1 {
            for (name, at, len) in [("vertex", vertex_at, vertex_len), ("pixel", pixel_at, pixel_len)] {
                let mut head = [0u8; 32];
                let read_ok = read(at, &mut head);
                tracing::info!(
                    stage = name,
                    len,
                    read_ok,
                    head = %head.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(""),
                    "the program the description names"
                );
            }
        }
        let vertex = unsafe { guest(vertex_at, vertex_len) }?;
        let pixel = unsafe { guest(pixel_at, pixel_len) }?;
        dump_stages(key, description, read, [("vertex", vertex), ("pixel", pixel)]);
        // The title's containers are stripped of their code, so a state that binds
        // one is drawn with a stand-in this host assembles: flat colour per state,
        // fullscreen triangle, announced in the log with the state and its colour.
        let colour = state_colour(key);
        let standing = |vertex: bool| -> Result<(Vec<u32>, String)> {
            static STOOD: AtomicU64 = AtomicU64::new(0);
            if STOOD.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    stage = if vertex { "vertex" } else { "pixel" },
                    colour = format_args!(
                        "#{:02x}{:02x}{:02x}",
                        (colour[0] * 255.0) as u8,
                        (colour[1] * 255.0) as u8,
                        (colour[2] * 255.0) as u8
                    ),
                    "this state's own program cannot be translated; drawing its stand-in"
                );
            }
            stand_in(vertex, colour)
        };
        let (vertex_words, vertex_entry) = match translate(vertex) {
            Ok(pair) => pair,
            Err(_) if stripped(vertex) => standing(true)?,
            Err(error) => return Err(error).context("translating the vertex stage"),
        };
        let (pixel_words, pixel_entry) = match translate(pixel) {
            Ok(pair) => pair,
            Err(_) if stripped(pixel) => standing(false)?,
            Err(error) => return Err(error).context("translating the pixel stage"),
        };

        let vertex_stage =
            unsafe { Stage::new(device, &vertex_words, CString::new(vertex_entry)?) }?;
        let pixel_stage = unsafe { Stage::new(device, &pixel_words, CString::new(pixel_entry)?) }?;

        let reflections = [
            super::reflect::module(&vertex_words).unwrap_or_default(),
            super::reflect::module(&pixel_words).unwrap_or_default(),
        ];
        let borrowed: Vec<&super::reflect::Module> = reflections.iter().collect();
        let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
        let layouts = unsafe { descriptor::layouts(device, &borrowed, stages) }?;

        // The title's own fixed state, from the numbers its description holds.
        // One attachment, because the framebuffer this host builds for the list
        // has the one target it bound: a state that names four colour targets
        // gets a pass of one, and the log says so. A pass with as many
        // attachments as the state names is the next step for the G-buffer
        // lists, and it is not this one.
        let formats: Vec<vk::Format> = (0..state.targets().min(1))
            .filter_map(|index| format_of(state.target_format(index)))
            .collect();
        if formats.is_empty() {
            bail!("its targets are not a format this host can make");
        }
        if state.targets() > 1 {
            // Recorded once per list shape by the caller's `skipped` list.
            let _ = state.targets();
        }
        let mut pipeline_state = State::screen(formats[0]);
        pipeline_state.targets = formats.iter().map(|format| Output::opaque(*format)).collect();
        pipeline_state.topology = pipeline::topology(state.topology())
            .unwrap_or(vk::PrimitiveTopology::TRIANGLE_LIST);
        if let Some(blend) = state.blend(0) {
            pipeline_state.targets[0].blend = pipeline::Blend::d3d12(blend).unwrap_or(Output::opaque(formats[0]).blend);
            pipeline_state.targets[0].blend.enable = blend.enable;
        }
        pipeline_state.raster = pipeline::Raster::d3d12(state.raster()).unwrap_or(pipeline_state.raster);
        // The pass this host builds has a colour attachment and no depth one, so
        // a state that enables the depth test cannot run: Vulkan refuses the
        // pipeline, the build fails, and the draw never happens at all. The test
        // is turned off here and the state that asked for it is named, so the
        // frame draws with the title's own geometry and colour while the depth
        // image is still missing.
        let asked = pipeline::Depth::d3d12(state.depth()).unwrap_or(pipeline_state.depth);
        if asked.test || asked.write {
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 4 {
                tracing::info!(
                    test = asked.test,
                    write = asked.write,
                    "the title's state depth-tests and this host has no depth image: the test is off"
                );
            }
            pipeline_state.depth = pipeline::Depth::OFF;
        } else {
            pipeline_state.depth = asked;
        }

        let attachments: Vec<vk::AttachmentDescription> = formats
            .iter()
            .map(|format| {
                vk::AttachmentDescription::default()
                    .format(*format)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
                    .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
                    .initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            })
            .collect();
        let references: Vec<vk::AttachmentReference> = (0..attachments.len())
            .map(|index| {
                vk::AttachmentReference::default()
                    .attachment(index as u32)
                    .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            })
            .collect();
        let subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&references);
        let pass_create = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(std::slice::from_ref(&subpass));
        let pass = unsafe { device.create_render_pass(&pass_create, None) }
            .context("creating the title's pass")?;

        let target = Pass::pass(pass, layouts.pipeline);
        let created = unsafe {
            pipeline::create(
                device,
                &Graphics {
                    target: &target,
                    state: &pipeline_state,
                    vertex: &vertex_stage,
                    fragment: &pixel_stage,
                    input,
                },
            )
        };
        unsafe {
            vertex_stage.destroy(device);
            pixel_stage.destroy(device);
        }
        let pipeline = match created {
            Ok(pipeline) => pipeline,
            Err(error) => {
                unsafe { device.destroy_render_pass(pass, None) };
                return Err(error).context("creating the title's pipeline");
            }
        };

        // Descriptors: one slot per binding the modules declare, filled from the
        // root views the list bound. The mapping is positional and said so: the
        // first root CBV goes in the first uniform slot and the first root SRV in
        // the first sampled slot.
        let pool = unsafe { descriptor::pool(device, &layouts) }?;
        let set_layouts = layouts.handles();
        let allocate = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&set_layouts);
        let sets = unsafe { device.allocate_descriptor_sets(&allocate) }
            .context("allocating the title's descriptor sets")?;

        let mut buffers: Vec<(vk::Buffer, vk::DeviceMemory)> = Vec::new();
        let mut images: Vec<Image> = Vec::new();
        let mut buffer_infos: Vec<vk::DescriptorBufferInfo> = Vec::new();
        let mut image_infos: Vec<vk::DescriptorImageInfo> = Vec::new();
        let mut kinds: Vec<(usize, u32, vk::DescriptorType)> = Vec::new();
        for (index, set) in sets.iter().enumerate() {
            let _ = set;
            for binding in layouts.set(index) {
                match binding.kind {
                    super::reflect::Kind::UniformBuffer => {
                        let Some(address) = root_cbv else { continue };
                        // A root constant buffer is a GPU virtual address, and
                        // this host only copies what it can name: a resource the
                        // loader recorded and this process owns. A size guessed
                        // here would read past the title's own buffer.
                        let Some(entry) = containing(resources, address) else {
                            bail!(
                                "the root constant buffer at 0x{address:x} is not inside a resource this host recorded"
                            );
                        };
                        let offset = address - entry.address;
                        let size = entry.bytes.saturating_sub(offset).clamp(16, 0x10000);
                        let (buffer, allocated) =
                            unsafe { self.uniform(device, memory, address, size)? };
                        buffer_infos.push(
                            vk::DescriptorBufferInfo::default()
                                .buffer(buffer)
                                .offset(0)
                                .range(size),
                        );
                        kinds.push((index, binding.binding, vk::DescriptorType::UNIFORM_BUFFER));
                        buffers.push((buffer, allocated));
                    }
                    super::reflect::Kind::StorageBuffer => {
                        // A console module's memory binding: the window, and
                        // nothing per draw. This is the one place a shader's
                        // addresses come from, so a host that binds it here has
                        // the whole memory model for the title's own code.
                        let (buffer, bytes) = unsafe { self.ensure_window(device, memory)? };
                        buffer_infos.push(
                            vk::DescriptorBufferInfo::default()
                                .buffer(buffer)
                                .offset(0)
                                .range(bytes),
                        );
                        kinds.push((index, binding.binding, vk::DescriptorType::STORAGE_BUFFER));
                    }
                    super::reflect::Kind::CombinedImageSampler | super::reflect::Kind::SampledImage => {
                        // A root SRV names a resource by address; a root
                        // descriptor table names its first descriptor, which
                        // names the resource. Both are the same resource at the
                        // point a shader samples it, and the table's first entry
                        // is the only one this host can identify without the
                        // root signature's own layout.
                        let entry = match (root_srv, table) {
                            (Some(address), _) => containing(resources, address),
                            (None, Some(handle)) => read_u64(read, handle.wrapping_add(8))
                                .and_then(|resource| resources.get(&resource)),
                            _ => None,
                        };
                        let Some(entry) = entry else {
                            continue;
                        };
                        if entry.is_buffer() {
                            continue;
                        }
                        let made = unsafe { self.texture(device, memory, entry)? };
                        image_infos.push(
                            vk::DescriptorImageInfo::default()
                                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                                .image_view(made.view)
                                .sampler(made.sampler),
                        );
                        kinds.push((index, binding.binding, binding.kind.descriptor_type()));
                        images.push(made);
                    }
                    _ => {}
                }
            }
        }
        {
            let mut writes = Vec::new();
            let mut buffer_at = 0;
            let mut image_at = 0;
            for (set, binding, kind) in &kinds {
                if *kind == vk::DescriptorType::UNIFORM_BUFFER
                    || *kind == vk::DescriptorType::STORAGE_BUFFER
                {
                    writes.push(
                        vk::WriteDescriptorSet::default()
                            .dst_set(sets[*set])
                            .dst_binding(*binding)
                            .descriptor_type(*kind)
                            .buffer_info(std::slice::from_ref(&buffer_infos[buffer_at])),
                    );
                    buffer_at += 1;
                } else {
                    writes.push(
                        vk::WriteDescriptorSet::default()
                            .dst_set(sets[*set])
                            .dst_binding(*binding)
                            .descriptor_type(*kind)
                            .image_info(std::slice::from_ref(&image_infos[image_at])),
                    );
                    image_at += 1;
                }
            }
            if !writes.is_empty() {
                unsafe { device.update_descriptor_sets(&writes, &[]) };
            }
        }

        Ok(Built {
            pipeline,
            layout: layouts.pipeline,
            push_constants: layouts.push_constants,
            sets,
            pass,
            framebuffers: HashMap::new(),
            buffers,
            images,
            formats,
        })
    }

    /// A buffer this frame owns, filled from `address`.
    unsafe fn upload(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        address: u64,
        size: u64,
    ) -> Result<(vk::Buffer, vk::DeviceMemory)> {
        if address == 0 {
            bail!("a vertex buffer at address zero");
        }
        let create = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::VERTEX_BUFFER)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { device.create_buffer(&create, None) }.context("a vertex buffer")?;
        let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
        let allocated = unsafe {
            super::image::allocate(
                device,
                memory,
                needs,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                "a vertex buffer",
            )?
        };
        unsafe { device.bind_buffer_memory(buffer, allocated, 0) }?;
        let mapped = unsafe { device.map_memory(allocated, 0, size, vk::MemoryMapFlags::empty()) }?;
        unsafe {
            std::ptr::copy_nonoverlapping(address as *const u8, mapped.cast::<u8>(), size as usize);
            device.unmap_memory(allocated);
        }
        Ok((buffer, allocated))
    }

    unsafe fn uniform(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        address: u64,
        size: u64,
    ) -> Result<(vk::Buffer, vk::DeviceMemory)> {
        let create = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::UNIFORM_BUFFER)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { device.create_buffer(&create, None) }.context("a constant buffer")?;
        let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
        let allocated = unsafe {
            super::image::allocate(
                device,
                memory,
                needs,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                "a constant buffer",
            )?
        };
        unsafe { device.bind_buffer_memory(buffer, allocated, 0) }?;
        let mapped = unsafe { device.map_memory(allocated, 0, size, vk::MemoryMapFlags::empty()) }?;
        unsafe {
            std::ptr::copy_nonoverlapping(address as *const u8, mapped.cast::<u8>(), size as usize);
            device.unmap_memory(allocated);
        }
        Ok((buffer, allocated))
    }

    /// A texture from the title's own texels, which have to be RGBA8 for now.
    unsafe fn texture(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        entry: &Resource,
    ) -> Result<Image> {
        if entry.format() != 28 && entry.format() != 87 {
            bail!(
                "a texture of format {} is not RGBA8, and no decoder for it is wired yet",
                entry.format()
            );
        }
        let width = entry.width() as u32;
        let height = entry.height();
        if width == 0 || height == 0 {
            bail!("a texture of {}x{} has no texels", width, height);
        }
        let bytes = width as usize * height as usize * 4;
        let pixels = unsafe { std::slice::from_raw_parts(entry.address as *const u8, bytes) };
        let copy = unsafe { super::image::Copy::new(device, self.family)? };
        let image =
            unsafe { Image::upload(device, memory, &copy, self.queue, pixels, width, height)? };
        Ok(image)
    }
}
/// The subobject table: tag, name, payload size, and whether the payload follows
/// its tag at eight bytes or at four. A payload that carries a pointer or a
/// bytecode pair is eight-aligned; everything else follows at four.
const SUBOBJECTS: [(u32, &str, usize, bool); 22] = [
    (0, "root signature", 8, true),
    (1, "vertex shader", 16, true),
    (2, "pixel shader", 16, true),
    (3, "domain shader", 16, true),
    (4, "hull shader", 16, true),
    (5, "geometry shader", 16, true),
    (6, "compute shader", 16, true),
    (7, "stream output", 16, true),
    (8, "blend", 0x148, false),
    (9, "sample mask", 4, false),
    (10, "rasterizer", 0x2C, false),
    (11, "depth stencil", 0x34, false),
    (12, "input layout", 16, true),
    (13, "index strip cut", 4, false),
    (14, "primitive topology", 4, false),
    (15, "render target formats", 36, false),
    (16, "depth stencil format", 4, false),
    (17, "sample description", 8, false),
    (18, "node mask", 4, false),
    (19, "cached state", 16, true),
    (20, "flags", 4, false),
    (21, "depth stencil 1", 0x38, false),
];

fn subobject(tag: u32) -> Option<&'static (u32, &'static str, usize, bool)> {
    SUBOBJECTS.iter().find(|entry| entry.0 == tag)
}

/// Every subobject boundary a stream could have: the tag at `at`, its payload at
/// `at + 8` or `at + 4`, and the next subobject eight bytes further on.
fn step(stream: &[u8], at: usize) -> Option<(u32, usize, usize)> {
    if at + 4 > stream.len() {
        return None;
    }
    let tag = u32::from_le_bytes(stream[at..at + 4].try_into().ok()?);
    let (_, _, size, aligned8) = *subobject(tag)?;
    let payload = at + if aligned8 { 8 } else { 4 };
    if payload + size > stream.len() {
        return None;
    }
    Some((tag, payload, (payload + size + 7) & !7))
}

/// A stream walked with the greedy rule: take the size the tag declares and keep
/// going. It is right when the stream was written the way the header says; it is
/// kept as the fast path and as a cross-check on the search.
fn greedy(stream: &[u8]) -> Option<Vec<(u32, usize, usize)>> {
    let mut walked = Vec::new();
    let mut at = 0usize;
    while at < stream.len() {
        let (tag, payload, next) = step(stream, at)?;
        if next <= at {
            return None;
        }
        walked.push((tag, payload, next - at - if next - at > 0 { 0 } else { 0 }));
        at = next;
    }
    if at == stream.len() { Some(walked) } else { None }
}

/// The legal segmentations of a stream, best first.
///
/// The stream's length is known, so a walk that does not end exactly on it is
/// wrong - which is what a size table with one entry off produces. This tries the
/// legal steps and keeps the walks that end exactly at the end with every tag
/// known, scored by how many distinct subobjects they name, because a real
/// graphics stream names each one once.
fn segmentations(stream: &[u8]) -> Vec<Vec<(u32, usize)>> {
    let mut found: Vec<Vec<(u32, usize)>> = Vec::new();
    let mut path: Vec<(u32, usize)> = Vec::new();
    fn walk(
        stream: &[u8],
        at: usize,
        path: &mut Vec<(u32, usize)>,
        found: &mut Vec<Vec<(u32, usize)>>,
    ) {
        if found.len() >= 64 {
            return;
        }
        if at == stream.len() {
            found.push(path.clone());
            return;
        }
        if at > stream.len() || at + 8 > stream.len() {
            return;
        }
        let tag = u32::from_le_bytes(stream[at..at + 4].try_into().expect("four bytes"));
        let Some(entry) = subobject(tag) else {
            return;
        };
        let payload = at + if entry.3 { 8 } else { 4 };
        if payload + entry.2 > stream.len() {
            return;
        }
        let next = (payload + entry.2 + 7) & !7;
        path.push((tag, payload));
        walk(stream, next, path, found);
        path.pop();
    }
    walk(stream, 0, &mut path, &mut found);
    found.sort_by_key(|candidate| {
        let mut seen: Vec<u32> = Vec::new();
        let mut repeats = 0usize;
        for (tag, _) in candidate {
            if seen.contains(tag) {
                repeats += 1;
            } else {
                seen.push(*tag);
            }
        }
        (repeats, std::cmp::Reverse(seen.len()))
    });
    found
}

/// One subobject of a `D3D12_PIPELINE_STATE_STREAM_DESC`: a four-byte tag, four
/// or eight bytes before the payload, everything eight-byte aligned.
///
/// The walk copies the subobjects this host understands into the same 0x248-byte
/// description the rest of it parses, and names the ones it does not. A stream
/// whose greedy walk does not end exactly at its own length is re-segmented, and
/// the two answers are compared in the log: a disagreement is the size table
/// saying it is wrong.
///
/// SAFETY: the shader and input-layout pointers stay guest addresses, exactly as
/// they are in the graphics description, so the caller reads them the same way.
/// What a 584-byte description actually is, decided by what it names rather than by
/// its length. The length alone is not evidence: a blob of exactly the canonical size
/// that names no container is not a description this host can walk, and it is not a
/// subobject stream either (a stream starts with a tag, and its first word is not one).
/// Whether a pipeline blob is read as the canonical graphics description or
/// walked as a subobject stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Description,
    Stream,
}

/// The form to read a blob as: the loader's kind when it gave one, the length
/// when it did not — which is what this host did before the kind existed.
pub fn shape(bytes: usize, kind: PipelineKind) -> Shape {
    match kind {
        PipelineKind::Description => Shape::Description,
        PipelineKind::Stream => Shape::Stream,
        PipelineKind::Unknown if bytes == 0x248 => Shape::Description,
        PipelineKind::Unknown => Shape::Stream,
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Sniff {
    /// `0x08` and `0x18` both name a `DXBC` envelope: the canonical walk is right.
    Containers,
    /// Neither does. Whatever this is, no walk of it produces a program.
    Unnamed,
    /// Exactly one does: a walk that would feed one good pair and one bad one.
    Half,
}

/// Reads the two program pairs and asks whether either names a container.
pub fn sniff(description: &[u8], read: Reader<'_>) -> Sniff {
    let quad = |at: usize| -> u64 {
        if at + 8 > description.len() {
            return 0;
        }
        u64::from_le_bytes(description[at..at + 8].try_into().expect("eight bytes"))
    };
    let names = |at: u64| -> bool {
        let mut head = [0u8; 4];
        at != 0 && read(at, &mut head) && head == *b"DXBC"
    };
    match (names(quad(0x08)), names(quad(0x18))) {
        (true, true) => Sniff::Containers,
        (false, false) => Sniff::Unnamed,
        _ => Sniff::Half,
    }
}

unsafe fn stream_description(stream: &[u8], read: Reader<'_>) -> Result<Vec<u8>> {
    const GRAPHICS: usize = 0x248;
    let _ = read;
    let greedy_walk = greedy(stream);
    let chosen = match greedy_walk {
        Some(walked) if walked.last().map(|entry| entry.2) != Some(0) => walked.iter().map(|entry| (entry.0, entry.1)).collect(),
        _ => {
            let candidates = segmentations(stream);
            let Some(best) = candidates.first() else {
                bail!(
                    "its pipeline stream ({}) has no legal walk: every segmentation either meets a tag this host does not know or ends off the end",
                    stream.len()
                );
            };
            if let Some(greedy_walk) = &greedy_walk {
                let names: Vec<&str> = greedy_walk.iter().map(|entry| subobject(entry.0).map_or("?", |e| e.1)).collect();
                let better: Vec<&str> = best.iter().map(|entry| subobject(entry.0).map_or("?", |e| e.1)).collect();
                tracing::warn!(greedy = ?names, chosen = ?better, "the stream's greedy walk does not end on its own length");
            }
            best.clone()
        }
    };
    static DUMPED: AtomicU64 = AtomicU64::new(0);
    if DUMPED.fetch_add(1, Ordering::Relaxed) < 1 {
        let hex: String = stream.iter().map(|byte| format!("{byte:02x}")).collect();
        tracing::info!(bytes = stream.len(), hex = %hex, "its pipeline stream, byte for byte");
    }
    let mut out = vec![0u8; GRAPHICS];
    let mut tags = String::new();
    for (tag, payload) in &chosen {
        let (_, name, size, _) = *subobject(*tag).expect("every chosen tag is known");
        if payload + size > stream.len() {
            bail!("its pipeline stream ends inside the {name} subobject at byte {payload}");
        }
        if !tags.is_empty() {
            tags.push(' ');
        }
        tags.push_str(&format!("{name}({size})"));
        let body = &stream[*payload..*payload + size];
        match tag {
            1 => {
                out[0x08..0x10].copy_from_slice(&body[0..8]);
                out[0x10..0x18].copy_from_slice(&body[8..16]);
            }
            2 => {
                out[0x18..0x20].copy_from_slice(&body[0..8]);
                out[0x20..0x28].copy_from_slice(&body[8..16]);
            }
            3 => {
                out[0x28..0x30].copy_from_slice(&body[0..8]);
                out[0x30..0x38].copy_from_slice(&body[8..16]);
            }
            4 => {
                out[0x38..0x40].copy_from_slice(&body[0..8]);
                out[0x40..0x48].copy_from_slice(&body[8..16]);
            }
            5 => {
                out[0x48..0x50].copy_from_slice(&body[0..8]);
                out[0x50..0x58].copy_from_slice(&body[8..16]);
            }
            8 => out[0x80..0x80 + size].copy_from_slice(body),
            10 => out[0x184..0x184 + size].copy_from_slice(body),
            12 => {
                out[0x1EC..0x1F0].copy_from_slice(&body[0..4]);
                out[0x1E4..0x1EC].copy_from_slice(&body[8..16]);
            }
            14 => out[0x1F8..0x1FC].copy_from_slice(body),
            15 => {
                out[0x1FC..0x200].copy_from_slice(&body[32..36]);
                out[0x200..0x220].copy_from_slice(&body[0..32]);
            }
            _ => {}
        }
    }
    static WALKED: AtomicU64 = AtomicU64::new(0);
    if WALKED.fetch_add(1, Ordering::Relaxed) < 3 {
        tracing::info!(
            bytes = stream.len(),
            subobjects = chosen.len(),
            tags = %tags,
            "its pipeline stream holds"
        );
    }
    Ok(out)
}

/// A clear colour forced over every clear the title records, for the self-test
/// that proves the draw path without a human guessing at black pixels.
///
/// The title clears to transparent black and the fixture draws opaque black, so
/// the two are the same picture. With `VICTORY_TEST_CLEAR=FF00FF` the target is
/// cleared to a colour no shader produces, and a dark triangle on it is the
/// executor working end to end. Unset, nothing changes.
static TEST_CLEAR: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);

/// Forces (or stops forcing) the clear colour. Called once, at startup.
pub fn set_test_clear(colour: Option<[f32; 4]>) {
    *TEST_CLEAR.lock().expect("the test clear lock") = colour;
}

fn test_clear() -> Option<[f32; 4]> {
    *TEST_CLEAR.lock().expect("the test clear lock")
}

/// What one target holds, in the terms that decide whether the picture can be
/// black: how much of it is not black at all, the colour that dominates it, and a
/// 16x16 downsample.
pub struct Summary {
    pub resource: u64,
    pub width: u32,
    pub height: u32,
    pub total: u64,
    pub black: u64,
    /// Pixels an alpha of zero cannot tell apart: a draw that writes black with
    /// alpha 1 over a clear of black with alpha 0 moves this count and not
    /// `black`, which is the whole difference between "nothing was drawn" and
    /// "what was drawn is black".
    pub alpha_written: u64,
    pub dominant: [u8; 3],
    pub sample: String,
    /// Every pixel, RGBA8, row by row: what the target held, for a caller that
    /// wants the picture and not just the counts.
    pub pixels: Vec<u8>,
}

/// A description of one of the title's pipeline states, as `D3D12_GRAPHICS_PIPELINE_STATE_DESC`
/// lays it out.
pub struct Description<'a> {
    pub bytes: &'a [u8],
}

impl Description<'_> {
    fn quad(&self, at: usize) -> u64 {
        if at + 8 > self.bytes.len() {
            return 0;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.bytes[at..at + 8]);
        u64::from_le_bytes(b)
    }

    fn word(&self, at: usize) -> u32 {
        if at + 4 > self.bytes.len() {
            return 0;
        }
        let mut b = [0u8; 4];
        b.copy_from_slice(&self.bytes[at..at + 4]);
        u32::from_le_bytes(b)
    }

    fn byte(&self, at: usize) -> bool {
        self.bytes.get(at).is_some_and(|byte| *byte != 0)
    }

    /// The vertex program's bytecode.
    pub fn vertex(&self) -> (u64, u64) {
        (self.quad(0x08), self.quad(0x10))
    }

    /// The pixel program's bytecode.
    pub fn pixel(&self) -> (u64, u64) {
        (self.quad(0x18), self.quad(0x20))
    }

    /// How many input elements the vertex stage declares.
    pub fn inputs(&self) -> u32 {
        self.word(0x1EC)
    }

    /// The input elements, in the title's own order: `(format, slot, offset,
    /// class)`, where class 1 is per instance.
    ///
    /// `D3D12_INPUT_ELEMENT_DESC` is 32 bytes: the semantic's name pointer, its
    /// index, the format, the slot, the offset, the class and the step rate.
    pub fn elements(&self) -> Vec<(u32, u32, u32, u32)> {
        let count = self.inputs().min(32);
        let at = self.quad(0x1E4);
        let mut elements = Vec::with_capacity(count as usize);
        if at == 0 {
            return elements;
        }
        for index in 0..count {
            let base = at + index as u64 * 32;
            if base == 0 {
                break;
            }
            // SAFETY: the description's own pointer, into the title's memory,
            // which this process owns; the count is bounded above.
            let words = unsafe { std::slice::from_raw_parts(base as *const u32, 8) };
            elements.push((words[2], words[3], words[4], words[5]));
        }
        elements
    }

    /// `D3D12_PRIMITIVE_TOPOLOGY_TYPE`.
    pub fn topology(&self) -> u32 {
        self.word(0x1F8)
    }

    pub fn targets(&self) -> u32 {
        self.word(0x1FC)
    }

    pub fn target_format(&self, index: u32) -> u32 {
        self.word(0x200 + index as usize * 4)
    }

    /// One target's blend description: `D3D12_RENDER_TARGET_BLEND_DESC` is 32
    /// bytes, and the array starts at 0x80 inside `D3D12_BLEND_DESC`.
    pub fn blend(&self, index: u32) -> Option<D3d12Blend> {
        let at = 0x80 + index as usize * 32;
        if at + 32 > self.bytes.len() {
            return None;
        }
        Some(D3d12Blend {
            enable: self.byte(at),
            source_colour: self.word(at + 4),
            destination_colour: self.word(at + 8),
            operation_colour: self.word(at + 12),
            source_alpha: self.word(at + 16),
            destination_alpha: self.word(at + 20),
            operation_alpha: self.word(at + 24),
        })
    }

    /// `D3D12_RASTERIZER_DESC` at 0x184.
    pub fn raster(&self) -> D3d12Raster {
        D3d12Raster {
            fill: self.word(0x184),
            cull: self.word(0x188),
            front_counter_clockwise: self.byte(0x18C),
            depth_clip: self.byte(0x19C),
        }
    }

    /// `D3D12_DEPTH_STENCIL_DESC` at 0x1B0.
    pub fn depth(&self) -> D3d12Depth {
        D3d12Depth {
            enable: self.byte(0x1B0),
            write: self.word(0x1B4) != 0,
            compare: self.word(0x1B8),
        }
    }
}

/// The failing record is not a description, so its bytes are printed in the shape its
/// pairs suggest before anything is written to interpret them: the root signature the
/// record names, then each `{pointer, length}` entry with a readable head. A layout earns
/// belief when every non-zero field lands inside it (bringup-state section 22).
fn dump_record_shape(key: u64, state: &Description<'_>) {
    const PAIRS: [usize; 12] = [
        0x08, 0x18, 0x28, 0x38, 0x48, 0x58, 0x168, 0x178, 0x188, 0x198, 0x1A8, 0x1B8,
    ];
    let root = state.quad(0x00);
    if root != 0 {
        // SAFETY: the title's own pointer, into memory this process owns; four words are
        // read and nothing is written through it.
        let head = unsafe { std::slice::from_raw_parts(root as *const u64, 4) };
        tracing::warn!(
            key = format_args!("0x{key:x}"),
            root = format_args!("0x{root:x}"),
            words = %head
                .iter()
                .map(|word| format!("{word:016x}"))
                .collect::<Vec<_>>()
                .join(" "),
            "the record's root signature, and the four words at it"
        );
    }
    for (index, at) in PAIRS.iter().enumerate() {
        let (pointer, len) = (state.quad(*at), state.quad(at + 8));
        if pointer == 0 || len == 0 || len > (1 << 20) {
            tracing::warn!(
                key = format_args!("0x{key:x}"),
                index,
                at = format_args!("+{at:#05x}"),
                pointer = format_args!("0x{pointer:x}"),
                len,
                "an entry this record names, not read"
            );
            continue;
        }
        // The four dense entries are machine code, and 48 bytes of a 3904-byte program
        // cannot name an instruction set. Those four are dumped whole, in chunks small
        // enough that no logcat line is truncated; every other entry keeps the head.
        let full = matches!(index, 2 | 4 | 8 | 10);
        let take = if full { len as usize } else { (len as usize).min(48) };
        // SAFETY: as above, and the read is bounded to the entry's own length.
        let head = unsafe { std::slice::from_raw_parts(pointer as *const u8, take) };
        if full {
            for (chunk, bytes) in head.chunks(256).enumerate() {
                tracing::warn!(
                    index,
                    at = format_args!("+{at:#05x}"),
                    pointer = format_args!("0x{pointer:x}"),
                    len,
                    chunk,
                    hex = %bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                    "blob bytes"
                );
            }
        } else {
            let distinct = head.iter().collect::<std::collections::BTreeSet<_>>().len();
            tracing::warn!(
                key = format_args!("0x{key:x}"),
                index,
                at = format_args!("+{at:#05x}"),
                pointer = format_args!("0x{pointer:x}"),
                len,
                distinct,
                head = %head.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                "an entry this record names, by its own pairs"
            );
        }
    }
}

/// The resource a view handle names, out of the descriptor the loader wrote:
/// `{kind, pad, resource, extra, format, dimension, reserved}`, 32 bytes.
/// The resource a CPU descriptor handle names.
///
/// The loader's descriptor is `(kind, format, resource, extra, dimension,
/// reserved)`, so the resource is the third word: offset 8, not 16.
fn view_resource(read: Reader<'_>, handle: u64) -> Option<u64> {
    read_u64(read, handle.checked_add(8)?)
}

fn read_u64(read: Reader<'_>, at: u64) -> Option<u64> {
    if at == 0 {
        return None;
    }
    let mut bytes = [0u8; 8];
    if !read(at, &mut bytes) {
        return None;
    }
    Some(u64::from_le_bytes(bytes))
}

fn read_f32x4(read: Reader<'_>, at: u64) -> Option<[f32; 4]> {
    if at == 0 {
        return None;
    }
    let mut bytes = [0u8; 16];
    if !read(at, &mut bytes) {
        return None;
    }
    let mut colour = [0f32; 4];
    for (index, slot) in colour.iter_mut().enumerate() {
        *slot = f32::from_le_bytes([
            bytes[index * 4],
            bytes[index * 4 + 1],
            bytes[index * 4 + 2],
            bytes[index * 4 + 3],
        ]);
    }
    Some(colour)
}

unsafe fn guest(at: u64, len: u64) -> Result<&'static [u8]> {
    if at == 0 || len == 0 {
        bail!("the description names no program at 0x{at:x}");
    }
    if len > 16 << 20 {
        bail!("a {len}-byte program is not one this host will read");
    }
    Ok(unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) })
}

fn containing(resources: &HashMap<u64, Resource>, address: u64) -> Option<&Resource> {
    resources.values().find(|entry| {
        entry.address != 0
            && address >= entry.address
            && address < entry.address.saturating_add(entry.bytes.max(1))
    })
}

/// The Microsoft format numbers this host can name, which are the ones a render
/// target or a texel of this title's has needed so far.
pub fn format_of(format: u32) -> Option<vk::Format> {
    Some(match format {
        2 => vk::Format::R32G32B32A32_SFLOAT,
        10 => vk::Format::R16G16B16A16_SFLOAT,
        11 => vk::Format::R16G16B16A16_UNORM,
        28 => vk::Format::R8G8B8A8_UNORM,
        41 => vk::Format::R32_SFLOAT,
        45 => vk::Format::R8G8B8A8_SRGB,
        54 => vk::Format::R16_SFLOAT,
        87 => vk::Format::B8G8R8A8_UNORM,
        88 => vk::Format::B8G8R8A8_UNORM,
        91 => vk::Format::B8G8R8A8_SRGB,
        _ => return None,
    })
}

/// The two descriptions Run 6 dumped, kept as fixtures: the whole class of bug this
/// guard is for is "a blob of the canonical size that is not a description", and the
/// only way to be sure a rule catches it is to run the rule on the blobs themselves.
#[cfg(test)]
mod description_fixtures {
    use super::*;

    /// A reader over the dumped programs, keyed by the addresses the description holds.
    fn memory<'a>(files: &'a [(u64, &'a [u8])]) -> impl Fn(u64, &mut [u8]) -> bool + 'a {
        move |at: u64, out: &mut [u8]| {
            let Some((base, bytes)) = files
                .iter()
                .find(|(base, bytes)| at >= *base && at < *base + bytes.len() as u64)
            else {
                return false;
            };
            let offset = (at - base) as usize;
            let take = out.len().min(bytes.len() - offset);
            out[..take].copy_from_slice(&bytes[offset..offset + take]);
            true
        }
    }

    /// The fixtures are built here rather than checked in. A public tree ships no
    /// binary, so the asset policy needs no exception for one, and a reader can see
    /// exactly what each blob is meant to be: a 0x248-byte graphics description,
    /// two `DXBC` envelopes behind it, a blob that names none, and a 688-byte
    /// subobject stream that walks to a description.
    ///
    /// The addresses are ours, not a run's. An address captured from one dump tests
    /// that dump, not the parser, and it rots the moment the title moves.
    const VERTEX_AT: u64 = 0x1_0000_0000;
    const PIXEL_AT: u64 = 0x1_0000_4000;
    const UNNAMED_VERTEX_AT: u64 = 0x1_0000_8000;
    const UNNAMED_PIXEL_AT: u64 = 0x1_0000_C000;

    /// `DXBC` and a header of our own. `sniff` reads the envelope's first four
    /// bytes; the rest only has to be long enough to be read as a program.
    fn container(stage: u8) -> Vec<u8> {
        let mut bytes = b"DXBC".to_vec();
        bytes.extend_from_slice(&[stage, 0, 0, 0]);
        bytes.resize(64, 0);
        bytes
    }

    /// A blob that is not a container: the four bytes `sniff` rejects.
    fn unnamed(stage: u8) -> Vec<u8> {
        let mut bytes = vec![stage, 0, 0, 0];
        bytes.resize(64, 0);
        bytes
    }

    /// The canonical 0x248-byte graphics description: the vertex program pair at
    /// 0x08 and the pixel pair at 0x18, each `{address, bytes}`.
    fn description(vertex_at: u64, vertex_len: u64, pixel_at: u64, pixel_len: u64) -> Vec<u8> {
        let mut out = vec![0u8; 0x248];
        out[0x08..0x10].copy_from_slice(&vertex_at.to_le_bytes());
        out[0x10..0x18].copy_from_slice(&vertex_len.to_le_bytes());
        out[0x18..0x20].copy_from_slice(&pixel_at.to_le_bytes());
        out[0x20..0x28].copy_from_slice(&pixel_len.to_le_bytes());
        out
    }

    /// A blob of the canonical size that is not a description: its first word is
    /// not a subobject tag, which is what the run's own unnamed blob carried.
    fn not_a_description(vertex_at: u64, pixel_at: u64) -> Vec<u8> {
        let mut out = description(vertex_at, 64, pixel_at, 64);
        out[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        out
    }

    /// A `{address, bytes}` program pair, the sixteen bytes a shader subobject
    /// carries.
    fn program(at: u64, bytes: u64) -> [u8; 16] {
        let mut pair = [0u8; 16];
        pair[0..8].copy_from_slice(&at.to_le_bytes());
        pair[8..16].copy_from_slice(&bytes.to_le_bytes());
        pair
    }

    /// One subobject of a `D3D12_PIPELINE_STATE_STREAM_DESC`: the tag, the padding
    /// its payload's alignment asks for, the payload, then eight-byte alignment.
    fn push(stream: &mut Vec<u8>, tag: u32, payload: &[u8]) {
        let (_, name, size, aligned8) = *subobject(tag).expect("a known tag");
        assert_eq!(payload.len(), size, "the {name} subobject's payload");
        stream.extend_from_slice(&tag.to_le_bytes());
        stream.resize(stream.len() + if aligned8 { 4 } else { 0 }, 0);
        stream.extend_from_slice(payload);
        while stream.len() % 8 != 0 {
            stream.push(0);
        }
    }

    /// A 688-byte stream carrying both program pairs and enough state that the walk
    /// has to follow the size table rather than one tag — the 688-byte shape the
    /// loader flagged as a stream. Its length lands on 688 exactly because the
    /// table's sizes and the eight-byte alignment are the ones the walk uses.
    fn stream() -> Vec<u8> {
        let mut stream = Vec::new();
        push(&mut stream, 1, &program(VERTEX_AT, 64));
        push(&mut stream, 2, &program(PIXEL_AT, 64));
        push(&mut stream, 8, &[0u8; 0x148]);
        push(&mut stream, 10, &[0u8; 0x2C]);
        push(&mut stream, 11, &[0u8; 0x34]);
        push(&mut stream, 21, &[0u8; 0x38]);
        push(&mut stream, 15, &[0u8; 36]);
        push(&mut stream, 17, &[0u8; 8]);
        push(&mut stream, 9, &[0u8; 4]);
        push(&mut stream, 20, &[0u8; 4]);
        push(&mut stream, 16, &[0u8; 4]);
        push(&mut stream, 18, &[0u8; 4]);
        push(&mut stream, 13, &[0u8; 4]);
        push(&mut stream, 14, &[0u8; 4]);
        push(&mut stream, 17, &[0u8; 8]);
        push(&mut stream, 0, &[0u8; 8]);
        stream
    }

    #[test]
    fn a_description_whose_pairs_name_containers_is_taken_canonically() {
        let vertex = container(1);
        let pixel = container(2);
        let description = description(
            VERTEX_AT,
            vertex.len() as u64,
            PIXEL_AT,
            pixel.len() as u64,
        );
        let files = [(VERTEX_AT, vertex.as_slice()), (PIXEL_AT, pixel.as_slice())];
        let read = memory(&files);
        assert_eq!(description.len(), 0x248);
        assert_eq!(sniff(&description, &read), Sniff::Containers);
    }

    #[test]
    fn exactly_one_container_is_half_and_is_neither_answer() {
        let vertex = container(1);
        let other = unnamed(1);
        let description = description(
            VERTEX_AT,
            vertex.len() as u64,
            UNNAMED_PIXEL_AT,
            other.len() as u64,
        );
        let files = [
            (VERTEX_AT, vertex.as_slice()),
            (UNNAMED_PIXEL_AT, other.as_slice()),
        ];
        let read = memory(&files);
        assert_eq!(sniff(&description, &read), Sniff::Half);
    }

    #[test]
    fn a_description_that_names_no_container_is_said_so_rather_than_translated() {
        let vertex = unnamed(1);
        let pixel = unnamed(2);
        let description = description(
            UNNAMED_VERTEX_AT,
            vertex.len() as u64,
            UNNAMED_PIXEL_AT,
            pixel.len() as u64,
        );
        let files = [
            (UNNAMED_VERTEX_AT, vertex.as_slice()),
            (UNNAMED_PIXEL_AT, pixel.as_slice()),
        ];
        let read = memory(&files);
        assert_eq!(description.len(), 0x248);
        assert_eq!(sniff(&description, &read), Sniff::Unnamed);
        // And it is not the other shape either: a subobject stream starts with a tag,
        // and this blob's first word is not one, so no conversion rescues it.
        assert_eq!(greedy(&description), None);
    }

    #[test]
    fn the_two_descriptions_take_opposite_branches() {
        let vertex = container(1);
        let pixel = container(2);
        let one = description(
            VERTEX_AT,
            vertex.len() as u64,
            PIXEL_AT,
            pixel.len() as u64,
        );
        let two = not_a_description(UNNAMED_VERTEX_AT, UNNAMED_PIXEL_AT);
        let unnamed_vertex = unnamed(1);
        let unnamed_pixel = unnamed(2);
        let files = [
            (VERTEX_AT, vertex.as_slice()),
            (PIXEL_AT, pixel.as_slice()),
            (UNNAMED_VERTEX_AT, unnamed_vertex.as_slice()),
            (UNNAMED_PIXEL_AT, unnamed_pixel.as_slice()),
        ];
        let read = memory(&files);
        assert_ne!(sniff(&one, &read), sniff(&two, &read));
    }

    #[test]
    fn the_kind_decides_the_form_and_unknown_keeps_the_old_rule() {
        // A loader that says nothing behaves exactly as this host did before the
        // kind existed: the canonical size is read canonically, anything else is
        // walked as a stream.
        assert_eq!(shape(0x248, PipelineKind::Unknown), Shape::Description);
        assert_eq!(shape(688, PipelineKind::Unknown), Shape::Stream);
        // The loader's word beats the length in both directions: a stream can be
        // exactly the description's size, and a description can arrive truncated.
        assert_eq!(shape(0x248, PipelineKind::Stream), Shape::Stream);
        assert_eq!(shape(0x1F0, PipelineKind::Description), Shape::Description);
    }

    #[test]
    fn a_flagged_stream_is_walked_to_the_programs_it_carries() {
        let vertex = container(1);
        let pixel = container(2);
        let stream = stream();
        assert_eq!(stream.len(), 688);
        let files = [(VERTEX_AT, vertex.as_slice()), (PIXEL_AT, pixel.as_slice())];
        let read = memory(&files);
        assert_eq!(shape(stream.len(), PipelineKind::Stream), Shape::Stream);
        let walked = unsafe { stream_description(&stream, &read) }
            .expect("the 688-byte stream is a legal subobject walk");
        assert_eq!(walked.len(), 0x248);
        // And the description it produces names the two containers: the stream
        // path is the one that works.
        assert_eq!(sniff(&walked, &read), Sniff::Containers);
    }

    #[test]
    fn a_584_byte_blob_the_loader_calls_a_stream_has_no_walk() {
        let read = memory(&[]);
        // The blob the title also passes as a description: the loader's kind is the
        // only thing that distinguishes the two, and for this one the walk is not
        // the answer either. The test keeps both facts: the flag decides, and the
        // fixture really is not a subobject stream.
        let blob = not_a_description(UNNAMED_VERTEX_AT, UNNAMED_PIXEL_AT);
        assert_eq!(blob.len(), 0x248);
        assert_eq!(shape(blob.len(), PipelineKind::Stream), Shape::Stream);
        assert_eq!(sniff(&blob, &read), Sniff::Unnamed);
        assert!(unsafe { stream_description(&blob, &read) }.is_err());
    }
}
