//! A stand-in program for a state whose own programs cannot be compiled.
//!
//! The title's containers are stripped of their code (see `docs/bringup-state.md`),
//! so a pipeline that binds one has nothing to translate. These stand-ins are
//! assembled here, from WGSL, with naga — the device has no shader compiler — and
//! they are deliberately boring: a fullscreen triangle in the vertex stage and a
//! flat colour in the pixel stage, the colour taken from the pipeline state so
//! every state in a frame is distinguishable on screen.
//!
//! They prove the interface and the path. They do not shade anything the title
//! drew, and the log says so every time one is used.

use anyhow::{Context, Result, anyhow};
use crate::{Stage, Translation};

/// The colour a state draws with: the state's address picks a hue, so two states
/// in one frame never look alike and the same state keeps its colour across runs.
pub fn state_colour(key: u64) -> [f32; 3] {
    let hue = ((key >> 4) % 360) as f32;
    let (saturation, value) = (0.75, 0.95);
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

/// The program this host draws a stage of that state with.
pub fn stand_in(stage: Stage, colour: [f32; 3]) -> Result<Translation> {
    let (red, green, blue) = (colour[0], colour[1], colour[2]);
    let (source, entry) = match stage {
        Stage::Vertex => (
            format!(
                r#"
struct VertexOutput {{
  @builtin(position) position: vec4<f32>,
  @location(0) colour: vec4<f32>,
}};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {{
  let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
  var out: VertexOutput;
  out.position = vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
  out.colour = vec4<f32>({red}, {green}, {blue}, 1.0);
  return out;
}}
"#
            ),
            "vs_main",
        ),
        _ => (
            format!(
                r#"
struct VertexOutput {{
  @builtin(position) position: vec4<f32>,
  @location(0) colour: vec4<f32>,
}};

@fragment
fn ps_main(input: VertexOutput) -> @location(0) vec4<f32> {{
  return vec4<f32>({red}, {green}, {blue}, 1.0);
}}
"#
            ),
            "ps_main",
        ),
    };
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|error| anyhow!("the stand-in does not parse: {error}"))?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|error| anyhow!("the stand-in does not validate: {error}"))?;
    let options = naga::back::spv::Options::default();
    let pipeline = naga::back::spv::PipelineOptions {
        shader_stage: match stage {
            Stage::Vertex => naga::ShaderStage::Vertex,
            _ => naga::ShaderStage::Fragment,
        },
        entry_point: entry.to_string(),
    };
    let words = naga::back::spv::write_vec(&module, &info, &options, Some(&pipeline))
        .context("assembling the stand-in")?;
    if words.len() < 5 {
        return Err(anyhow!("the stand-in assembled into {} words", words.len()));
    }
    Ok(Translation {
        stage,
        entry: entry.to_string(),
        words,
    })
}
