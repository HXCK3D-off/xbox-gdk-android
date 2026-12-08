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
    pub const ROOT_32: u32 = 38;
    pub const ROOT_32S: u32 = 40;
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
    /// The title's own 72-byte cache record: a root signature pointer and four
    /// `{pointer, u32 length}` bytecode slices, which is what device slot 67 is
    /// handed. It carries no blend, rasterizer, depth-stencil, format, sample or
    /// topology state at all — the layout is complete, so those fields are absent
    /// rather than unfound (XBOX-15 read the insert path and the value).
    Record,
}

/// Why a recorded draw did not run, one counter per guard.
///
/// `draws` counts the draws that were *issued*, so a frame that records six and
/// issues two used to look like a frame with two draws in it. These are the
/// other four, by the guard that stopped each.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Refusals {
    /// The list had recorded no `SetPipelineState` before the draw.
    pub no_state: u32,
    /// A state was bound and this host holds no pipeline for it.
    pub no_pipeline: u32,
    /// The list bound no target this host could use, so none of its draws ran.
    pub no_target: u32,
    /// The draw asks for zero vertices or zero indices: a command a GPU accepts
    /// and draws nothing with, counted apart from a refusal.
    pub zero_count: u32,
}

/// What running one list did, for the log and for the frame that shows it.
/// One counter per slot of the console list's table -- 140 is the whole of it --
/// and the first argument each slot was ever seen carrying, which is what names
/// the resource a binding call binds. `Default` by hand because a 140-element
/// array has none of its own here.
#[derive(Debug, Default)]
pub struct SlotCounts {
    pub counts: Vec<u32>,
    pub samples: Vec<u64>,
}

impl SlotCounts {
    /// The table's width: `list.rs` installs 160 slots, and a marked list
    /// has 150 methods — the console's own calls run past 139.
    pub const WIDTH: usize = 160;

    /// One command on `slot`, and the first argument it carried, kept once.
    pub fn count(&mut self, slot: u32, argument: u64) {
        let at = slot as usize;
        if self.counts.len() <= at {
            self.counts.resize(Self::WIDTH, 0);
            self.samples.resize(Self::WIDTH, 0);
        }
        self.counts[at] += 1;
        if self.samples[at] == 0 {
            self.samples[at] = argument;
        }
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub commands: usize,
    pub clears: u32,
    /// Every command the list recorded, by slot: which call a drawing list
    /// actually makes, for the slots below 64, and a count of the rest. A list
    /// that binds its buffers by a call this host does not act on shows up here
    /// as the slot it used instead.
    pub slots: SlotCounts,
    pub slots_other: u32,
    /// The draws this host issued.
    pub draws: u32,
    /// Every draw the list recorded, issued or refused.
    pub draws_recorded: u32,
    /// The guards that stopped the recorded draws.
    pub refusals: Refusals,
    /// The target the list drew into, as the resource handle the title bound.
    pub target_resource: Option<u64>,
    /// Targets resolved from the copy the loader took of the title's handle array
    /// at record time, unsnapped binds counted apart.
    pub targets_snapshotted: u32,
    pub targets_unsnapped: u32,
    /// The binds where the title's own array, read again at replay, no longer
    /// held the handle that was copied from it: the use-after-return, counted.
    /// This is the receipt, and it is expected to stay large; what goes to zero
    /// is `target_unrecorded`.
    pub targets_pointer_differs: u32,
    /// The lists that bound a depth view this host does not attach, by what the
    /// handle names: a depth view it could bind and does not (the policy), a view
    /// of another kind, a descriptor naming no resource this host recorded, or
    /// memory it cannot read. A label, not a refusal -- the draws into the colour
    /// target run either way -- and `target_depth` is one counter for all four.
    pub depth_bindable: u32,
    pub depth_wrong_kind: u32,
    pub depth_unrecorded: u32,
    pub depth_unreadable: u32,
    /// Whether this host cleared a target in this list, and whether the title
    /// asked for that clear: every list that reaches the draw loop clears its
    /// target, and the title's own clear is one command among hundreds.
    pub cleared: bool,
    pub clear_recorded: bool,
    /// The state handles whose draws did not run, with how many draws each.
    pub refused_states: Vec<(u64, u32)>,
    /// The states this list tried to build and could not.
    pub failed_states: Vec<u64>,
    /// What was recognised and deliberately not run: the site that decided it,
    /// the slot, and the reason. The site is the counter's name, so a census can
    /// be built without parsing the reason text.
    pub skipped: Vec<(&'static str, u32, String)>,
    pub clear_colour: Option<[f32; 4]>,
    pub extent: Option<vk::Extent2D>,
    /// The image the list filled, in the layout a sampler wants.
    pub target: Option<vk::ImageView>,
    /// One draw, described in the terms that decide whether a valid pipeline can
    /// still produce no pixels. Carried here because an event emitted at the draw
    /// itself does not reach the log, while events from the host do.
    pub draw_detail: Option<String>,
}

impl Report {
    /// Records a command this host recognised and did not run, under the name of
    /// the site that decided it. One call per site keeps the census honest: the
    /// tag is the counter, and the reason is for a person reading the log.
    fn skip(&mut self, site: &'static str, slot: u32, why: impl Into<String>) {
        self.skipped.push((site, slot, why.into()));
    }

    /// Counts one declined depth bind by class and names the first eight handles
    /// once, with what each holds. Deduped and capped: this runs on the frame
    /// thread, and a print here must not become the stall it diagnoses.
    fn depth(&mut self, read: Reader<'_>, resources: &HashMap<u64, Resource>, handle: u64) -> Option<u64> {
        let (class, kind, resource) = depth_class(read, resources, handle);
        let answer = if class == "bindable" { Some(resource) } else { None };
        match class {
            "bindable" => self.depth_bindable += 1,
            "wrong_kind" => self.depth_wrong_kind += 1,
            "unrecorded" => self.depth_unrecorded += 1,
            _ => self.depth_unreadable += 1,
        }
        static NAMED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
        let Ok(mut named) = NAMED.lock() else {
            return answer;
        };
        if named.contains(&handle) || named.len() >= 8 {
            return answer;
        }
        named.push(handle);
        tracing::info!(
            depth = format_args!("0x{handle:x}"),
            class,
            kind,
            resource = format_args!("0x{resource:x}"),
            "a depth bind this host declined, and what its handle holds"
        );
        answer
    }
}

/// A translator from the title's DXIL to a SPIR-V module and its entry point.
pub type Translator<'a> = dyn Fn(&[u8]) -> Result<(Vec<u32>, String)> + 'a;

/// A program assembled in place of one whose container carries no code: the
/// stage (true for vertex) and the colour that state draws with.
pub type StandIn<'a> = &'a dyn Fn(bool, [f32; 3]) -> Result<(Vec<u32>, String)>;

/// `VICTORY_PIPELINE_VARIANTS=<dir>`: at the first record refusal, create one pipeline per module file
/// in that directory -- the pushed folded module as the baseline, then XBOX-23's `zb.A-no-nocontraction`,
/// `zb.B-fma-unfused` and `zb.C-both` -- each as the vertex stage beside this host's stand-in pixel
/// shader, with that module's own layout and the record's own state and render pass. Four creates in one
/// live window, each differing in one thing.
fn try_variants(
    device: &ash::Device,
    pass: vk::RenderPass,
    state: &crate::vulkan::pipeline::State,
    input: Option<&crate::vulkan::pipeline::VertexInput<'_>>,
    stand_in: StandIn<'_>,
    colour: [f32; 3],
    key: u64,
) {
    static DONE: AtomicU64 = AtomicU64::new(0);
    if DONE.fetch_add(1, Ordering::Relaxed) >= 1 {
        return;
    }
    let Ok(dir) = std::env::var("VICTORY_PIPELINE_VARIANTS") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        tracing::warn!(dir = %dir.display(), "no variants directory; nothing to try");
        return;
    };
    let Ok((pixel_words, pixel_entry)) = stand_in(false, colour) else {
        tracing::warn!("no stand-in pixel shader to pair the variants with");
        return;
    };
    let pixel_reflection = super::reflect::module(&pixel_words).unwrap_or_default();
    let Ok(pixel_cstring) = CString::new(pixel_entry) else {
        return;
    };
    let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
    let mut paths: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|extension| extension == "spv").unwrap_or(false))
        .collect();
    paths.sort();
    for path in paths.iter().take(8) {
        unsafe {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?")
            .to_owned();
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        if bytes.len() < 20 || bytes.len() % 4 != 0 {
            tracing::warn!(variant = %name, "not a SPIR-V module");
            continue;
        }
        let words: Vec<u32> = bytes
            .chunks_exact(4)
            .map(|quad| u32::from_le_bytes(quad.try_into().expect("four bytes")))
            .collect();
        let vertex_reflection = super::reflect::module(&words).unwrap_or_default();
        let vertex = match Stage::new(device, &words, CString::new("main").unwrap()) {
            Ok(stage) => stage,
            Err(error) => {
                tracing::warn!(variant = %name, error = format_args!("{error:#}"), "variant module refused");
                continue;
            }
        };
        let pixel = match Stage::new(device, &pixel_words, pixel_cstring.clone()) {
            Ok(stage) => stage,
            Err(error) => {
                tracing::warn!(variant = %name, error = format_args!("{error:#}"), "stand-in pixel refused");
                vertex.destroy(device);
                continue;
            }
        };
        let outcome: Result<(), String> =
            match descriptor::layouts(device, &[&vertex_reflection, &pixel_reflection], stages) {
                Ok(layouts) => {
                    let target = Pass::pass(pass, layouts.pipeline);
                    let built = pipeline::create(
                        device,
                        &Graphics {
                            target: &target,
                            state,
                            vertex: &vertex,
                            fragment: &pixel,
                            input: input.map(|input| pipeline::VertexInput {
                                bindings: input.bindings,
                                attributes: input.attributes,
                            }),
                        },
                    );
                    let result = match built {
                        Ok(created) => {
                            device.destroy_pipeline(created, None);
                            Ok(())
                        }
                        Err(error) => Err(format!("{error:#}")),
                    };
                    device.destroy_pipeline_layout(layouts.pipeline, None);
                    result
                }
                Err(error) => Err(format!("{error:#}")),
            };
        vertex.destroy(device);
        pixel.destroy(device);
        match outcome {
            Ok(()) => tracing::warn!(
                state = format_args!("0x{key:x}"),
                variant = %name,
                "this variant builds"
            ),
            Err(error) => tracing::warn!(
                state = format_args!("0x{key:x}"),
                variant = %name,
                error = %error,
                "this variant is refused"
            ),
        }
        }
    }
}

/// `VICTORY_PIPELINE_CROSS=<dir>`: the crossing the module variants do not cover. Four files --
/// `record.v`, `record.p`, `work.v`, `work.p`, the record state's own two modules and a working
/// stream state's two -- and four creates against the record's state, render pass and input, each
/// pair with the layout its own reflections build. The record pair refusing while the working pair
/// builds is the control the crossing needs: then the two mixed pairs say whether the refusal
/// travels with one module or needs both.
fn try_cross(
    device: &ash::Device,
    pass: vk::RenderPass,
    state: &crate::vulkan::pipeline::State,
    input: Option<&crate::vulkan::pipeline::VertexInput<'_>>,
    key: u64,
) {
    static DONE: AtomicU64 = AtomicU64::new(0);
    if DONE.fetch_add(1, Ordering::Relaxed) >= 1 {
        return;
    }
    let Ok(dir) = std::env::var("VICTORY_PIPELINE_CROSS") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let read = |name: &str| -> Option<Vec<u32>> {
        let bytes = std::fs::read(dir.join(name)).ok()?;
        if bytes.len() < 20 || bytes.len() % 4 != 0 {
            return None;
        }
        Some(
            bytes
                .chunks_exact(4)
                .map(|quad| u32::from_le_bytes(quad.try_into().expect("four bytes")))
                .collect(),
        )
    };
    let listed: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    tracing::warn!(
        dir = %dir.display(),
        files = ?listed,
        "the cross reads its directory"
    );
    let (Some(record_v), Some(record_p), Some(work_v), Some(work_p)) =
        (read("record.v"), read("record.p"), read("work.v"), read("work.p"))
    else {
        tracing::warn!(dir = %dir.display(), "the cross needs record.v, record.p, work.v and work.p");
        return;
    };
    let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
    // The record's vertex module crossed with the working pixel shader, then the same vertex module
    // with pieces of it removed: the built-in base-vertex loads, the storage-buffer reads, or both.
    // Each file is optional, so one directory can carry as much of the bisect as has been built.
    let mut cases: Vec<(String, Vec<u32>, &Vec<u32>)> = vec![
        ("record+record".to_owned(), record_v.clone(), &record_p),
        ("work+work".to_owned(), work_v.clone(), &work_p),
        ("record.vertex+work.pixel".to_owned(), record_v.clone(), &work_p),
        ("work.vertex+record.pixel".to_owned(), work_v.clone(), &record_p),
    ];
    if let Some(words) = read("record.k17.v") {
        cases.push(("record.k17.v+record.pixel".to_owned(), words, &record_p));
    }
    for name in ["record.ch18.v", "record.k17dup.v"] {
        if let Some(words) = read(name) {
            cases.push((format!("{name}+work.pixel"), words, &work_p));
        }
    }
    for name in ["record.skip18.v", "record.k17.v", "record.k18.v", "record.novload.v"] {
        match read(name) {
            Some(words) => cases.push((format!("{name}+work.pixel"), words, &work_p)),
            None => tracing::warn!(
                path = %dir.join(name).display(),
                "no variant module for the cross; carrying on without it"
            ),
        }
    }
    // VICTORY_PIPELINE_FILES=a.v,b.v: the caller's own list, each file a vertex module against the
    // working pixel shader. The matrix of synthetic modules changes with the question, and a fixed
    // list in this function meant a host build per question; the name is the file's, so a log line
    // says which module was judged without a lookup.
    if let Ok(list) = std::env::var("VICTORY_PIPELINE_FILES") {
        for name in list.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            match read(name) {
                Some(words) => cases.push((format!("{name}+work.pixel"), words, &work_p)),
                None => tracing::warn!(
                    path = %dir.join(name).display(),
                    "no module for the file list; carrying on without it"
                ),
            }
        }
    }
    // VICTORY_CROSS_ONLY=<n>: run only the first n creates. The window that parks most often is
    // the one that creates a burst of pipelines at boot, and this is how many it takes.
    if let Ok(limit) = std::env::var("VICTORY_CROSS_ONLY") {
        if let Ok(count) = limit.parse::<usize>() {
            cases.truncate(count.max(1));
        }
    }
    tracing::warn!(count = cases.len(), names = ?cases.iter().map(|(a, _, _)| a.as_str()).collect::<Vec<_>>(), "the cross has its cases");
    for (name, vertex_words, pixel_words) in cases.iter().map(|(a, b, c)| (a.as_str(), b, *c)) {
        unsafe {
            let vertex = match Stage::new(device, vertex_words, CString::new("main").unwrap()) {
                Ok(stage) => stage,
                Err(error) => {
                    tracing::warn!(
                        cross = name,
                        error = format_args!("{error:#}"),
                        "this cross's vertex module is refused"
                    );
                    continue;
                }
            };
            let pixel = match Stage::new(device, pixel_words, CString::new("main").unwrap()) {
                Ok(stage) => stage,
                Err(error) => {
                    tracing::warn!(
                        cross = name,
                        error = format_args!("{error:#}"),
                        "this cross's pixel module is refused"
                    );
                    vertex.destroy(device);
                    continue;
                }
            };
            let vertex_reflection = super::reflect::module(vertex_words).unwrap_or_default();
            let pixel_reflection = super::reflect::module(pixel_words).unwrap_or_default();
            if name == "record.vertex+work.pixel" {
                tracing::warn!(
                    vertex = ?vertex_reflection.bindings.iter().map(|b| (b.set, b.binding, b.kind)).collect::<Vec<_>>(),
                    pixel = ?pixel_reflection.bindings.iter().map(|b| (b.set, b.binding, b.kind)).collect::<Vec<_>>(),
                    "the bindings these two modules declare"
                );
            }
            let outcome: Result<(), String> = match descriptor::layouts(
                device,
                &[&vertex_reflection, &pixel_reflection],
                stages,
            ) {
                Ok(layouts) => {
                    let target = Pass::pass(pass, layouts.pipeline);
                    let built = pipeline::create(
                        device,
                        &Graphics {
                            target: &target,
                            state,
                            vertex: &vertex,
                            fragment: &pixel,
                            input: input.map(|input| pipeline::VertexInput {
                                bindings: input.bindings,
                                attributes: input.attributes,
                            }),
                        },
                    );
                    let result = match built {
                        Ok(created) => {
                            device.destroy_pipeline(created, None);
                            Ok(())
                        }
                        Err(error) => Err(format!("{error:#}")),
                    };
                    device.destroy_pipeline_layout(layouts.pipeline, None);
                    result
                }
                Err(error) => Err(format!("{error:#}")),
            };
            vertex.destroy(device);
            pixel.destroy(device);
            match outcome {
                Ok(()) => tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    cross = name,
                    "this cross builds"
                ),
                Err(error) => tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    cross = name,
                    error = %error,
                    "this cross is refused"
                ),
            }
        }
    }
}

