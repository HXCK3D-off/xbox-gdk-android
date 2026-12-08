//! The baked console modules: the device end of the shader bake.
//!
//! The title's containers carry RDNA 2 machine code, not bitcode, so their
//! programs are translated ahead of time on a host and dropped beside the title
//! as `<blake3 of the container>.spv` (see `docs/bringup-state.md` §25 and
//! `crates/victory-dxil/src/console.rs`). This module is where the host looks
//! for one: a hit hands the pipeline the title's own program, a miss falls
//! through to the DXIL path and then to a stand-in, exactly as before.
//!
//! Nothing here is required for a run: an absent cache directory is a miss, and
//! a miss is the ordinary state of a host with no bake beside it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Pipelines that found their own program in the bake.
static HITS: AtomicU64 = AtomicU64::new(0);
/// Pipelines that did not, and went on to the DXIL path and the stand-in.
static MISSES: AtomicU64 = AtomicU64::new(0);
/// How many misses have been said out loud, so a frame cannot flood the log.
static SAID: AtomicU64 = AtomicU64::new(0);

/// Where a bake is dropped: `<app files>/victory/shaders/spv`.
///
/// It sits inside the folder the loader already uses for a title's shader
/// containers, so a bake arrives the same way the title's own files do.
pub fn cache_dir() -> PathBuf {
    crate::boot::shader_dir().join("spv")
}

/// The module baked for this container, when the cache has one.
///
/// Returns the words and the entry point to bind them by: the same pair the
/// DXIL path returns, so the pipeline code cannot tell the roads apart.
pub fn lookup(container: &[u8]) -> Option<(Vec<u32>, String)> {
    match victory_dxil::console_module(container, &cache_dir()) {
        Ok(translation) => {
            HITS.fetch_add(1, Ordering::Relaxed);
            if std::env::var_os("VICTORY_SHADER_TRACE").is_some() {
                tracing::info!(
                    key = %victory_dxil::console_key(container),
                    stage = ?translation.stage,
                    entry = %translation.entry,
                    "this state's own program came from the bake"
                );
            }
            Some((translation.words, translation.entry))
        }
        Err(error) => {
            let misses = MISSES.fetch_add(1, Ordering::Relaxed) + 1;
            // The key is what a bake needs, so the first few misses are named in
            // full: one run of a scene is then the list to bake.
            let said = SAID.fetch_add(1, Ordering::Relaxed);
            let tracing_on = std::env::var_os("VICTORY_SHADER_TRACE").is_some();
            if said < 16 || tracing_on {
                tracing::info!(
                    key = %victory_dxil::console_key(container),
                    miss = misses,
                    reason = %format!("{error:#}"),
                    "no baked program for this state's container"
                );
            } else if misses % 128 == 0 {
                tracing::info!(
                    misses,
                    hits = HITS.load(Ordering::Relaxed),
                    "still no baked program for these containers"
                );
            }
            None
        }
    }
}

/// The module baked for a program slice's identity block.
///
/// A cached pipeline record of this title does not carry `DXBC` containers in
/// its program slots: a slice begins with the 24 bytes that end the `FSSM` header
/// of the container it was compiled from, then a 12-byte record header, then the
/// console code. That 24-byte block occurs in exactly one container of the
/// title's 26,503-container shader database (checked over the whole corpus, one
/// hit per block), so it is the identity a bake can file a module under and a run
/// can look one up by. The stage comes back with the module because the slot a
/// slice sits in does not name its stage.
pub fn identity(block: &[u8]) -> Option<(bool, Vec<u32>, String)> {
    if block.len() < 24 {
        return None;
    }
    let name: String = block[..24].iter().map(|byte| format!("{byte:02x}")).collect();
    let found = victory_dxil::console_module_named(&name, &cache_dir());
    {
        // The first eight asks, whether or not they hit: a hit is visible here
        // rather than inferred from a state that stopped complaining.
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            match &found {
                Ok(translation) => tracing::info!(
                    asked = %name,
                    bytes = block.len(),
                    words = translation.words.len(),
                    entry = %translation.entry,
                    "baked lookup: hit"
                ),
                Err(_) => tracing::info!(
                    asked = %name,
                    bytes = block.len(),
                    "baked lookup: miss"
                ),
            }
        }
    }
    match found {
        Ok(translation) => Some((
            translation.stage == victory_dxil::Stage::Vertex,
            translation.words,
            translation.entry,
        )),
        Err(_) => None,
    }
}

/// How the bake has done so far: (found, not found).
pub fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}
