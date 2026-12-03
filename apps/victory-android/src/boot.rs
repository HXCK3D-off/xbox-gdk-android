//! What the host needs before it can draw anything: a place for its files, a
//! logcat logger, and an honest account of which console layers this build
//! actually has.
//!
//! On the desktop these are `victory_core::Config` and the launcher's
//! environment. Android gives an app one private directory and no environment
//! at all, so the same variables are installed here before anything reads
//! them; every tool and crate below `victory-core` then behaves exactly as it
//! does on Windows.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use android_activity::AndroidApp;
use victory_core::Config;

/// Where this process keeps its files, fixed at startup.
struct Paths {
    data: PathBuf,
    cache: PathBuf,
}

static PATHS: OnceLock<Paths> = OnceLock::new();

/// Installs the environment, starts the logger and reports the configuration.
pub fn start(app: &AndroidApp) {
    let root = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/victory"));
    let paths = Paths {
        data: root.join("victory"),
        cache: root.join("victory").join("cache"),
    };
    install_env(&paths, &root);
    let data = paths.data.clone();
    let _ = PATHS.set(paths);
    victory_core::logging::init("info");
    // After the logger, so a switch that was installed is visible in the log:
    // a run whose switch did not arrive must not look like one whose switch did
    // nothing.
    install_loader_env(&data);
    install_test_clear();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        abi = std::env::consts::ARCH,
        sdk = AndroidApp::sdk_version(),
        "victory Android host"
    );
    report_config();
    report_layers();
}

/// Where a title's shader containers are dropped: `<app files>/victory/shaders`.
pub fn shader_dir() -> PathBuf {
    PATHS
        .get()
        .map_or_else(|| PathBuf::from("/data/local/tmp"), |paths| paths.data.join("shaders"))
}

/// Where the title itself lives: `<app files>/victory/title`, pushed once with
/// `adb push` and left there across runs.
pub fn files_dir() -> PathBuf {
    PATHS
        .get()
        .map_or_else(|| PathBuf::from("/data/local/tmp"), |paths| paths.data.clone())
}

/// The cache root for this process: `<app files>/victory/cache`.
pub fn cache_dir() -> &'static Path {
    PATHS
        .get()
        .map_or(Path::new("/data/local/tmp"), |paths| paths.cache.as_path())
}

/// The same variables the launcher sets on Windows. The values are absolute
/// and app-private, so the asset policy's "never inside the repository" check
/// passes for the same reason it does there: there is no repository.
fn install_env(paths: &Paths, home: &Path) {
    // SAFETY: this runs once, at the top of `android_main`, before the host
    // has started a thread of its own and before any crate reads the
    // environment. The Android framework has its own threads in this process,
    // but none of them reads the Rust crate environment.
    unsafe {
        std::env::set_var("VICTORY_DATA_DIR", &paths.data);
        std::env::set_var("VICTORY_CACHE_DIR", &paths.cache);
        std::env::set_var("HOME", home);
        if std::env::var_os("VICTORY_LOG").is_none() {
            std::env::set_var("VICTORY_LOG", "info");
        }
    }
}

/// The bring-up loader's diagnostic switches, from `<files>/victory/loader.env`.
///
/// One `NAME=value` per line, read here because an activity has no shell to set
/// one and every switch the loader has is inert until its variable is set. A
/// missing file installs nothing, which is the ordinary run.
fn install_loader_env(dir: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join("loader.env")) else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        // SAFETY: the same window `install_env` uses: this runs at the top of
        // `android_main`, before the loader's thread exists.
        unsafe { std::env::set_var(name, value) };
        tracing::info!(name, value, "a loader switch is set");
    }
}

/// The self-test clear: `VICTORY_TEST_CLEAR=RRGGBB` clears every target to that
/// colour, so a draw of opaque black is visible against it and the readback
/// answers "did the draw land" in one run instead of in a counter.
fn install_test_clear() {
    let Ok(text) = std::env::var("VICTORY_TEST_CLEAR") else {
        return;
    };
    let text = text.trim().trim_start_matches('#');
    let Ok(value) = u32::from_str_radix(text, 16) else {
        tracing::warn!(value = %text, "VICTORY_TEST_CLEAR is not six hex digits; the clear is unchanged");
        return;
    };
    let channel = |shift: u32| ((value >> shift) & 0xFF) as f32 / 255.0;
    let colour = [channel(16), channel(8), channel(0), 1.0];
    victory_gpu::vulkan::frame::set_test_clear(Some(colour));
    tracing::warn!(
        colour = %text,
        "the clear is forced for this run: this is the self-test, not the title's picture"
    );
}

fn report_config() {
    match Config::load() {
        Ok(config) => tracing::info!(
            data = %config.data_dir.display(),
            cache = %config.cache_dir.display(),
            "files"
        ),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "configuration"),
    }
}

/// The state of the port, in one line per layer. It is logged at every start
/// on purpose: a build that claims more than it does is worse than one that
/// says which piece is missing, and a logcat capture is how a bug report from
/// a phone arrives.
fn report_layers() {
    tracing::info!("layer: victory-pe, victory-formats, victory-game, victory-pipeline, victory-shader: portable, in this APK");
    tracing::info!(
        "layer: victory-loader: prepares and resolves images, but executing the \
         title's x86-64 code needs a translation to ARM64 this fork does not have"
    );
    tracing::info!(
        "layer: victory-gpu: D3D12 on host D3D12 on Windows; on Android a Vulkan \
         backend, which has pipeline state from a description, descriptor \
         layouts, a texture path and a four-target pass, and no command lists \
         yet"
    );
    tracing::info!("layer: victory-hle: Xbox system modules, no Android host for them yet");
    tracing::info!("see docs/android.md for what each of those takes");
}