/// A module baked for one program slice of a cached pipeline record, looked up by
/// the slice's own 24-byte identity block: the stage it runs in (true for vertex),
/// its words and its entry point.
pub type Identify<'a> = &'a dyn Fn(&[u8]) -> Option<(bool, Vec<u32>, String)>;

/// The input elements a cached record's own declaration slice names.
///
/// A record's payload is not a `D3D12_GRAPHICS_PIPELINE_STATE_DESC`, so its
/// `+0x1E4`/`+0x1EC` input-layout fields are zero and the vertex stage of a
/// state created from it is fed nothing. The layout is in the payload beside the
/// programs: a slice with a `u32` count at `+0x4C`, then that many entries of
/// `{u32 nameLength; name; u32 semanticIndex; u32 format; u32 slot; u32 offset;
/// u32 instanceClass; u32 stepRate}`. For the presented state that slice is the
/// 188-byte one and it reads `POSITION` R32G32B32_FLOAT at 0, `COLOR`
/// R8G8B8A8_UNORM at 12, `TEXCOORD` R32G32_FLOAT at 16 -- a 24-byte vertex,
/// which is what a `pos_color_tex` stage needs.
fn declaration(blob: &[u8]) -> Option<Vec<(u32, u32, u32, u32)>> {
    let count = u32::from_le_bytes(blob.get(0x4C..0x50)?.try_into().ok()?) as usize;
    if count == 0 || count > 8 {
        return None;
    }
    let mut at = 0x50usize;
    let mut elements = Vec::with_capacity(count);
    for _ in 0..count {
        let name_len = u32::from_le_bytes(blob.get(at..at + 4)?.try_into().ok()?) as usize;
        if name_len == 0 || name_len > 33 {
            return None;
        }
        let name = blob.get(at + 4..at + 4 + name_len)?;
        if !name
            .iter()
            .all(|byte| *byte == 0 || (0x20..0x7f).contains(byte))
        {
            return None;
        }
        let fields = at + 4 + name_len;
        let field = |index: usize| -> Option<u32> {
            let head = fields + index * 4;
            Some(u32::from_le_bytes(blob.get(head..head + 4)?.try_into().ok()?))
        };
        elements.push((field(1)?, field(2)?, field(3)?, 0));
        at = fields + 24;
    }
    Some(elements)
}

/// Whether a container was stripped of its code: the `NOBC` marker with no
/// bitcode magic anywhere in the blob.
fn stripped(container: &[u8]) -> bool {
    const BITCODE: [u8; 4] = [0x42, 0x43, 0xc0, 0xde];
    container.windows(4).any(|window| window == b"NOBC")
        && !container.windows(4).any(|window| window == BITCODE)
}

/// Whether a container begins as a form this host's translator reads at all: a
/// `DXBC` envelope (whose code may be DXIL or a console chunk) or a bare DXIL
/// bitcode module.
///
/// Some states are neither: their description's vertex and pixel pointers name
/// signature metadata, not programs — 388 bytes beginning `08 d8 05 40` and 188
/// beginning `ef fe 35 14`, the latter holding the ASCII semantics `POSITION`,
/// `COLOR`, `TEXCOORD` — so there is no code in what the title hands over. A
/// translator refusing a format it does not read is not a failure to retry: it
/// is the stand-in's case. A container that announces itself and still fails
/// stays loud.
fn translatable(container: &[u8]) -> bool {
    const BITCODE: [u8; 4] = [0x42, 0x43, 0xc0, 0xde];
    container.starts_with(b"DXBC") || container.starts_with(&BITCODE)
}

