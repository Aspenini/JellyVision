//! The part of libmpv's C API used here, loaded at run time.
//!
//! Loading rather than linking lets JellyVision build and browse without libmpv, and say what is
//! missing when a video is played.

use crate::PlayerError;
use libloading::Library;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

#[repr(C)]
pub struct Handle([u8; 0]);
#[repr(C)]
pub struct RenderContext([u8; 0]);

#[repr(C)]
pub struct Event {
    pub id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventEndFile {
    pub reason: c_int,
    pub error: c_int,
}

#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

pub mod event {
    pub const SHUTDOWN: i32 = 1;
    pub const START_FILE: i32 = 6;
    pub const END_FILE: i32 = 7;
    pub const FILE_LOADED: i32 = 8;
    pub const PLAYBACK_RESTART: i32 = 21;
    pub const PROPERTY_CHANGE: i32 = 22;
}

pub mod end_reason {
    pub const EOF: i32 = 0;
    pub const ERROR: i32 = 4;
}

pub mod format {
    pub const STRING: i32 = 1;
    pub const FLAG: i32 = 3;
    pub const INT64: i32 = 4;
    pub const DOUBLE: i32 = 5;
}

pub mod render {
    pub const API_TYPE: i32 = 1;
    pub const OPENGL_INIT_PARAMS: i32 = 2;
    pub const OPENGL_FBO: i32 = 3;
    pub const FLIP_Y: i32 = 4;
    pub const BLOCK_FOR_TARGET_TIME: i32 = 12;
    pub const SW_SIZE: i32 = 17;
    pub const SW_FORMAT: i32 = 18;
    pub const SW_STRIDE: i32 = 19;
    pub const SW_POINTER: i32 = 20;
    pub const UPDATE_FRAME: u64 = 1;
}

macro_rules! api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The functions, and the library that keeps them valid.
        pub struct Api {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: Library,
        }

        impl Api {
            fn bind(library: Library) -> Result<Self, libloading::Error> {
                // SAFETY: the signatures are those of mpv/client.h and mpv/render.h, stable since
                // client API 2.0, and the pointers can't outlive `_library` beside them.
                unsafe {
                    Ok(Self { $($field: *library.get($symbol)?,)* _library: library })
                }
            }
        }
    };
}

api! {
    api_version = b"mpv_client_api_version\0": fn() -> std::ffi::c_ulong;
    error_string = b"mpv_error_string\0": fn(c_int) -> *const c_char;
    create = b"mpv_create\0": fn() -> *mut Handle;
    initialize = b"mpv_initialize\0": fn(*mut Handle) -> c_int;
    terminate = b"mpv_terminate_destroy\0": fn(*mut Handle);
    set_option = b"mpv_set_option_string\0": fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    command = b"mpv_command_async\0": fn(*mut Handle, u64, *const *const c_char) -> c_int;
    get = b"mpv_get_property_string\0": fn(*mut Handle, *const c_char) -> *mut c_char;
    free = b"mpv_free\0": fn(*mut c_void);
    observe = b"mpv_observe_property\0": fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    wait_event = b"mpv_wait_event\0": fn(*mut Handle, f64) -> *mut Event;
    wakeup = b"mpv_wakeup\0": fn(*mut Handle);
    render_create = b"mpv_render_context_create\0": fn(*mut *mut RenderContext, *mut Handle, *mut RenderParam) -> c_int;
    render_set_callback = b"mpv_render_context_set_update_callback\0": fn(*mut RenderContext, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    render_update = b"mpv_render_context_update\0": fn(*mut RenderContext) -> u64;
    render = b"mpv_render_context_render\0": fn(*mut RenderContext, *mut RenderParam) -> c_int;
    render_swapped = b"mpv_render_context_report_swap\0": fn(*mut RenderContext);
    render_free = b"mpv_render_context_free\0": fn(*mut RenderContext);
}

impl Api {
    /// Loads libmpv the first time and keeps it for good. It must never be unloaded: destroying a
    /// player doesn't wait for a connection attempt it gave up on, and that thread would come back
    /// to code that is gone.
    pub fn get() -> Result<&'static Self, PlayerError> {
        static LOADED: Mutex<Option<&'static Api>> = Mutex::new(None);
        let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(api) = *loaded {
            return Ok(api);
        }
        // A failure isn't kept: the user may install mpv while the app runs.
        let api = Box::leak(Box::new(Self::load()?));
        Ok(loaded.insert(api))
    }

    fn load() -> Result<Self, PlayerError> {
        for path in candidates() {
            // SAFETY: libmpv has no load-time side effects beyond its runtime's own start-up.
            let Ok(library) = (unsafe { open(&path) }) else { continue };
            let Ok(api) = Self::bind(library) else { continue };
            // SAFETY: takes nothing and only returns a number.
            let version = unsafe { (api.api_version)() };
            // 2.0 is mpv 0.35, the first whose software renderer and options match this file.
            return if version >> 16 == 2 { Ok(api) } else { Err(PlayerError::TooOld) };
        }
        Err(PlayerError::NotInstalled)
    }

    pub fn describe(&self, code: c_int) -> String {
        // SAFETY: returns a static string for every code, known or not.
        unsafe { CStr::from_ptr((self.error_string)(code)) }.to_string_lossy().into_owned()
    }
}

/// An explicit choice, then a copy shipped beside the app, then what the system has.
fn candidates() -> Vec<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    };
    let mut found: Vec<PathBuf> = std::env::var_os("JELLYVISION_LIBMPV").map(PathBuf::from).into_iter().collect();
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(|e| e.parent()) {
        found.extend(names.iter().map(|n| dir.join(n)));
    }
    for dir in system_folders() {
        found.extend(names.iter().map(|n| dir.join(n)));
    }
    found.retain(|p| p.is_file());
    // Elsewhere the loader's own search path is the system's list of trusted folders. On Windows
    // it would include the current folder and PATH, so only full paths are tried there.
    if !cfg!(windows) {
        found.extend(names.iter().map(PathBuf::from));
    }
    found
}

fn system_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .into_iter()
            .flat_map(|p| [p.join("mpv"), p.join("Jellyfin").join("Jellyfin Media Player")])
            .collect()
    } else if cfg!(target_os = "macos") {
        vec!["/opt/homebrew/lib".into(), "/usr/local/lib".into()]
    } else {
        Vec::new()
    }
}

#[cfg(windows)]
unsafe fn open(path: &std::path::Path) -> Result<Library, libloading::Error> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library as Win};
    let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
    // SAFETY: passed on to the caller.
    unsafe { Win::load_with_flags(path, flags) }.map(Library::from)
}

#[cfg(not(windows))]
unsafe fn open(path: &std::path::Path) -> Result<Library, libloading::Error> {
    // SAFETY: passed on to the caller.
    unsafe { Library::new(path) }
}