/// Writes a state's description and its two programs where they can be read by hand.
///
/// A program that will not parse is a question about bytes, and no amount of logging
/// answers it: the bytes have to be on a disk. Inert unless `GDK_DUMP_STAGE` names a
/// stage (`vertex`, `pixel`, `all`) or one state (`0x...`), and it writes nothing when
/// it is not named, so an ordinary run has no new behaviour and no new I/O.
fn dump_stages(key: u64, description: &[u8], read: Reader<'_>, stages: [(&str, u64, u64); 2]) {
    let Ok(wanted) = std::env::var("GDK_DUMP_STAGE") else {
        return;
    };
    let wanted = wanted.trim().to_ascii_lowercase();
    let keyed = format!("0x{key:x}");
    if wanted != "all" && wanted != keyed && !stages.iter().any(|(name, _, _)| *name == wanted) {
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
    // The program, exactly as the description declares it, and then a fixed
    // 512-byte window at the same pointer: the declared length says where the
    // container ends, and whether the bytes past it are part of the program is a
    // question only the bytes can answer. Both are written under the same name
    // the caller names, so one switch produces everything a reader needs.
    for (stage, at, len) in stages {
        if wanted != "all" && wanted != keyed && wanted != stage {
            continue;
        }
        let declared = (len as usize).min(64 << 10);
        let mut body = vec![0u8; declared];
        if declared > 0 && read(at, &mut body) {
            let path = dir.join(format!("state-0x{key:x}-{stage}.bin"));
            match std::fs::write(&path, &body) {
                Ok(()) => tracing::info!(stage, path = %path.display(), bytes = body.len(),
                                         "GDK_DUMP_STAGE wrote a program"),
                Err(error) => tracing::warn!(error = %error, stage, path = %path.display(),
                                             "GDK_DUMP_STAGE could not write a program"),
            }
        } else if declared > 0 {
            tracing::warn!(stage, at = format_args!("0x{at:x}"), len,
                           "GDK_DUMP_STAGE could not read the program it was asked for");
        }
        let mut window = [0u8; 512];
        if read(at, &mut window) {
            let path = dir.join(format!("state-0x{key:x}-{stage}-window.bin"));
            match std::fs::write(&path, window) {
                Ok(()) => tracing::info!(stage, at = format_args!("0x{at:x}"), path = %path.display(),
                                         bytes = window.len(), len,
                                         "GDK_DUMP_STAGE wrote a 512-byte program window"),
                Err(error) => tracing::warn!(error = %error, stage, path = %path.display(),
                                             "GDK_DUMP_STAGE could not write a program window"),
            }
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

/// `VICTORY_DEPTH_ATTACH=1`: the pass declares a depth attachment and a state
/// that depth-tests runs with its own state. Off by default -- the colour-only
/// pass is what every window before this one measured -- and its own arm, its own
/// window.
fn depth_attach() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_DEPTH_ATTACH").is_some())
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
    /// The sampled slots this set filled, by `(set, binding, resource, type)`.
    /// The set is built once and kept, and the first build of the frame-painting
    /// state happens before the surface it samples has ever been drawn into, so
    /// the slot has to be re-pointed when that resource becomes a target.
    sampled: Vec<(u32, u32, u64, vk::DescriptorType)>,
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
///
/// One per binding. The painting stage's pixel module binds two -- `b2` (the table it probes) and `b31` (the data it
/// reads) -- and they hold different pages: `b31` carries the push-constant bias, `b2` carries none, because its
/// indices are plain dword offsets into the table page. Sharing one buffer between them is what made a filled window
/// read as a black frame, so the page and the bias are fields of each window rather than of the frame.
struct Window {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    bytes: u64,
    /// The binding this window is bound at.
    binding: u32,
    /// The guest page at offset 0 of this window, and the bias that puts it there (`0` for an unbiased window).
    page: u64,
    bias: u64,
}

/// The data binding the console's modules read through, and the table binding the painting stage probes.
pub const DATA_BINDING: u32 = 31;
pub const TABLE_BINDING: u32 = 2;

/// What the resolver settled on for one drawing state: the page the table lives on, the page the record it named
/// points into, and the walk's own numbers.
#[derive(Clone, Copy, Debug)]
struct Resolved {
    table_page: u64,
    data_page: u64,
    address: u64,
    slot: u32,
    field: u32,
    probes: u32,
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
    /// The push-constant block: 32 user-data dwords, the window base (32..33),
    /// the code base (34..35, which nothing here reads yet), and the index base
    /// (38..39, byte offset 152) that a base-relative module subtracts before its shift. 160 bytes
    /// is the whole of what any module of ours declares, and a module that
    /// declares less is pushed only as far as it declares.
    fn block(&self) -> [u8; 160] {
        let mut words = [0u32; 40];
        words[..32].copy_from_slice(&self.user_data);
        words[32] = self.window_offset as u32;
        words[33] = (self.window_offset >> 32) as u32;
        // The base a base-relative module subtracts: the console address the
        // window's region starts at, biased like every other address the module
        // computes. The buffer's address is the one the console's root constants
        // put in user data 8..9 (the same slot the self-check path fills), and a
        // 64 KiB window covers one region of it, so the region base is what
        // makes (heap_base + VA) - base land inside the window.
        let va = (self.user_data[8] as u64) | ((self.user_data[9] as u64) << 32);
        let base = self.window_offset.wrapping_add(va & !0xFFFFu64);
        words[38] = base as u32;
        words[39] = (base >> 32) as u32;
        let mut bytes = [0u8; 160];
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
    /// The depth images the title's own views named (`VICTORY_DEPTH_ATTACH=1`),
    /// and the frame's own ones for lists that name none: the pass declares the
    /// attachment, so every framebuffer must have one.
    depth_images: HashMap<u64, Target>,
    depth_scratch: HashMap<(u32, u32), Target>,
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
    /// For each target this frame recorded into, whether the last command it
    /// left there was a draw (`true`) or the clear (`false`).
    tail: HashMap<u64, bool>,
    /// The draws this frame issued into each target.
    draws_by_target: HashMap<u64, u32>,
    /// The draws each pipeline state issued into each target, this frame. What a
    /// state paints and which state paints the presented image is the difference
    /// between a title that can show a frame with the resources we hold and one
    /// that cannot show anything without console memory.
    draws_by_state_target: HashMap<(u64, u64), u32>,
    /// The state whose draw was the last one into each target this frame: whose
    /// output is what the display actually shows.
    last_state_by_target: HashMap<u64, u64>,
    /// The targets this process has written at least once. A Vulkan image that
    /// has never held anything has undefined contents, so the first use of each
    /// target is cleared; after that only a clear the title recorded clears it.
    cleared: std::collections::HashSet<u64>,
    /// Whether anything at all was recorded into the open command buffer. An
    /// empty buffer is ended and never submitted: a frame with no work should
    /// not cost a queue submission and a fence wait.
    recorded: bool,
    /// The title's memory this frame has already copied into a buffer, by
    /// `(address, size)`. A frame's lists share their vertex buffers, and one
    /// copy per buffer per frame is the difference between a list costing
    /// microseconds and a list costing a megabyte copy.
    uploaded: HashMap<(u64, u64), vk::Buffer>,
    /// The image view and sampler of each resource sampled from its own render
    /// target: made once per resource and kept, because the descriptor set that
    /// names them outlives one draw.
    sampled_targets: HashMap<u64, (vk::ImageView, vk::Sampler)>,
    /// How many times each of those was bound, so the log says the path is live
    /// rather than leaving that to be inferred from a texel.
    sampled_target_binds: HashMap<u64, u32>,
    /// The guest address of the last texture a painting stage named, so the
    /// window can be filled from the page that stage actually reads instead of
    /// from a region a walk guessed at.
    sampled_address: Option<u64>,
    /// The windows the console's memory bindings point at, one per binding, made
    /// the first time a module asks for one. `b2` and `b31` are separate buffers
    /// with separate pages: the pixel module reads the table through one and the
    /// data through the other, and one shared buffer made both read the table's
    /// page.
    windows: HashMap<u32, Window>,
    /// What the resolver settled on for the last drawing state that needed it:
    /// the table's page, the data page its record named, and the walk's numbers.
    resolved: Option<Resolved>,
    /// Whether the resolver runs. Off by default, so a window without it measures
    /// the fill that came before.
    resolver: bool,
    /// What the push constants say about the window and the title's user data.
    console: Console,
    /// The block every list's own console is built from, when the host filled
    /// the window at the frame boundary. A list's scan sets its own user data
    /// and bias, and without a seed it starts from zeros -- which is what wiped
    /// every fill before this field existed.
    seed: Option<Console>,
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
            depth_images: HashMap::new(),
            depth_scratch: HashMap::new(),
            pipelines: HashMap::new(),
            current: None,
            held: Vec::new(),
            batched: Vec::new(),
            batch_draws: 0,
            batch_lists: 0,
            batch_entries: 0,
            batch_targets: 0,
            tail: HashMap::new(),
            draws_by_target: HashMap::new(),
            draws_by_state_target: HashMap::new(),
            last_state_by_target: HashMap::new(),
            cleared: std::collections::HashSet::new(),
            recorded: false,
            uploaded: HashMap::new(),
            sampled_targets: HashMap::new(),
            sampled_target_binds: HashMap::new(),
            sampled_address: None,
            windows: HashMap::new(),
            resolved: None,
            resolver: std::env::var_os("VICTORY_RESOLVE").is_some(),
            console: Console::default(),
            seed: None,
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
        identify: Identify<'_>,
        read: Reader<'_>,
    ) -> Result<Report> {
        unsafe { self.begin(device)? };
        let report = unsafe { self.run_into(device, memory, list, resources, states, translate, stand_in, identify, read)? };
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
        self.tail.clear();
        self.draws_by_target.clear();
        self.draws_by_state_target.clear();
        self.last_state_by_target.clear();
        self.recorded = false;
        self.uploaded.clear();
        Ok(())
    }

    /// The guest page the last painting stage named, for the window's fill.
    pub fn sampled_page(&self) -> Option<u64> {
        self.sampled_address.map(|address| address & !0xFFFFu64)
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
        let page = 0u64.wrapping_sub(console.window_offset) & !0xFFFFu64;
        unsafe { self.set_window_for(device, memory, DATA_BINDING, page, console.window_offset, contents) }?;
        self.console = console;
        Ok(())
    }

    /// Fills one binding's window with `contents`, and records the page it holds and the bias that puts it at
    /// offset 0. The data binding's bias is what the module adds to every address it forms; the table binding's is
    /// zero, because the module indexes the table with plain dword offsets.
    ///
    /// # Safety
    ///
    /// The device is alive, and nothing that reads this window is in flight.
    pub unsafe fn set_window_for(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        binding: u32,
        page: u64,
        bias: u64,
        contents: &[u8],
    ) -> Result<()> {
        let (_, bytes) = unsafe { self.ensure_window(device, memory, binding)? };
        let length = (contents.len() as u64).min(bytes);
        let allocated = self.windows.get(&binding).expect("just made").memory;
        unsafe {
            let mapped = device.map_memory(allocated, 0, length, vk::MemoryMapFlags::empty())?;
            std::ptr::copy_nonoverlapping(contents.as_ptr(), mapped.cast::<u8>(), length as usize);
            device.unmap_memory(allocated);
        }
        if let Some(window) = self.windows.get_mut(&binding) {
            window.page = page;
            window.bias = bias;
        }
        // The block is pushed once per bound pipeline, so its bias is the data window's own: no binding can
        // silently borrow another's page.
        if binding == DATA_BINDING {
            self.console.window_offset = bias;
        }
        Ok(())
    }

    /// What the resolver settled on, as `(table page, data page)`, for the frame boundary to fill from.
    pub fn resolved_pages(&self) -> Option<(u64, u64)> {
        self.resolved.map(|resolved| (resolved.table_page, resolved.data_page))
    }

    /// The walk's own numbers -- the address it accepted, the slot and field it came from, and how many records it
    /// read to get there -- so the fill line says what the page is and not only where it went.
    pub fn resolved_detail(&self) -> Option<(u64, u64, u64, u32, u32, u32)> {
        self.resolved
            .map(|resolved| (resolved.table_page, resolved.data_page, resolved.address, resolved.slot, resolved.field, resolved.probes))
    }

    /// The page and bias each window currently holds, for the census line: a fill that landed on the wrong page is
    /// visible here rather than inferred from a black frame.
    pub fn windows(&self) -> impl Iterator<Item = (u32, u64, u64)> + '_ {
        self.windows.values().map(|window| (window.binding, window.page, window.bias))
    }

    /// Bytes of the window at `offset`, for an instrument a module wrote there
    /// rather than for anything the host put there. False when the window has
    /// not been made or the range does not fit.
    pub unsafe fn window_read(&mut self, device: &ash::Device, offset: u64, out: &mut [u8]) -> bool {
        let Some(window) = self.windows.get(&DATA_BINDING) else {
            return false;
        };
        let length = out.len() as u64;
        if length == 0 || offset.saturating_add(length) > window.bytes {
            return false;
        }
        // Mapped whole rather than at `offset`: the offset would have to honour
        // the driver's non-coherent atom size, and the mapping is one call.
        let mapped = unsafe {
            device.map_memory(window.memory, 0, window.bytes, vk::MemoryMapFlags::empty())
        };
        let Ok(mapped) = mapped else {
            return false;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                mapped.cast::<u8>().add(offset as usize),
                out.as_mut_ptr(),
                out.len(),
            );
            device.unmap_memory(window.memory);
        }
        true
    }

    /// Makes `console` the block every list's own console is built from, so a
    /// window filled at the frame boundary survives the per-list scan. `None`
    /// restores the old behaviour: every list starts from zeros.
    pub fn seed(&mut self, console: Option<Console>) {
        self.seed = console;
    }

    /// The chain-region probe: the eight addresses a probe module leaves in the
    /// window's first sixteen words, low and high halves, written by the first
    /// vertex of a draw. `None` until a probe module has written one.
    pub unsafe fn chain_probe(&mut self, device: &ash::Device) -> Option<[u64; 8]> {
        let window = self.windows.get(&DATA_BINDING)?;
        if window.bytes < 64 {
            return None;
        }
        let mapped = unsafe {
            device.map_memory(window.memory, 0, 64, vk::MemoryMapFlags::empty())
        }
        .ok()?;
        let mut bytes = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping(mapped.cast::<u8>(), bytes.as_mut_ptr(), 64);
            device.unmap_memory(window.memory);
        }
        if bytes.iter().all(|byte| *byte == 0) {
            return None;
        }
        let mut addresses = [0u64; 8];
        for (at, slot) in addresses.iter_mut().enumerate() {
            let low = u32::from_le_bytes(bytes[at * 8..at * 8 + 4].try_into().ok()?);
            let high = u32::from_le_bytes(bytes[at * 8 + 4..at * 8 + 8].try_into().ok()?);
            *slot = low as u64 | (high as u64) << 32;
        }
        Some(addresses)
    }

    /// Runs the painting stage's own table lookup on the host: the table page is the root buffer's region, the records
    /// are read out of guest memory, and the address a record names is the page the data binding has to hold.
    ///
    /// The key the module hashes is not decoded yet -- its words come from push constants and, at one call site, from
    /// the data binding itself -- so the walk reads every record in the table and accepts the first whose dword pair
    /// names an address this host recorded. That answers the same question without the key, and the record dump below
    /// is what the layout gets read from when a keyed walk is written.
    ///
    /// # Safety
    ///
    /// `read` must read guest memory this process owns, and `resources` what the loader reported.
    unsafe fn resolve_state(
        &mut self,
        key: u64,
        resources: &HashMap<u64, Resource>,
        root_cbv: Option<u64>,
        root_srv: Option<u64>,
        read: Reader<'_>,
    ) {
        if !self.resolver {
            return;
        }
        let Some(at) = root_cbv.or(root_srv) else {
            static NO_ROOT: AtomicU64 = AtomicU64::new(0);
            const CAP: u64 = 4;
            let seen = NO_ROOT.fetch_add(1, Ordering::Relaxed);
            if seen < CAP {
                tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    "resolve: the state binds a console window but names no root buffer, so there is no table page"
                );
            } else if seen == CAP {
                tracing::warn!(cap = CAP, "resolve: further no-root lines capped");
            }
            return;
        };
        let table_page = at & !0xFFFFu64;
        // The table is one 64 KiB window: 16 384 dwords, and an index past it is a read that failed rather than a
        // neighbour's record.
        const TABLE_DWORDS: u32 = 0x4000;
        let dword = |index: u32| -> Option<u32> {
            if index >= TABLE_DWORDS {
                return None;
            }
            let mut bytes = [0u8; 4];
            read(table_page + u64::from(index) * 4, &mut bytes).then(|| u32::from_le_bytes(bytes))
        };
        let plausible = |address: u64| containing(resources, address).is_some();
        let walk = crate::resolve::scan(dword, plausible);
        static RECORD_LINES: AtomicU64 = AtomicU64::new(0);
        const RECORD_CAP: u64 = 1;
        let dumped = RECORD_LINES.fetch_add(1, Ordering::Relaxed);
        if dumped < RECORD_CAP {
            match walk.first {
                Some(record) => tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    page = format_args!("0x{table_page:x}"),
                    dwords = %record
                        .iter()
                        .map(|word| format!("0x{word:08x}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    "resolve-record: slot 0 of the table, read from guest memory"
                ),
                None => tracing::warn!(
                    state = format_args!("0x{key:x}"),
                    page = format_args!("0x{table_page:x}"),
                    "resolve-record: slot 0 of the table is unreadable"
                ),
            }
        } else if dumped == RECORD_CAP {
            tracing::warn!(cap = RECORD_CAP, "resolve-record: further dumps capped");
        }
        let hit = walk.hit;
        let page = hit.map(|hit| hit.address & !0xFFFFu64);
        let in_page = hit
            .zip(page)
            .and_then(|(hit, page)| crate::resolve::window_offset(hit.address, page).map(|at| (at, page)));
        static WALK_LINES: AtomicU64 = AtomicU64::new(0);
        const WALK_CAP: u64 = 8;
        let said = WALK_LINES.fetch_add(1, Ordering::Relaxed);
        if said < WALK_CAP {
            tracing::warn!(
                state = format_args!("0x{key:x}"),
                table = format_args!("0x{table_page:x}"),
                mask = format_args!("0x{:x}", walk.mask),
                stop = walk.stop.as_str(),
                slots = walk.probes,
                slot = hit.map(|hit| hit.slot),
                field = hit.map(|hit| hit.field),
                address = hit.map(|hit| format!("0x{:x}", hit.address)),
                page = page.map(|page| format!("0x{page:x}")),
                offset = in_page.map(|(at, _)| format!("0x{at:x}")),
                "resolve: the table walk over the root buffer's page"
            );
        } else if said == WALK_CAP {
            tracing::warn!(cap = WALK_CAP, "resolve: further walk lines capped");
        }
        if let (Some(hit), Some((offset, page))) = (hit, in_page) {
            self.resolved = Some(Resolved {
                table_page,
                data_page: page,
                address: hit.address,
                slot: hit.slot,
                field: hit.field,
                probes: walk.probes,
            });
            tracing::warn!(
                state = format_args!("0x{key:x}"),
                table = format_args!("0x{table_page:x}"),
                data = format_args!("0x{page:x}"),
                bias = format_args!("0x{:x}", crate::resolve::bias(page)),
                offset = format_args!("0x{offset:x}"),
                "resolve: the window the painting stage reads is this page"
            );
        }
    }

    /// The window a module's memory binding points at, made once per binding: 64 KiB of zeros, so a shader that reads
    /// an address it has no business reading gets a zero rather than a fault.
    unsafe fn ensure_window(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        binding: u32,
    ) -> Result<(vk::Buffer, u64)> {
        if !self.windows.contains_key(&binding) {
            let bytes = WINDOW_BYTES;
            let create = vk::BufferCreateInfo::default()
                .size(bytes)
                .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            let buffer = unsafe { device.create_buffer(&create, None) }
                .context("creating a console window")?;
            let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
            let allocated = unsafe {
                super::image::allocate(
                    device,
                    memory,
                    needs,
                    vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                    "a console window",
                )?
            };
            unsafe { device.bind_buffer_memory(buffer, allocated, 0) }?;
            self.windows.insert(
                binding,
                Window {
                    buffer,
                    memory: allocated,
                    bytes,
                    binding,
                    page: 0,
                    bias: 0,
                },
            );
        }
        let window = self.windows.get(&binding).expect("just made");
        Ok((window.buffer, window.bytes))
    }

    /// Submits everything recorded since `begin`, waits for it, and frees what it
    /// borrowed from the title's memory.
    pub unsafe fn flush(&mut self, device: &ash::Device) -> Result<()> {
        self.batch_targets = self.batched.len() as u32;
        let filled = self.batch_targets;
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
                targets = filled,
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
        identify: Identify<'_>,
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
        // The depth view this list named, when one resolved (`VICTORY_DEPTH_ATTACH`).
        let mut depth_target: Option<u64> = None;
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
        let mut user_data = [0u32; 32];
        let mut root_srv: Option<u64> = None;
        let mut vertex_views: Vec<(u32, u64, u64, u64)> = Vec::new();
        let mut table: Option<u64> = None;
        let mut index_buffer: Option<(u64, u64, u32)> = None;

        for at in 0..list.len() {
            let slot = list.slots[at];
            let args = list.args[at];
            if (slot as usize) < SlotCounts::WIDTH {
                report.slots.count(slot, args[1]);
            } else {
                report.slots_other += 1;
            }
            match slot {
                slot::TARGETS => {
                    // `(NumRenderTargets, pRenderTargetDescriptors,
                    // RTsSingleHandleToDescriptorRange, pDepthStencil)` at index
                    // 1, because index 0 is the command list itself.
                    let count = (args[1] & 0xFFFF).min(8);
                    if args[4] != 0 {
                        // A label, not a refusal: this list still draws into its
                        // colour target below, and depth is simply not bound. The
                        // register is a handle by value now -- the loader reads it
                        // through the pointer the title passes at record time -- so
                        // a nonzero here is a real depth view, and the classes say
                        // which kind of view it was.
                        if let Some(resource) = report.depth(read, resources, args[4]) {
                            depth_target = Some(resource);
                        }
                        report.skip(
                            "target_depth",
                            slot::TARGETS,
                            "a depth attachment is bound; this host draws colour only",
                        );
                    }
                    // The loader copies this array while it is still the title's,
                    // at record time, and points argument 2 at the copy; the
                    // title's own pointer survives in argument 5. A frame later
                    // that memory holds other things -- in the window that found
                    // this, a code pointer and two addresses inside the very stack
                    // frame the array came from -- and reading it here is what
                    // left every target unrecorded. Both the copied handles and
                    // the `(kind, resource)` pairs resolved beside them live in
                    // the copy, so neither read below depends on the title's
                    // memory.
                    let provenance = args[5];
                    for index in 0..count {
                        let handle = read_u64(read, args[2] + index * 8);
                        let copied = match provenance {
                            0 => None,
                            _ => read_u32(read, args[2] + 64 + index * 16)
                                .zip(read_u64(read, args[2] + 72 + index * 16)),
                        };
                        let resource = match copied {
                            Some((4, resource)) if resource != 0 => {
                                report.targets_snapshotted += 1;
                                if let (Some(copied), Some(later)) = (handle, read_u64(read, provenance + index * 8))
                                    && copied != later
                                {
                                    report.targets_pointer_differs += 1;
                                }
                                resource
                            }
                            _ => {
                                report.targets_unsnapped += 1;
                                let Some(resource) = handle.and_then(|handle| view_resource(read, handle)) else {
                                    continue;
                                };
                                resource
                            }
                        };
                        let Some(entry) = resources.get(&resource).or_else(|| by_address(resources, resource)) else {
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
                            let view_readable = read(handle.unwrap_or(0), &mut view_bytes);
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
                                view = format_args!("0x{:x}", handle.unwrap_or(0)),
                                resource = format_args!("0x{resource:x}"),
                                known = resources.len(),
                                view_readable,
                                view_bytes = format_args!("{}", view_dwords.join(" ")),
                                described = format_args!("0x{described:x}"),
                                array = format_args!("0x{provenance:x}"),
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
                            report.skip(
                                "target_unrecorded",
                                slot,
                                format!("target 0x{resource:x} unrecorded"),
                            );
                            continue;
                        };
                        if entry.is_buffer() || entry.width() == 0 || entry.height() == 0 {
                            report.skip(
                                "target_not_texture",
                                slot,
                                format!("target 0x{resource:x} is not a texture"),
                            );
                            continue;
                        }
                        if count > 1 {
                            report.skip(
                                "target_multiple",
                                slot,
                                format!("{count} targets bound; this host draws into the first"),
                            );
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
                        && let Some(entry) = resources.get(&resource).or_else(|| by_address(resources, resource))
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
                slot::ROOT_32 => {
                    // SetGraphicsRoot32BitConstant(root, value, dest): the console's
                    // user data are these constants, and the console's shader reads
                    // them as s0..s31.
                    let dest = (args[3] as usize).min(31);
                    if let Some(word) = user_data.get_mut(dest) {
                        *word = args[2] as u32;
                    }
                }
                slot::ROOT_32S => {
                    // SetGraphicsRoot32BitConstants(root, count, src, dest): a run of
                    // dwords from the title's own memory into the same block.
                    let count = (args[2] as usize).min(32);
                    let dest = (args[4] as usize).min(31);
                    for at in 0..count {
                        if dest + at >= 32 {
                            break;
                        }
                        if let Some(word) = read_u64(read, args[3] + (at as u64) * 4) {
                            user_data[dest + at] = word as u32;
                        }
                    }
                }
                slot::ROOT_CBV => root_cbv = Some(args[2]),
                slot::ROOT_TABLE => table = Some(args[2]),
                slot::ROOT_SRV => root_srv = Some(args[2]),
                _ => {}
            }
        }

        // The console block for this list: the title's own 32-bit constants, and a
        // window bias that maps the console window into the 64 KiB binding. The
        // bias is the negative of the root buffer's region start, so a console
        // address in that region lands inside the window.
        {
            let mut console = self.seed.unwrap_or_default();
            console.user_data = user_data;
            // With the resolver on, the bias is the resolved page's own and the
            // root buffer's region is only the fallback: the page the walk named
            // is the one the module's arithmetic reads, and re-deriving it from
            // the root buffer here would overwrite the answer with a guess.
            if self.resolved.is_none()
                && let Some(address) = root_cbv
            {
                console.window_offset = 0u64.wrapping_sub(address & !0xFFFFu64);
            }
            self.console = console;
        }
        static STAGE: AtomicU64 = AtomicU64::new(0);
        let stage = |name: &str, detail: u64| {
            let count = STAGE.fetch_add(1, Ordering::Relaxed);
            if count < 16 {
                tracing::info!(step = name, detail = format_args!("0x{detail:x}"), "the title's list is at");
            }
        };
        stage("planned", list.len() as u64);
        // Every draw the list recorded, before any guard runs: the census's
        // denominator, so a list that never reached a target still contributes
        // its draws to the total they were refused from.
        report.draws_recorded = draws.len() as u32;
        let Some((resource, extent)) = target else {
            // Every draw this list recorded goes with it: the drains used to
            // count the refusal as one skipped command and lose the draws, so a
            // frame whose lists all missed their target read as a frame that
            // drew nothing.
            report.refusals.no_target = draws.len() as u32;
            report.skip("target_none", slot::TARGETS, "no render target this host can bind");
            return Ok(report);
        };
        report.extent = Some(extent);
        report.target_resource = Some(resource);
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
                    None => {
                        // The handle a draw names beside every handle the host has, once,
                        // because the whole open question is whether these two are the
                        // same identity: 14,073 draws were counted both `no_pipeline` and
                        // `state_unrecorded` while the loader had registered the state and
                        // logged the record. One line, bounded, naming both sides.
                        static NAMED: AtomicU64 = AtomicU64::new(0);
                        if NAMED.fetch_add(1, Ordering::Relaxed) < 3 {
                            let registered: Vec<String> = states
                                .keys()
                                .take(8)
                                .map(|handle| format!("0x{handle:x}"))
                                .collect();
                            tracing::warn!(
                                drawn = format_args!("0x{key:x}"),
                                registered = %registered.join(","),
                                count = states.len(),
                                "a draw names a pipeline state the host did not record, beside the ones it did"
                            );
                        }
                        report.skip(
                            "state_unrecorded",
                            slot::PIPELINE,
                            format!("state 0x{key:x} unrecorded"),
                        )
                    }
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
                                identify,
                                read,
                                true,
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
                                // A record's programs are bound from the bake by
                                // their identity block, and the driver can still
                                // refuse the pipeline they make. That must not cost
                                // the state the picture it already had: build it
                                // again with this host's stand-ins, which is what
                                // these states drew with before the bake could name
                                // them, and say which picture is on screen.
                                let record_form = pipeline.bytes.len() == 0x248
                                    && !pipeline.bytes.starts_with(b"DXBC");
                                if record_form
                                    && let Ok(made) = unsafe {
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
                                            identify,
                                            read,
                                            false,
                                        )
                                    }
                                {
                                    tracing::warn!(
                                        state = format_args!("0x{key:x}"),
                                        error = format_args!("{error:#}"),
                                        "the title's pipeline made from its own programs was refused; drawing its stand-in"
                                    );
                                    self.pipelines.insert(key, made);
                                    continue;
                                }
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
                                report.failed_states.push(key);
                                report.skip(
                                    "state_unbuildable",
                                    slot::PIPELINE,
                                    format!("state 0x{key:x}: {error:#}"),
                                );
                            }
                        }
                    }
                }
        }

        // Record into the command buffer `begin` opened.
        stage("recording", draws.len() as u64);

        // A D3D12 list clears a target only when it recorded a clear, and this
        // host cleared on every list that reached one: the last list to touch a
        // target then wiped what the frame had drawn into it. In window135 that
        // was 37,719 lists cleared against 14,734 the title asked for, and the
        // presented target ended the frame on a clear in 3,729 frames and on a
        // draw in four. The one clear this host still owes is the first: a Vulkan
        // image nothing has written holds undefined contents.
        let first_touch = !self.cleared.contains(&resource);
        let forced = test_clear();
        if clear.is_some() || first_touch || forced.is_some() {
            let colour = forced.or(clear).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            if clear.is_some() {
                report.clears += 1;
            }
            report.cleared = true;
            self.cleared.insert(resource);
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
        }
        report.clear_recorded = clear.is_some();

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
                report.refusals.no_state += 1;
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
                report.refusals.no_pipeline += 1;
                match report.refused_states.iter_mut().find(|(state, _)| *state == key) {
                    Some((_, count)) => *count += 1,
                    None => report.refused_states.push((key, 1)),
                }
                continue;
            }
            // One framebuffer per (pipeline, target) and kept: a frame's lists
            // revisit the same targets hundreds of times, and a framebuffer that
            // is created and not kept is a framebuffer that is never destroyed.
            // That leak exhausted host memory once the drain started taking a
            // hundred lists a frame instead of one.
            // `VICTORY_DEPTH_ATTACH=1`: the list's depth attachment, and a
            // framebuffer key that carries it -- two lists that differ only in
            // depth must not share the one built for the other.
            let depth_view = if depth_attach() {
                Some(
                    unsafe { self.depth_view_for(device, memory, depth_target, extent) }
                        .context("binding the list's depth view")?,
                )
            } else {
                None
            };
            let target_view = vk::Handle::as_raw(view);
            let framebuffer_key = match depth_view {
                Some(depth) => target_view ^ vk::Handle::as_raw(depth).rotate_left(17),
                None => target_view,
            };
            let framebuffer = match self
                .pipelines
                .get(&key)
                .and_then(|built| built.framebuffers.get(&framebuffer_key).copied())
            {
                Some(framebuffer) => framebuffer,
                None => {
                    let pass = self.pipelines[&key].pass;
                    let attachment_list: Vec<vk::ImageView> = match depth_view {
                        Some(depth) => vec![view, depth],
                        None => vec![view],
                    };
                    let create = vk::FramebufferCreateInfo::default()
                        .render_pass(pass)
                        .attachments(&attachment_list)
                        .width(extent.width)
                        .height(extent.height)
                        .layers(1);
                    let made = unsafe { device.create_framebuffer(&create, None) }
                        .context("framebuffering the title's target")?;
                    if let Some(built) = self.pipelines.get_mut(&key) {
                        built.framebuffers.insert(framebuffer_key, made);
                    }
                    made
                }
            };
            let made = &self.pipelines[&key];
            // A pass whose depth attachment clears must be given a clear value for
            // every attachment up to it: a CLEAR load op with no clear values is
            // undefined behaviour, and on this driver it hung the render thread on
            // the first frame that carried one.
            let clear_values = [
                vk::ClearValue {
                    color: vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] },
                },
                vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                },
            ];
            let clear_slice: &[vk::ClearValue] = match depth_view {
                Some(_) => &clear_values,
                None => &[],
            };
            let pass_begin = vk::RenderPassBeginInfo::default()
                .render_pass(made.pass)
                .framebuffer(framebuffer)
                .render_area(area)
                .clear_values(clear_slice);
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
                        // The push block, once per distinct base: the module's own
                        // base is in it, so the line says what the shader adds
                        // without a disassembly, and the hex says whether the rest
                        // of the block is what the console expects.
                        {
                            static SAID: AtomicU64 = AtomicU64::new(0);
                            static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
                            let base = (block[152] as u64)
                                | ((block[153] as u64) << 8)
                                | ((block[154] as u64) << 16)
                                | ((block[155] as u64) << 24)
                                | ((block[156] as u64) << 32)
                                | ((block[157] as u64) << 40)
                                | ((block[158] as u64) << 48)
                                | ((block[159] as u64) << 56);
                            if LAST.swap(base, Ordering::Relaxed) != base
                                && SAID.fetch_add(1, Ordering::Relaxed) < 8
                            {
                                let hex: String = block
                                    .iter()
                                    .map(|byte| format!("{byte:02x}"))
                                    .collect();
                                tracing::warn!(
                                    state = format_args!("0x{key:x}"),
                                    base = format_args!("0x{base:x}"),
                                    heap = format_args!("0x{:x}", self.console.window_offset),
                                    va = format_args!(
                                        "0x{:x}",
                                        (self.console.user_data[8] as u64)
                                            | ((self.console.user_data[9] as u64) << 32)
                                    ),
                                    block = %hex,
                                    "base-source=push-constant-152"
                                );
                            }
                        }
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
            if pending.parameters[0] == 0 || (pending.indexed && index.is_none()) {
                // A GPU accepts this and draws nothing. Counted apart: a draw that
                // ran and a draw that covered no pixels are different answers.
                report.refusals.zero_count += 1;
            }
            report.draws += 1;
        }
        unsafe {
            if open.is_some() {
                device.cmd_end_render_pass(self.command);
            }
        }
        // What the target is left holding when this list is done: the clear runs
        // before the draws, so a list that issued one leaves a draw on top, and a
        // list that issued none leaves the clear. A frame's targets end whatever
        // the last list to touch them left.
        self.tail.insert(resource, report.draws > 0);
        *self.draws_by_target.entry(resource).or_default() += report.draws;
        if report.draws > 0 {
            let state = bound.unwrap_or(0);
            *self
                .draws_by_state_target
                .entry((state, resource))
                .or_default() += report.draws;
            self.last_state_by_target.insert(resource, state);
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

    /// What each target this frame recorded into is left holding: `true` when
    /// the last command on it was a draw, `false` when it was the clear.
    pub fn target_tail(&self) -> &HashMap<u64, bool> {
        &self.tail
    }

    /// The draws this frame issued into each target.
    pub fn draws_by_target(&self) -> &HashMap<u64, u32> {
        &self.draws_by_target
    }

    /// The draws each pipeline state issued into each target, this frame.
    pub fn draws_by_state_target(&self) -> &HashMap<(u64, u64), u32> {
        &self.draws_by_state_target
    }

    /// The state whose draw was the last into each target this frame.
    pub fn last_state_by_target(&self) -> &HashMap<u64, u64> {
        &self.last_state_by_target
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
        // A set built before this resource was a target holds the upload of its
        // empty bytes; point it at the image the port now draws into.
        unsafe { self.rebind_sampled(device, resource) };
        Ok(())
    }

    /// The depth image for one list, when `VICTORY_DEPTH_ATTACH=1`: the title's
    /// own view when the list named one that resolved, the frame's own image at
    /// the same extent when it named none or named one of another size. Kept, per
    /// resource and per extent, so a frame does not create one per list.
    ///
    /// # Safety
    ///
    /// The device must be alive and this executor must not be recording.
    unsafe fn depth_view_for(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        resource: Option<u64>,
        extent: vk::Extent2D,
    ) -> Result<vk::ImageView> {
        if let Some(resource) = resource
            && let Some(target) = self.depth_images.get(&resource)
            && target.extent == extent
        {
            return Ok(target.image.view);
        }
        if let Some(resource) = resource
            && !self.depth_images.contains_key(&resource)
        {
            let image = unsafe { Image::depth(device, memory, vk::Format::D32_SFLOAT, extent) }
                .with_context(|| format!("making a depth image for 0x{resource:x}"))?;
            let view = image.view;
            self.depth_images.insert(
                resource,
                Target {
                    image,
                    extent,
                    layout: vk::ImageLayout::UNDEFINED,
                    format: vk::Format::D32_SFLOAT,
                },
            );
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 6 {
                tracing::info!(
                    resource = format_args!("0x{resource:x}"),
                    extent = format_args!("{}x{}", extent.width, extent.height),
                    "a depth view the title named is attached"
                );
            }
            return Ok(view);
        }
        if let Some(target) = self.depth_scratch.get(&(extent.width, extent.height)) {
            return Ok(target.image.view);
        }
        let image = unsafe { Image::depth(device, memory, vk::Format::D32_SFLOAT, extent) }
            .context("making the frame's own depth image")?;
        let view = image.view;
        self.depth_scratch.insert(
            (extent.width, extent.height),
            Target {
                image,
                extent,
                layout: vk::ImageLayout::UNDEFINED,
                format: vk::Format::D32_SFLOAT,
            },
        );
        Ok(view)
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
        identify: Identify<'_>,
        read: Reader<'_>,
        record_programs: bool,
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
        // The record is turned into a description before anything reads a field: the
        // rest of this function only knows how to read a 0x248 description, and a
        // 72-byte buffer indexed at 0x08/0x18 is an over-read of adjacent heap — which
        // is exactly how this record was misread as one for a week.
        let record_bytes;
        let was_record = pipeline.kind == PipelineKind::Record;
        let description: &[u8] = if was_record {
            record_bytes = record_description(description, read, key);
            &record_bytes
        } else {
            description
        };
        let form = if was_record {
            Shape::Description
        } else {
            shape(description.len(), pipeline.kind)
        };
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
        let mut elements = state.elements();
        // A record's description carries no D3D12 input layout: the payload's
        // `+0x1E4`/`+0x1EC` are zero, and the vertex stage whose program came
        // from the payload would be fed nothing. The layout is in the payload
        // too, beside the programs, and this is the slice that names it.
        let identity_on = std::env::var("VICTORY_RECORD_IDENTITY")
            .map(|value| value != "0")
            .unwrap_or(true);
        if elements.is_empty() && description.len() == 0x248 && identity_on {
            for index in 0..13usize {
                let at = state.quad(0x08 + index * 16);
                let len = state.quad(0x10 + index * 16);
                if at <= 0x10000 || len == 0 || len > 0x100_000 {
                    continue;
                }
                let mut block = [0u8; 24];
                if !read(at, &mut block) || identify(&block).is_some() {
                    // A program slice, not the declaration: its identity block
                    // has a baked module, and its `+0x4C` is code.
                    continue;
                }
                let mut blob = vec![0u8; len as usize];
                if !read(at, &mut blob) {
                    continue;
                }
                let Some(named) = declaration(&blob) else {
                    continue;
                };
                static LAYOUT: AtomicU64 = AtomicU64::new(0);
                if LAYOUT.fetch_add(1, Ordering::Relaxed) < 4 {
                    tracing::info!(
                        state = format_args!("0x{key:x}"),
                        index,
                        len,
                        elements = named.len(),
                        named = %named
                            .iter()
                            .map(|(format, slot, offset, _)| format!("fmt{format}/slot{slot}/+{offset}"))
                            .collect::<Vec<_>>()
                            .join(" "),
                        "the record's own input declaration, from the payload"
                    );
                }
                elements = named;
                break;
            }
        }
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
            // `DXGI_FORMAT_UNKNOWN` consumes no vertex data in a D3D12 input
            // layout: it holds a place in the element list without feeding the
            // shader. Vulkan has no such attribute, so it contributes nothing
            // here; the element keeps its index, because a D3D12 shader reads
            // locations by index. Logged, because a skipped element that was
            // really a mis-read pointer would otherwise be silent.
            if *format == 0 {
                static SKIPPED: AtomicU64 = AtomicU64::new(0);
                if SKIPPED.fetch_add(1, Ordering::Relaxed) < 4 {
                    tracing::warn!(
                        index,
                        slot,
                        offset,
                        elements = elements.len(),
                        "an input element has format 0 (DXGI_FORMAT_UNKNOWN): it feeds no attribute"
                    );
                }
                continue;
            }
            let Some(vk_format) = format_of(*format) else {
                bail!("input element {index} of its vertex stage has format {format}, which has no Vulkan form here");
            };
            if !bindings.iter().any(|binding| binding.binding == *slot) {
                // A list that never bound slot N cannot describe a binding for it,
                // and the pipeline build is the wrong place to refuse the draw: the
                // same state is drawn by lists that do bind it. Skip the attribute
                // and say so -- a state whose program translates and then reads a
                // missing attribute renders wrong, and this line is how that shows.
                static UNBOUND: AtomicU64 = AtomicU64::new(0);
                if UNBOUND.fetch_add(1, Ordering::Relaxed) < 4 {
                    tracing::warn!(
                        index,
                        slot,
                        elements = elements.len(),
                        "an input element reads a slot this list bound no buffer at: it feeds no attribute"
                    );
                }
                continue;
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
        // For the states created from the title's cached record, the two slots
        // above are not its programs: the payload's pairs are shader objects, and
        // for exactly these states the pair at +0x08/+0x18 holds signature
        // metadata. The program objects are found by content, not by index: each
        // begins with the 24 bytes that end the `FSSM` header of the container it
        // was compiled from, and that block names exactly one container in the
        // title's shader database, so the bake files the container's module under
        // the block. Walk the record's own {pointer, length} pairs and take the
        // first module of each stage; the pairs are the payload's own order, and a
        // payload read past its end spills into its neighbour, whose programs come
        // after its own.
        let mut vertex_baked: Option<(Vec<u32>, String)> = None;
        let mut pixel_baked: Option<(Vec<u32>, String)> = None;
        let mut vertex_slice: Option<usize> = None;
        let mut pixel_slice: Option<usize> = None;
        // `VICTORY_RECORD_IDENTITY=0` turns the identity lookup off, so the
        // picture a record state drew before the bake could name it is one run
        // away without a rebuild. On by default.
        let identity_on = std::env::var("VICTORY_RECORD_IDENTITY")
            .map(|value| value != "0")
            .unwrap_or(true);
        if record_programs
            && identity_on
            && !(vertex.starts_with(b"DXBC") && pixel.starts_with(b"DXBC"))
        {
            for index in 0..13usize {
                if vertex_baked.is_some() && pixel_baked.is_some() {
                    break;
                }
                let at = state.quad(0x08 + index * 16);
                let len = state.quad(0x10 + index * 16);
                if at <= 0x10000 || len == 0 || len > 0x100_000 {
                    continue;
                }
                let mut block = [0u8; 24];
                if !read(at, &mut block) {
                    continue;
                }
                let Some((is_vertex, words, entry)) = identify(&block) else {
                    continue;
                };
                // `VICTORY_RECORD_HALF=vertex|pixel` binds the identity module for
                // that stage only and leaves the other on this host's stand-in, so
                // one run says which of the two the driver refuses.
                let wanted = match std::env::var("VICTORY_RECORD_HALF").as_deref() {
                    Ok("vertex") => is_vertex,
                    Ok("pixel") => !is_vertex,
                    _ => true,
                };
                if !wanted {
                    continue;
                }
                static SLICED: AtomicU64 = AtomicU64::new(0);
                if SLICED.fetch_add(1, Ordering::Relaxed) < 8 {
                    // The identity block itself and the size of the module it resolved to:
                    // without the block hex the container behind a stage is an inference from
                    // word counts, and with it the line is a measurement.
                    let block_hex: String =
                        block.iter().map(|byte| format!("{byte:02x}")).collect();
                    tracing::info!(
                        state = format_args!("0x{key:x}"),
                        index,
                        at = format_args!("0x{at:x}"),
                        len,
                        stage = if is_vertex { "vertex" } else { "pixel" },
                        identity = %block_hex,
                        words = words.len(),
                        entry = %entry,
                        "a program slice of the record, bound from the bake by its identity block"
                    );
                }
                if is_vertex {
                    if vertex_baked.is_none() {
                        vertex_baked = Some((words, entry));
                        vertex_slice = Some(index);
                    }
                } else if pixel_baked.is_none() {
                    pixel_baked = Some((words, entry));
                    pixel_slice = Some(index);
                }
            }
        }
        dump_stages(key, description, read, [("vertex", vertex_at, vertex_len), ("pixel", pixel_at, pixel_len)]);
        // A state whose programs the bake does not hold and the DXIL path cannot
        // read is drawn with a stand-in this host assembles: flat colour per state,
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
        let vertex_from_bake = vertex_baked.is_some();
        let pixel_from_bake = pixel_baked.is_some();
        let (vertex_words, vertex_entry) = match vertex_baked {
            Some(pair) => pair,
            None => match translate(vertex) {
                Ok(pair) => pair,
                Err(_) if stripped(vertex) || !translatable(vertex) => standing(true)?,
                Err(error) => return Err(error).context("translating the vertex stage"),
            },
        };
        let (pixel_words, pixel_entry) = match pixel_baked {
            Some(pair) => pair,
            None => match translate(pixel) {
                Ok(pair) => pair,
                Err(_) if stripped(pixel) || !translatable(pixel) => standing(false)?,
                Err(error) => return Err(error).context("translating the pixel stage"),
            },
        };

        // `VICTORY_DUMP_MODULES=<dir>`: the modules this state resolved to, exactly as the driver
        // was given them. A cross needs the record's own two and a working state's two, and this is
        // how they leave a boot.
        if let Ok(dir) = std::env::var("VICTORY_DUMP_MODULES") {
            static DUMPED: AtomicU64 = AtomicU64::new(0);
            if DUMPED.fetch_add(1, Ordering::Relaxed) < 12 {
                let write = |suffix: &str, words: &[u32]| {
                    let mut bytes = Vec::with_capacity(words.len() * 4);
                    for word in words {
                        bytes.extend_from_slice(&word.to_le_bytes());
                    }
                    let path = std::path::Path::new(&dir).join(format!("{suffix}-{key:016x}.spv"));
                    // The first modules a state resolves to are the ones worth having: the state
                    // is rebuilt with a stand-in after a refusal, and that second pair must not
                    // overwrite the record's own.
                    if path.exists() {
                        return;
                    }
                    if let Err(error) = std::fs::write(&path, &bytes) {
                        tracing::warn!(path = %path.display(), error = %error, "could not write a module");
                    } else {
                        tracing::warn!(path = %path.display(), words = words.len(), "wrote a module");
                    }
                };
                write("vertex", &vertex_words);
                write("pixel", &pixel_words);
            }
        }

        let vertex_entry_name = vertex_entry.clone();
        let pixel_entry_name = pixel_entry.clone();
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
        // A state that binds both the table (`b2`) and the data (`b31`) is the painting stage the fill has to follow:
        // its table page names the page its data binding reads, and only the module's own arithmetic knows which.
        let binds = |binding: u32| {
            layouts
                .sets
                .iter()
                .any(|set| set.bindings.iter().any(|entry| entry.binding == binding))
        };
        if binds(TABLE_BINDING) && binds(DATA_BINDING) {
            unsafe { self.resolve_state(key, resources, root_cbv, root_srv, read) };
        }
        // The descriptors the two programs name, once per few states: a pipeline
        // the driver refuses with a generic error is usually a layout that does
        // not agree with the module, and this is the side of the comparison the
        // host owns.
        static NAMED: AtomicU64 = AtomicU64::new(0);
        if NAMED.fetch_add(1, Ordering::Relaxed) < 4 {
            let describe = |module: &super::reflect::Module| -> String {
                module
                    .bindings
                    .iter()
                    .map(|binding| {
                        format!(
                            "s{}/b{}/{:?}/x{}",
                            binding.set, binding.binding, binding.kind, binding.count
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            };
            tracing::info!(
                state = format_args!("0x{key:x}"),
                vertex = %describe(&reflections[0]),
                pixel = %describe(&reflections[1]),
                vertex_push = reflections[0].push_constants,
                pixel_push = reflections[1].push_constants,
                "the descriptors the state's own programs name"
            );
        }

        // The title's own fixed state, from the numbers its description holds.
        // One attachment, because the framebuffer this host builds for the list
        // has the one target it bound: a state that names four colour targets
        // gets a pass of one, and the log says so. A pass with as many
        // attachments as the state names is the next step for the G-buffer
        // lists, and it is not this one.
        let declared: Vec<vk::Format> = (0..state.targets().min(1))
            .filter_map(|index| format_of(state.target_format(index)))
            .collect();
        // The pipeline is used with the attachment the list bound, and Vulkan
        // requires the two formats to agree: when the description's own format
        // is one this host cannot map (or it names no target), the attachment
        // that is actually bound is the only format that can decide. The value
        // the description carried is logged rather than dropped, because a
        // disagreement here is either a layout this host reads wrong or a title
        // that names a format it does not bind.
        let formats: Vec<vk::Format> = if declared.is_empty() {
            let bound = self
                .current
                .and_then(|(resource, _)| self.targets.get(&resource))
                .map(|target| target.format);
            let Some(bound) = bound else {
                bail!("its targets are not a format this host can make, and no target is bound");
            };
            static UNMAPPED: AtomicU64 = AtomicU64::new(0);
            if UNMAPPED.fetch_add(1, Ordering::Relaxed) < 4 {
                tracing::warn!(
                    key = format_args!("0x{key:x}"),
                    declared_targets = state.targets(),
                    declared_format = state.target_format(0),
                    bound = ?bound,
                    "the state names no target format this host maps; the bound attachment decides"
                );
            }
            vec![bound]
        } else {
            declared
        };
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
        // `VICTORY_DEPTH_ATTACH=1`: the pass declares a depth attachment, so a
        // state that depth-tests runs with the state the title asked for instead
        // of having the test turned off. Without the switch the colour-only pass
        // is what it was, and the block below is the reason it exists.
        let depth_format = if depth_attach() {
            pipeline_state.depth_format = Some(vk::Format::D32_SFLOAT);
            static PASS: AtomicU64 = AtomicU64::new(0);
            if PASS.fetch_add(1, Ordering::Relaxed) < 3 {
                tracing::info!(attachments = "colour,depth", "the pass this host builds");
            }
            Some(vk::Format::D32_SFLOAT)
        } else {
            None
        };
        let asked = pipeline::Depth::d3d12(state.depth()).unwrap_or(pipeline_state.depth);
        if depth_format.is_none() && (asked.test || asked.write) {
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

        let mut attachments: Vec<vk::AttachmentDescription> = formats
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
        let references: Vec<vk::AttachmentReference> = (0..formats.len())
            .map(|index| {
                vk::AttachmentReference::default()
                    .attachment(index as u32)
                    .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            })
            .collect();
        // The depth attachment and the subpass reference to it. Cleared at pass
        // begin: `ClearDepthStencilView` (slot 51) is still unimplemented here, so
        // the title's own clear value never reaches this pass.
        let depth_reference = vk::AttachmentReference::default()
            .attachment(formats.len() as u32)
            .layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
        if let Some(format) = depth_format {
            attachments.push(
                vk::AttachmentDescription::default()
                    .format(format)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
                    .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
                    .initial_layout(vk::ImageLayout::UNDEFINED)
                    .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
            );
        }
        let mut subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&references);
        if depth_format.is_some() {
            subpass = subpass.depth_stencil_attachment(&depth_reference);
        }
        let pass_create = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(std::slice::from_ref(&subpass));
        let pass = unsafe { device.create_render_pass(&pass_create, None) }
            .context("creating the title's pass")?;

        let target = Pass::pass(pass, layouts.pipeline);
        // The side-by-side the two camps asked for: one line for every state this host builds,
        // in one format, carrying each field a driver looks at when it refuses a pipeline with a
        // generic error. A state that builds and one that does not can then be compared field by
        // field instead of inferred from what each attempt logged on its own.
        static SIDED: AtomicU64 = AtomicU64::new(0);
        if SIDED.fetch_add(1, Ordering::Relaxed) < 6 {
            let blend = pipeline_state.targets.first().map(|target| target.blend);
            let write = pipeline_state.targets.first().map(|target| target.write);
            let strides: Vec<u32> = input
                .as_ref()
                .map(|input| input.bindings.iter().map(|binding| binding.stride).collect())
                .unwrap_or_default();
            tracing::info!(
                state = format_args!("0x{key:x}"),
                bytes = pipeline.bytes.len(),
                record = pipeline.bytes.len() == 0x248 && !pipeline.bytes.starts_with(b"DXBC"),
                vertex_from_bake,
                pixel_from_bake,
                vertex_entry = %vertex_entry_name,
                pixel_entry = %pixel_entry_name,
                vertex_words = vertex_words.len(),
                pixel_words = pixel_words.len(),
                // The module's own SPIR-V version beside the instance's API version: a 1.5 module on a
                // 1.1 instance is invalid usage and a driver answers it with VK_ERROR_UNKNOWN.
                vertex_spirv = %format!("{}.{}", (vertex_words[1] >> 16) & 0xff, (vertex_words[1] >> 8) & 0xff),
                pixel_spirv = %format!("{}.{}", (pixel_words[1] >> 16) & 0xff, (pixel_words[1] >> 8) & 0xff),
                render_targets = pipeline_state.targets.len(),
                formats = ?formats,
                samples = ?pipeline_state.samples,
                depth_format = ?pipeline_state.depth_format,
                depth_test = pipeline_state.depth.test,
                depth_write = pipeline_state.depth.write,
                depth_compare = ?pipeline_state.depth.compare,
                polygon = ?pipeline_state.raster.fill,
                cull = ?pipeline_state.raster.cull,
                front_face = ?pipeline_state.raster.front_face,
                depth_clip = pipeline_state.raster.depth_clip,
                topology = ?pipeline_state.topology,
                blend_enable = ?blend.map(|blend| blend.enable),
                blend_src = ?blend.map(|blend| blend.source_colour),
                blend_dst = ?blend.map(|blend| blend.destination_colour),
                blend_write = ?write,
                push_constants = layouts.push_constants,
                sets = layouts.sets.len(),
                set_bindings = %layouts
                    .sets
                    .iter()
                    .map(|set| set.bindings.len().to_string())
                    .collect::<Vec<_>>()
                    .join(","),
                vertex_bindings = ?input.as_ref().map(|input| input.bindings.len()),
                vertex_attributes = ?input.as_ref().map(|input| input.attributes.len()),
                strides = ?strides,
                "the construction this state's pipeline is built from"
            );
        }
        fn rebuild<'a>(source: &pipeline::VertexInput<'a>) -> pipeline::VertexInput<'a> {
            pipeline::VertexInput {
                bindings: source.bindings,
                attributes: source.attributes,
            }
        }
        fn input_for<'a>(
            which: &Option<pipeline::VertexInput<'a>>,
        ) -> Option<pipeline::VertexInput<'a>> {
            which.as_ref().map(rebuild)
        }
        let created = unsafe {
            pipeline::create(
                device,
                &Graphics {
                    target: &target,
                    state: &pipeline_state,
                    vertex: &vertex_stage,
                    fragment: &pixel_stage,
                    input: input_for(&input),
                },
            )
        };
        // The stages live until both arms are done: the variant run hands fresh modules to the driver
        // while these are still valid, and the crash XBOX-23 found was a module destroyed before a
        // second create.
        let pipeline = match created {
            Ok(pipeline) => pipeline,
            Err(error) => {
                if std::env::var_os("VICTORY_PIPELINE_VARIANTS").is_some() {
                    unsafe {
                        try_variants(
                            device,
                            pass,
                            &pipeline_state,
                            input.as_ref(),
                            stand_in,
                            colour,
                            key,
                        )
                    }
                }
                if std::env::var_os("VICTORY_PIPELINE_CROSS").is_some() {
                    unsafe {
                        try_cross(device, pass, &pipeline_state, input.as_ref(), key)
                    }
                }
                unsafe {
                    vertex_stage.destroy(device);
                    pixel_stage.destroy(device);
                    device.destroy_render_pass(pass, None);
                }
                return Err(error).context("creating the title's pipeline");
            }
        };
        unsafe {
            vertex_stage.destroy(device);
            pixel_stage.destroy(device);
        }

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
        let mut sampled: Vec<(u32, u32, u64, vk::DescriptorType)> = Vec::new();
        // Which sampled slot of this set is being filled, so a root descriptor
        // table is read in the order the set names its textures.
        let mut sampled_at = 0usize;
        for (index, set) in sets.iter().enumerate() {
            let _ = set;
            // What the layout this host built actually holds, for the first few
            // builds: a slot that stays unwritten has to be told apart from a
            // slot that was never in the layout at all.
            static FILLING: AtomicU64 = AtomicU64::new(0);
            for binding in layouts.set(index) {
                if FILLING.fetch_add(1, Ordering::Relaxed) < 24 {
                    tracing::warn!(
                        state = format!("0x{key:x}"),
                        set = index,
                        binding = binding.binding,
                        kind = ?binding.kind,
                        count = binding.count,
                        "filling a descriptor"
                    );
                }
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
                        // A console module's memory binding: its own window, and
                        // nothing per draw. This is the one place a shader's
                        // addresses come from, so a host that binds it here has
                        // the whole memory model for the title's own code --
                        // and each binding gets its own buffer, because the
                        // painting stage's `b2` and `b31` hold different pages.
                        let (buffer, bytes) = unsafe { self.ensure_window(device, memory, binding.binding)? };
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
                        let ordinal = sampled_at;
                        sampled_at += 1;
                        // A root SRV first, but only when it names something a
                        // shader can sample: the frame-painting list's root view
                        // lands inside the arena that the descriptor heap's span
                        // overlaps, which is a buffer and not a texture, and
                        // stopping there skipped the table that holds the real
                        // one. A buffer falls through to the table.
                        let named = match (root_srv, table) {
                            (Some(address), table_handle) => containing_id(resources, address)
                                .filter(|(_, entry)| !entry.is_buffer())
                                .or_else(|| {
                                    table_handle
                                        .and_then(|handle| table_texture(read, resources, handle, ordinal))
                                }),
                            (None, Some(handle)) => table_texture(read, resources, handle, ordinal),
                            _ => None,
                        };
                        let Some((resource, entry)) = named else {
                            static NAMED_NOTHING: AtomicU64 = AtomicU64::new(0);
                            if NAMED_NOTHING.fetch_add(1, Ordering::Relaxed) < 8 {
                                tracing::warn!(
                                    state = format!("0x{key:x}"),
                                    ordinal,
                                    root_srv = ?root_srv,
                                    table = ?table,
                                    "srv-named-nothing: this sampled slot was left unwritten"
                                );
                            }
                            continue;
                        };
                        if entry.is_buffer() {
                            continue;
                        }
                        if entry.address != 0 && self.sampled_address.is_none() {
                            self.sampled_address = Some(entry.address);
                            tracing::warn!(
                                resource = format!("0x{resource:x}"),
                                address = format!("0x{:x}", entry.address),
                                page = format!("0x{:x}", entry.address & !0xFFFFu64),
                                "sampled-page: the window follows the stage that paints"
                            );
                        }
                        // A resource this frame has drawn into is sampled from the
                        // port's own image; anything else keeps the upload.
                        if let Some((view, sampler)) =
                            unsafe { self.sampled_target(device, resource, entry) }
                        {
                            image_infos.push(
                                vk::DescriptorImageInfo::default()
                                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                                    .image_view(view)
                                    .sampler(sampler),
                            );
                            kinds.push((index, binding.binding, binding.kind.descriptor_type()));
                            sampled.push((
                                index as u32,
                                binding.binding,
                                resource,
                                binding.kind.descriptor_type(),
                            ));
                            continue;
                        }
                        static UPLOADED: AtomicU64 = AtomicU64::new(0);
                        if UPLOADED.fetch_add(1, Ordering::Relaxed) < 8 {
                            tracing::info!(
                                resource = format!("0x{resource:x}"),
                                is_target = self.targets.contains_key(&resource),
                                format = entry.format(),
                                extent = format!("{}x{}", entry.width(), entry.height()),
                                "srv-uploaded-from-title"
                            );
                        }
                        let made = unsafe { self.texture(device, memory, entry)? };
                        image_infos.push(
                            vk::DescriptorImageInfo::default()
                                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                                .image_view(made.view)
                                .sampler(made.sampler),
                        );
                        kinds.push((index, binding.binding, binding.kind.descriptor_type()));
                        sampled.push((
                            index as u32,
                            binding.binding,
                            resource,
                            binding.kind.descriptor_type(),
                        ));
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
            sampled,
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

    /// The port's own image for an SRV that names a live target, or nothing.
    ///
    /// This port draws a target into its own `vk::Image` and never writes the
    /// result back into the title's bytes, so an SRV that names a target would
    /// sample zeroes -- which is why the presented image stayed black while every
    /// draw ran. Binding the port's image is the narrow fix: no copy, and the
    /// content stays where the GPU already has it. It is taken only when the two
    /// views agree, so a resource that is not a live target, or one that is still
    /// an attachment, keeps the upload of the title's bytes.
    unsafe fn sampled_target(
        &mut self,
        device: &ash::Device,
        resource: u64,
        entry: &Resource,
    ) -> Option<(vk::ImageView, vk::Sampler)> {
        let (image, format, extent, layout) = match self.targets.get(&resource) {
            Some(target) => (target.image.image, target.format, target.extent, target.layout),
            None => return None,
        };
        let agrees = format_of(entry.format()) == Some(format)
            && extent.width == entry.width() as u32
            && extent.height == entry.height();
        if !agrees {
            static MISMATCH: AtomicU64 = AtomicU64::new(0);
            if MISMATCH.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    srv = format!("0x{resource:x}"),
                    target = format!("0x{:x}", ash::vk::Handle::as_raw(image)),
                    fmt_srv = entry.format(),
                    fmt_target = format.as_raw(),
                    extent_srv = format!("{}x{}", entry.width(), entry.height()),
                    extent_target = format!("{}x{}", extent.width, extent.height),
                    "srv-target-mismatch: the views disagree, so the title's bytes are sampled"
                );
            }
            return None;
        }
        if layout != vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL {
            // Still an attachment in this batch: a target cannot be sampled while
            // the pass that draws it is open, so this keeps today's path and names
            // the reason instead of leaving a black texture unexplained.
            static BUSY: AtomicU64 = AtomicU64::new(0);
            if BUSY.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    resource = format!("0x{resource:x}"),
                    layout = ?layout,
                    "srv-from-target-busy: the target is still an attachment"
                );
            }
            return None;
        }
        if let Some((view, sampler)) = self.sampled_targets.get(&resource) {
            let (view, sampler) = (*view, *sampler);
            self.count_sampled_target(resource, image);
            return Some((view, sampler));
        }
        let view_create = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .base_mip_level(0)
                    .level_count(1)
                    .base_array_layer(0)
                    .layer_count(1),
            );
        let view = match unsafe { device.create_image_view(&view_create, None) } {
            Ok(view) => view,
            Err(error) => {
                tracing::warn!(
                    resource = format!("0x{resource:x}"),
                    %error,
                    "a target's view could not be made"
                );
                return None;
            }
        };
        let sampler_create = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        let sampler = match unsafe { device.create_sampler(&sampler_create, None) } {
            Ok(sampler) => sampler,
            Err(error) => {
                unsafe { device.destroy_image_view(view, None) };
                tracing::warn!(
                    resource = format!("0x{resource:x}"),
                    %error,
                    "a target's sampler could not be made"
                );
                return None;
            }
        };
        self.sampled_targets.insert(resource, (view, sampler));
        self.count_sampled_target(resource, image);
        Some((view, sampler))
    }

    /// Re-points every cached descriptor set that samples `resource` at the
    /// image this port keeps for it.
    ///
    /// The set for the frame-painting state is built once, on the first draw that
    /// names it, and that build happens before the surface it samples has ever
    /// been a target: the slot was filled by uploading the resource's bytes, which
    /// are empty, and nothing would ever look again. This is the second half of
    /// the fix and the half that makes it visible -- the binding moves when the
    /// target appears, not when the shader is first asked to sample it.
    unsafe fn rebind_sampled(&mut self, device: &ash::Device, resource: u64) {
        let wanted: Vec<u64> = self
            .pipelines
            .iter()
            .filter(|(_, built)| built.sampled.iter().any(|(_, _, named, _)| *named == resource))
            .map(|(key, _)| *key)
            .collect();
        if wanted.is_empty() {
            return;
        }
        let found = unsafe { self.target_view(device, resource) };
        let Some((view, sampler)) = found else {
            return;
        };
        let mut infos: Vec<vk::DescriptorImageInfo> = Vec::new();
        let mut places: Vec<(vk::DescriptorSet, u32, vk::DescriptorType)> = Vec::new();
        for key in &wanted {
            let Some(built) = self.pipelines.get(key) else {
                continue;
            };
            for (set, binding, named, kind) in &built.sampled {
                if *named != resource {
                    continue;
                }
                let Some(descriptor_set) = built.sets.get(*set as usize).copied() else {
                    continue;
                };
                infos.push(
                    vk::DescriptorImageInfo::default()
                        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image_view(view)
                        .sampler(sampler),
                );
                places.push((descriptor_set, *binding, *kind));
            }
        }
        if infos.is_empty() {
            return;
        }
        let writes: Vec<vk::WriteDescriptorSet> = places
            .iter()
            .enumerate()
            .map(|(at, (set, binding, kind))| {
                vk::WriteDescriptorSet::default()
                    .dst_set(*set)
                    .dst_binding(*binding)
                    .descriptor_type(*kind)
                    .image_info(std::slice::from_ref(&infos[at]))
            })
            .collect();
        unsafe { device.update_descriptor_sets(&writes, &[]) };
        tracing::info!(
            resource = format!("0x{resource:x}"),
            bindings = writes.len(),
            "srv-rebound-to-target"
        );
    }

    /// The cached view and sampler of a target's image, made on first use.
    unsafe fn target_view(
        &mut self,
        device: &ash::Device,
        resource: u64,
    ) -> Option<(vk::ImageView, vk::Sampler)> {
        if let Some((view, sampler)) = self.sampled_targets.get(&resource) {
            return Some((*view, *sampler));
        }
        let (image, format) = match self.targets.get(&resource) {
            Some(target) => (target.image.image, target.format),
            None => return None,
        };
        let view_create = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .base_mip_level(0)
                    .level_count(1)
                    .base_array_layer(0)
                    .layer_count(1),
            );
        let view = match unsafe { device.create_image_view(&view_create, None) } {
            Ok(view) => view,
            Err(_) => return None,
        };
        let sampler_create = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        let sampler = match unsafe { device.create_sampler(&sampler_create, None) } {
            Ok(sampler) => sampler,
            Err(_) => {
                unsafe { device.destroy_image_view(view, None) };
                return None;
            }
        };
        self.sampled_targets.insert(resource, (view, sampler));
        Some((view, sampler))
    }

    /// One line per resource sampled from its own target, and every five
    /// hundredth afterwards: proof the path is live, bounded.
    fn count_sampled_target(&mut self, resource: u64, image: vk::Image) {
        let count = self.sampled_target_binds.entry(resource).or_insert(0);
        *count += 1;
        let samples = *count;
        if samples == 1 || samples % 512 == 0 {
            tracing::info!(
                resource = format!("0x{resource:x}"),
                image = format!("0x{:x}", ash::vk::Handle::as_raw(image)),
                samples,
                "srv-from-target"
            );
        }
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

/// The title's own 72-byte cache record, turned into the description this host
/// already parses.
///
/// The record is a root signature pointer and four `{pointer, u32 length}`
/// bytecode slices (XBOX-15 read the insert path and the value: node 0x60, header
/// 0x18, value at `node+0x18`, 0x50 copied). It carries **no** blend, rasterizer,
/// depth-stencil, DSV/RTV format, sample count or topology state — the layout is
/// complete, so those fields are absent, not unfound. This function therefore
/// fills only what the record has, and says in the log which fields were not in
/// it; anything built from the result is built from invented fixed-function state
/// and must be reported as such.
///
/// A slice is classified by its own bytes, never by its index: a `DXBC` head is a
/// program this host can translate, an inline `POSITION`/`COLOR`/`TEXCOORD` table
/// is the vertex stage's signature, and anything else is named and left alone.
fn record_description(bytes: &[u8], read: Reader<'_>, key: u64) -> Vec<u8> {
    let mut out = vec![0u8; 0x248];
    if bytes.len() < 0x48 {
        tracing::warn!(key = format_args!("0x{key:x}"), bytes = bytes.len(),
                       "a record shorter than 72 bytes: nothing to parse");
        return out;
    }
    let quad = |at: usize| {
        u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
    };
    let word = |at: usize| {
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    };
    let root = quad(0x00);
    out[0..8].copy_from_slice(&root.to_le_bytes());
    static SAID: AtomicU64 = AtomicU64::new(0);
    let loud = SAID.fetch_add(1, Ordering::Relaxed) < 3;
    let mut programs: Vec<(usize, u64, u32)> = Vec::new();
    let mut signature: Option<(usize, u64, u32)> = None;
    for index in 0..4 {
        let pointer = quad(0x08 + index * 0x10);
        let len = word(0x10 + index * 0x10);
        let mut head = [0u8; 32];
        let read_ok = pointer != 0 && len > 0 && len <= (1 << 20) && read(pointer, &mut head);
        let container = read_ok && head[..4] == *b"DXBC";
        let reflective = read_ok
            && (head.windows(4).any(|w| w == b"POSI")
                || head.windows(4).any(|w| w == b"COLO")
                || head.windows(4).any(|w| w == b"TEXC"));
        if loud {
            let hex: String = head.iter().map(|byte| format!("{byte:02x}")).collect();
            tracing::info!(
                key = format_args!("0x{key:x}"),
                slice = index,
                pointer = format_args!("0x{pointer:x}"),
                len,
                read_ok,
                container,
                signature = reflective,
                head = %hex,
                "a slice of the 72-byte record"
            );
        }
        if container {
            programs.push((index, pointer, len));
        } else if reflective && signature.is_none() {
            signature = Some((index, pointer, len));
        }
    }
    // The vertex stage is the slice that names its own signature; the pixel stage is
    // the first program that is not it. A record with fewer than two programs cannot
    // become a pipeline, and saying so here is the honest answer rather than a
    // pipeline built from guesses.
    let vertex = signature
        .map(|(_, pointer, len)| (pointer, len))
        .or_else(|| programs.first().map(|(_, pointer, len)| (*pointer, *len)));
    let pixel = programs
        .iter()
        .find(|(_, pointer, len)| Some((*pointer, *len)) != vertex)
        .map(|(_, pointer, len)| (*pointer, *len));
    match (vertex, pixel) {
        (Some((vp, vl)), Some((pp, pl))) => {
            out[0x08..0x10].copy_from_slice(&vp.to_le_bytes());
            out[0x10..0x14].copy_from_slice(&vl.to_le_bytes());
            out[0x18..0x20].copy_from_slice(&pp.to_le_bytes());
            out[0x20..0x24].copy_from_slice(&pl.to_le_bytes());
            tracing::warn!(
                key = format_args!("0x{key:x}"),
                vertex = format_args!("0x{vp:x}+{vl}"),
                pixel = format_args!("0x{pp:x}+{pl}"),
                "the record's two programs are being read as its stages; every other pipeline field is invented, because the record carries none of them (blend, rasterizer, depth-stencil, formats, samples, topology)"
            );
        }
        _ => {
            tracing::warn!(
                key = format_args!("0x{key:x}"),
                programs = programs.len(),
                signature = signature.is_some(),
                "the record's slices name no pair of programs this host can translate: the stand-in is what will draw"
            );
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Description,
    Stream,
    Record,
}

/// The form to read a blob as: the loader's kind when it gave one, the length
/// when it did not — which is what this host did before the kind existed.
pub fn shape(bytes: usize, kind: PipelineKind) -> Shape {
    match kind {
        PipelineKind::Description => Shape::Description,
        PipelineKind::Stream => Shape::Stream,
        PipelineKind::Record => Shape::Record,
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
            0 => out[0x00..0x08].copy_from_slice(&body[0..8]),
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
                // `D3D12_INPUT_LAYOUT_DESC` is `{pInputElementDescs; UINT
                // NumElements}`, and the title's stream carries that struct: its
                // body reads `80 b9 06 a7 74 00 00 00 | 03 00 00 00`, a pointer and
                // then three elements. Read the other way round the count becomes
                // the pointer's low half (2,802,235,776, clamped to 32) and the
                // pointer becomes an address built out of the count -- which is how
                // every one of those 32 elements arrived with format 0.
                out[0x1E4..0x1EC].copy_from_slice(&body[0..8]);
                out[0x1EC..0x1F0].copy_from_slice(&body[8..12]);
                // Both readings stay printed for the first few streams, so the next
                // window says which order the title wrote instead of this comment.
                static LAYOUTS: AtomicU64 = AtomicU64::new(0);
                if LAYOUTS.fetch_add(1, Ordering::Relaxed) < 4 {
                    tracing::info!(
                        body = %body.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "),
                        count_first = u32::from_le_bytes(body[0..4].try_into().expect("four bytes")),
                        pointer_first = format_args!(
                            "0x{:x}",
                            u64::from_le_bytes(body[0..8].try_into().expect("eight bytes"))
                        ),
                        "the stream's input layout, both readings"
                    );
                }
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
    let traced = std::env::var_os("VICTORY_SHADER_TRACE").is_some();
    if WALKED.fetch_add(1, Ordering::Relaxed) < if traced { 12 } else { 3 } {
        tracing::info!(
            bytes = stream.len(),
            subobjects = chosen.len(),
            consumed = chosen.last().map_or(0, |(tag, payload)| {
                payload + subobject(*tag).map_or(0, |entry| entry.2)
            }),
            vertex = format_args!(
                "0x{:x}+{}",
                u64::from_le_bytes(out[0x08..0x10].try_into().expect("eight bytes")),
                u64::from_le_bytes(out[0x10..0x18].try_into().expect("eight bytes"))
            ),
            pixel = format_args!(
                "0x{:x}+{}",
                u64::from_le_bytes(out[0x18..0x20].try_into().expect("eight bytes")),
                u64::from_le_bytes(out[0x20..0x28].try_into().expect("eight bytes"))
            ),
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
            // `D3D12_INPUT_ELEMENT_DESC` is 32 bytes: the semantic's name pointer
            // (two words), its index, the format, the slot, the offset, the class
            // and the step rate. The four fields wanted here start at word 3, not
            // word 2: read one early, the "format" is the semantic index -- always
            // zero -- and the "slot" is the real format, which is how a layout
            // whose three formats are 6, 28 and 16 arrived as three zeros.
            elements.push((words[3], words[4], words[5], words[6]));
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
    // Three entries outside the two program slots, read to a fixed 32 bytes each
    // whatever their declared length says. A container's name is four bytes at its
    // head, and the case that matters is one where the length this record carries is
    // not a length the host can use: the pointer is still the only way to look. Inert
    // unless `GDK_DUMP_STAGE` names a directory, like the byte dumps it belongs with.
    if std::env::var("GDK_DUMP_STAGE").is_ok() {
        for index in [4usize, 8, 10] {
            let at = PAIRS[index];
            let (pointer, len) = (state.quad(at), state.quad(at + 8));
            if pointer < 0x1_0000 || pointer >= 0x0000_8000_0000_0000 {
                tracing::warn!(
                    key = format_args!("0x{key:x}"),
                    index,
                    at = format_args!("+{at:#05x}"),
                    pointer = format_args!("0x{pointer:x}"),
                    len,
                    "an entry of the record names no readable pointer"
                );
                continue;
            }
            // SAFETY: a pointer the title's own record carries, into memory this
            // process owns; 32 bytes are read and nothing is written through it.
            let head = unsafe { std::slice::from_raw_parts(pointer as *const u8, 32) };
            tracing::warn!(
                key = format_args!("0x{key:x}"),
                index,
                at = format_args!("+{at:#05x}"),
                pointer = format_args!("0x{pointer:x}"),
                len,
                hex = %head.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                "an entry of the record, its first 32 bytes whatever its length says"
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

/// What a declined depth bind's handle holds. `bindable` is the policy refusal
/// -- a depth view this host could bind and does not -- and every other class is
/// a different fault that the single `target_depth` counter has been hiding.
fn depth_class(
    read: Reader<'_>,
    resources: &HashMap<u64, Resource>,
    handle: u64,
) -> (&'static str, u32, u64) {
    let mut descriptor = [0u8; 32];
    if !read(handle, &mut descriptor) {
        return ("unreadable", 0, 0);
    }
    let kind = u32::from_le_bytes([descriptor[0], descriptor[1], descriptor[2], descriptor[3]]);
    let resource = u64::from_le_bytes([
        descriptor[8],
        descriptor[9],
        descriptor[10],
        descriptor[11],
        descriptor[12],
        descriptor[13],
        descriptor[14],
        descriptor[15],
    ]);
    if kind != 5 {
        return ("wrong_kind", kind, resource);
    }
    match resources.get(&resource).or_else(|| by_address(resources, resource)) {
        Some(_) if resource != 0 => ("bindable", kind, resource),
        _ => ("unrecorded", kind, resource),
    }
}

fn read_u32(read: Reader<'_>, at: u64) -> Option<u32> {
    if at == 0 {
        return None;
    }
    let mut bytes = [0u8; 4];
    if !read(at, &mut bytes) {
        return None;
    }
    Some(u32::from_le_bytes(bytes))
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

pub fn containing(resources: &HashMap<u64, Resource>, address: u64) -> Option<&Resource> {
    resources.values().find(|entry| {
        entry.address != 0
            && address >= entry.address
            && address < entry.address.saturating_add(entry.bytes.max(1))
    })
}

/// The `ordinal`-th descriptor in a root descriptor table that names a texture.
///
/// The table's first entry is what this host has always used, and the frame-
/// painting state's table puts a buffer view there and its texture second, so the
/// first-entry path named nothing and bound nothing -- which is a second reason a
/// drawn strip can be black. Walking the table in order finds both, and the
/// ordinal keeps the positional mapping the set was built on. The walk is bounded
/// to eight entries and stops at the first that cannot be read.
fn table_texture<'a>(
    read: Reader<'_>,
    resources: &'a HashMap<u64, Resource>,
    table: u64,
    ordinal: usize,
) -> Option<(u64, &'a Resource)> {
    let mut seen = 0usize;
    for at in 0..8u64 {
        let Some(handle) = read_u64(read, table.wrapping_add(at * 32).wrapping_add(8)) else {
            break;
        };
        let Some(entry) = resources.get(&handle) else {
            continue;
        };
        if entry.is_buffer() {
            continue;
        }
        if seen == ordinal {
            return Some((handle, entry));
        }
        seen += 1;
    }
    None
}

/// The same lookup, keeping the id: a sampled resource has to be named by the
/// handle a target is keyed by, and an address alone does not carry it.
fn containing_id(resources: &HashMap<u64, Resource>, address: u64) -> Option<(u64, &Resource)> {
    resources
        .iter()
        .find(|(_, entry)| {
            entry.address != 0
                && address >= entry.address
                && address < entry.address.saturating_add(entry.bytes.max(1))
        })
        .map(|(id, entry)| (*id, entry))
}

/// Ids found by the address a bind names, so a view that names a resource by its
/// GPU virtual address resolves to the entry this host already holds.
///
/// A descriptor the loader wrote names its resource by id; a descriptor the title
/// wrote names it by address (the same one address space, see [`Resource`]). Only
/// hits are kept: the table is append-only, so an id once found stays the resource
/// at that address, and a miss costs one scan the next time it is asked.
static BY_ADDRESS: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, u64>>> =
    std::sync::OnceLock::new();
static RESOLVED_BY_ADDRESS: AtomicU64 = AtomicU64::new(0);

fn by_address<'a>(resources: &'a HashMap<u64, Resource>, address: u64) -> Option<&'a Resource> {
    let cache = BY_ADDRESS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Some(id) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&address).copied()
        && let Some(entry) = resources.get(&id)
    {
        return Some(entry);
    }
    let (id, entry) = resources.iter().find(|(_, entry)| {
        entry.address != 0
            && address >= entry.address
            && address < entry.address.saturating_add(entry.bytes.max(1))
    })?;
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(address, *id);
    let seen = RESOLVED_BY_ADDRESS.fetch_add(1, Ordering::Relaxed) + 1;
    if seen <= 8 || seen % 512 == 0 {
        tracing::info!(
            address = format_args!("0x{address:x}"),
            resource = format_args!("0x{id:x}"),
            seen,
            "a bind named an address; the resource it lands in resolves it"
        );
    }
    Some(entry)
}

/// The Microsoft `DXGI_FORMAT` numbers this host can name, which are the ones a render
/// target or a texel of this title's has needed so far. Each row carries the enum's own
/// name for the number, because this table has already been wrong the other way: 34 was
/// `R8G8_UNORM` (it is `R16G16_FLOAT`), 37 `R16G16_UNORM` (`R16G16_SNORM`), 45
/// `R8G8B8A8_SRGB` (`D24_UNORM_S8_UINT`), 49 `R8_UNORM` (`R8G8_UNORM`) and 88
/// `B8G8R8A8_UNORM` (`B8G8R8X8_UNORM`) — every one of them a wrong number fed to a
/// vertex element, not a naming quibble. The unit test below pins all of them.
pub fn format_of(format: u32) -> Option<vk::Format> {
    Some(match format {
        2 => vk::Format::R32G32B32A32_SFLOAT,  // R32G32B32A32_FLOAT
        6 => vk::Format::R32G32B32_SFLOAT,     // R32G32B32_FLOAT
        10 => vk::Format::R16G16B16A16_SFLOAT, // R16G16B16A16_FLOAT
        11 => vk::Format::R16G16B16A16_UNORM,  // R16G16B16A16_UNORM
        16 => vk::Format::R32G32_SFLOAT,       // R32G32_FLOAT
        28 => vk::Format::R8G8B8A8_UNORM,      // R8G8B8A8_UNORM
        34 => vk::Format::R16G16_SFLOAT,       // R16G16_FLOAT
        37 => vk::Format::R16G16_SNORM,        // R16G16_SNORM
        41 => vk::Format::R32_SFLOAT,          // R32_FLOAT
        45 => vk::Format::D24_UNORM_S8_UINT,   // D24_UNORM_S8_UINT
        49 => vk::Format::R8G8_UNORM,          // R8G8_UNORM
        54 => vk::Format::R16_SFLOAT,          // R16_FLOAT
        87 => vk::Format::B8G8R8A8_UNORM,      // B8G8R8A8_UNORM
        // ash 0.38 has no B8G8R8X8 constant; VK_FORMAT_B8G8R8X8_UNORM is 51.
        88 => vk::Format::from_raw(51),        // B8G8R8X8_UNORM
        91 => vk::Format::B8G8R8A8_SRGB,       // B8G8R8A8_UNORM_SRGB
        _ => return None,
    })
}

#[cfg(test)]
mod format_numbers {
    use super::*;

    /// Every number this host names, against the Windows `dxgiformat.h` name it means.
    /// The failure this test exists for is silent: a wrong row does not fail a build, it
    /// feeds a vertex element the wrong format and draws a wrong picture.
    #[test]
    fn the_microsoft_numbers_name_the_formats_they_mean() {
        let expected = [
            (2u32, vk::Format::R32G32B32A32_SFLOAT),  // R32G32B32A32_FLOAT
            (6, vk::Format::R32G32B32_SFLOAT),        // R32G32B32_FLOAT
            (10, vk::Format::R16G16B16A16_SFLOAT),    // R16G16B16A16_FLOAT
            (11, vk::Format::R16G16B16A16_UNORM),     // R16G16B16A16_UNORM
            (16, vk::Format::R32G32_SFLOAT),          // R32G32_FLOAT
            (28, vk::Format::R8G8B8A8_UNORM),         // R8G8B8A8_UNORM
            (34, vk::Format::R16G16_SFLOAT),          // R16G16_FLOAT
            (37, vk::Format::R16G16_SNORM),           // R16G16_SNORM
            (41, vk::Format::R32_SFLOAT),             // R32_FLOAT
            (45, vk::Format::D24_UNORM_S8_UINT),      // D24_UNORM_S8_UINT
            (49, vk::Format::R8G8_UNORM),             // R8G8_UNORM
            (54, vk::Format::R16_SFLOAT),             // R16_FLOAT
            (87, vk::Format::B8G8R8A8_UNORM),         // B8G8R8A8_UNORM
            (88, vk::Format::from_raw(51)),           // B8G8R8X8_UNORM
            (91, vk::Format::B8G8R8A8_SRGB),          // B8G8R8A8_UNORM_SRGB
        ];
        for (number, format) in expected {
            assert_eq!(format_of(number), Some(format), "DXGI format {number}");
        }
    }

    /// The numbers that must stay unnamed, including the ones the wrong table was off by
    /// one against (89/90/92 are the neighbours of the rows that moved) and 116, which is
    /// Xbox's `R10G10B10_7E3_A2_FLOAT`: Vulkan has no 3/7 split, so naming any of its
    /// packed formats here would be a wrong number, not a fallback.
    #[test]
    fn the_unnamed_numbers_stay_unnamed() {
        for number in [
            0u32, 1, 9, 27, 33, 35, 36, 48, 50, 53, 55, 56, 89, 90, 92, 116,
        ] {
            assert_eq!(
                format_of(number),
                None,
                "DXGI format {number} must not be given a Vulkan format here"
            );
        }
    }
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

#[cfg(test)]
mod target_snapshot {
    use super::*;

    /// The block the loader writes for a snapshotted target array, read back
    /// through this host's own readers: eight copied handles, then one
    /// `{kind, resource}` per handle at `64 + 16 * index`. A change on either side
    /// of that contract lands here rather than in a window.
    #[test]
    fn a_snapshotted_target_array_reads_back_at_the_loader_offsets() {
        let mut block = vec![0u8; 192];
        block[0..8].copy_from_slice(&0x765d4e0000u64.to_le_bytes());
        block[8..16].copy_from_slice(&0x765d4e0020u64.to_le_bytes());
        block[64..68].copy_from_slice(&4u32.to_le_bytes());
        block[72..80].copy_from_slice(&0x7925178000u64.to_le_bytes());
        block[80..84].copy_from_slice(&4u32.to_le_bytes());
        block[88..96].copy_from_slice(&0x6749cf1000u64.to_le_bytes());
        let at = block.as_ptr() as u64;
        let read: Reader<'_> = &|address: u64, out: &mut [u8]| {
            let offset = address.wrapping_sub(at) as usize;
            match block.get(offset..offset + out.len()) {
                Some(bytes) => {
                    out.copy_from_slice(bytes);
                    true
                }
                None => false,
            }
        };
        assert_eq!(read_u64(read, at), Some(0x765d4e0000));
        assert_eq!(read_u64(read, at + 8), Some(0x765d4e0020));
        assert_eq!(
            read_u32(read, at + 64).zip(read_u64(read, at + 72)),
            Some((4, 0x7925178000))
        );
        assert_eq!(
            read_u32(read, at + 80).zip(read_u64(read, at + 88)),
            Some((4, 0x6749cf1000))
        );
        // The block is fixed at eight entries: a ninth index misses rather than
        // reading a neighbour's pair.
        assert_eq!(read_u32(read, at + 192), None);
        // And a zero address is a miss, never a read at the start of the process.
        assert_eq!(read_u64(read, 0), None);
    }

    /// Every class the depth counter can land in, against synthetic descriptors:
    /// the four answers a declined depth bind can have, decided offline so the
    /// window only has to count them.
    #[test]
    fn a_declined_depth_bind_is_classified_by_what_its_handle_holds() {
        let mut depth_view = vec![0u8; 32];
        depth_view[0..4].copy_from_slice(&5u32.to_le_bytes());
        depth_view[8..16].copy_from_slice(&0x6749cf1000u64.to_le_bytes());
        let handle = depth_view.as_ptr() as u64;
        let read: Reader<'_> = &|address: u64, out: &mut [u8]| {
            let offset = address.wrapping_sub(handle) as usize;
            match depth_view.get(offset..offset + out.len()) {
                Some(bytes) => {
                    out.copy_from_slice(bytes);
                    true
                }
                None => false,
            }
        };

        // A depth view of a resource this host recorded: the policy refusal.
        let mut resources: HashMap<u64, Resource> = HashMap::new();
        resources.insert(0x6749cf1000, Resource::default());
        assert_eq!(depth_class(read, &resources, handle), ("bindable", 5, 0x6749cf1000));

        // The same bytes with no such resource: a view naming what this host never
        // saw, which is not the policy's fault.
        resources.clear();
        assert_eq!(depth_class(read, &resources, handle), ("unrecorded", 5, 0x6749cf1000));

        // A descriptor of another kind is not a depth view at all.
        let mut colour_view = depth_view.clone();
        colour_view[0..4].copy_from_slice(&4u32.to_le_bytes());
        let colour_handle = colour_view.as_ptr() as u64;
        let colour_read: Reader<'_> = &|address: u64, out: &mut [u8]| {
            let offset = address.wrapping_sub(colour_handle) as usize;
            match colour_view.get(offset..offset + out.len()) {
                Some(bytes) => {
                    out.copy_from_slice(bytes);
                    true
                }
                None => false,
            }
        };
        assert_eq!(
            depth_class(colour_read, &resources, colour_handle),
            ("wrong_kind", 4, 0x6749cf1000)
        );

        // And a handle that is not readable is its own class.
        assert_eq!(depth_class(read, &resources, 0xdead_beef_0000), ("unreadable", 0, 0));
    }
}
