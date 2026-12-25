//! Drawing on the GPU on Windows, without a frame ever visiting the CPU.
//!
//! libmpv draws with OpenGL; Rune draws with Direct3D 12. `WGL_NV_DX_interop2`, which NVIDIA, AMD
//! and Intel drivers all have, lets OpenGL draw into a Direct3D 11 texture. That is copied into
//! one of a few shared textures, which Rune opens by handle.

use super::render::{Context, Target, int_param};
use super::{Core, ffi};
use crate::{FrameSink, PlayerError, SharedFrame};
use std::ffi::{c_char, c_int, c_void};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{GENERIC_ALL, HANDLE, HMODULE, HWND, LPARAM, LRESULT, LUID, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4, IDXGIResource1};
use windows::Win32::Graphics::Gdi::{GetDC, HDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, w};

/// One being shown, one queued, one being drawn, one to spare.
const POOL: usize = 4;

const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const GL_RGBA8: c_int = 0x8058;
const WGL_ACCESS_WRITE_DISCARD_NV: u32 = 2;

fn failed(what: &str) -> PlayerError {
    PlayerError::Failed(format!("GPU video: {what}"))
}

impl From<windows::core::Error> for PlayerError {
    fn from(e: windows::core::Error) -> Self {
        failed(&e.message())
    }
}

/// Looks up an OpenGL function; the old ones live in the DLL, the rest in the driver.
unsafe extern "C" fn gl_address(_: *mut c_void, name: *const c_char) -> *mut c_void {
    let name = PCSTR(name.cast());
    // SAFETY: `name` is a C string from libmpv or from `load!`, and a context is current.
    unsafe {
        // Drivers answer 1, 2, 3 or -1 as well as 0 for "no such function".
        if let Some(f) = wglGetProcAddress(name)
            && !matches!(f as usize as isize, -1..=3)
        {
            return f as *mut c_void;
        }
        let Ok(gl) = GetModuleHandleW(w!("opengl32.dll")) else { return std::ptr::null_mut() };
        GetProcAddress(gl, name).map_or(std::ptr::null_mut(), |f| f as *mut c_void)
    }
}

macro_rules! gl {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Gl { $($field: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)* }

        impl Gl {
            /// Needs a current context.
            fn load() -> Result<Self, PlayerError> {
                Ok(Self { $($field: {
                    // SAFETY: a C string, and a context is current.
                    let f = unsafe { gl_address(std::ptr::null_mut(), $symbol.as_ptr()) };
                    if f.is_null() {
                        return Err(failed(&$symbol.to_string_lossy()));
                    }
                    // SAFETY: the signature is the one the extension specifies for this name.
                    unsafe { std::mem::transmute::<*mut c_void, unsafe extern "system" fn($($arg),*) $(-> $ret)?>(f) }
                },)* })
            }
        }
    };
}

gl! {
    gen_framebuffers = c"glGenFramebuffers": fn(i32, *mut u32);
    delete_framebuffers = c"glDeleteFramebuffers": fn(i32, *const u32);
    bind_framebuffer = c"glBindFramebuffer": fn(u32, u32);
    framebuffer_texture = c"glFramebufferTexture2D": fn(u32, u32, u32, u32, i32);
    framebuffer_status = c"glCheckFramebufferStatus": fn(u32) -> u32;
    dx_open = c"wglDXOpenDeviceNV": fn(*mut c_void) -> *mut c_void;
    dx_close = c"wglDXCloseDeviceNV": fn(*mut c_void) -> i32;
    dx_register = c"wglDXRegisterObjectNV": fn(*mut c_void, *mut c_void, u32, u32, u32) -> *mut c_void;
    dx_unregister = c"wglDXUnregisterObjectNV": fn(*mut c_void, *mut c_void) -> i32;
    dx_lock = c"wglDXLockObjectsNV": fn(*mut c_void, i32, *mut *mut c_void) -> i32;
    dx_unlock = c"wglDXUnlockObjectsNV": fn(*mut c_void, i32, *mut *mut c_void) -> i32;
}

/// An OpenGL context, current on the thread that made it, on a window that is never shown.
struct GlContext {
    window: HWND,
    dc: HDC,
    context: HGLRC,
}

unsafe extern "system" fn window_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes a message on unchanged.
    unsafe { DefWindowProcW(h, m, w, l) }
}

impl GlContext {
    fn new() -> Result<Self, PlayerError> {
        let class = w!("JellyVisionVideo");
        // SAFETY: plain window creation; `Self` is built at once, so an early return cleans up.
        unsafe {
            let module: HMODULE = GetModuleHandleW(None)?;
            let info = WNDCLASSW {
                style: CS_OWNDC,
                lpfnWndProc: Some(window_proc),
                hInstance: module.into(),
                lpszClassName: class,
                ..Default::default()
            };
            // Fails harmlessly when a player before this one has registered it.
            RegisterClassW(&info);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!(""),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                16,
                16,
                None,
                None,
                Some(module.into()),
                None,
            )?;
            let mut this = Self { window, dc: GetDC(Some(window)), context: HGLRC::default() };
            let format = PIXELFORMATDESCRIPTOR {
                nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                ..Default::default()
            };
            SetPixelFormat(this.dc, ChoosePixelFormat(this.dc, &format), &format)?;
            this.context = wglCreateContext(this.dc)?;
            wglMakeCurrent(this.dc, this.context)?;
            Ok(this)
        }
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        // SAFETY: on the thread that made all three, each released once.
        unsafe {
            let _ = wglMakeCurrent(HDC::default(), HGLRC::default());
            if !self.context.is_invalid() {
                let _ = wglDeleteContext(self.context);
            }
            ReleaseDC(Some(self.window), self.dc);
            let _ = DestroyWindow(self.window);
        }
    }
}

struct Slot {
    texture: ID3D11Texture2D,
    resource: IDXGIResource1,
    busy: Arc<AtomicBool>,
}

/// Everything that depends on the frame size.
struct Surfaces {
    size: (u32, u32),
    /// What OpenGL draws into. Shared textures themselves can't be registered on every driver.
    canvas: ID3D11Texture2D,
    interop: *mut c_void,
    texture: u32,
    framebuffer: u32,
    slots: Vec<Slot>,
}

// Fields drop in order: libmpv's context needs OpenGL, which goes last.
pub(super) struct Gpu {
    context: Context,
    surfaces: Option<Surfaces>,
    device: ID3D11Device,
    immediate: ID3D11DeviceContext,
    done: ID3D11Query,
    interop: *mut c_void,
    gl: Gl,
    _window: GlContext,
}

impl Gpu {
    pub fn new(core: Arc<Core>, adapter: (i32, u32)) -> Result<Self, PlayerError> {
        let window = GlContext::new()?;
        let gl = Gl::load()?;
        // SAFETY: Direct3D set-up with checked results; every out pointer is a live local.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
            let adapter: IDXGIAdapter = factory.EnumAdapterByLuid(LUID { HighPart: adapter.0, LowPart: adapter.1 })?;
            let (mut device, mut immediate) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut immediate),
            )?;
            let (device, immediate) = device.zip(immediate).ok_or_else(|| failed("no device"))?;
            let mut done = None;
            device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut done))?;
            let done = done.ok_or_else(|| failed("no query"))?;

            // Fails when OpenGL runs on another graphics card than Rune.
            let interop = (gl.dx_open)(device.as_raw());
            if interop.is_null() {
                return Err(failed("the graphics driver can't share textures"));
            }
            #[repr(C)]
            struct InitParams {
                get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
                context: *mut c_void,
            }
            let mut init = InitParams { get_proc_address: gl_address, context: std::ptr::null_mut() };
            let param =
                ffi::RenderParam { kind: ffi::render::OPENGL_INIT_PARAMS, data: std::ptr::from_mut(&mut init).cast() };
            let context = match Context::new(core, c"opengl", Some(param)) {
                Ok(context) => context,
                Err(e) => {
                    (gl.dx_close)(interop);
                    return Err(e);
                }
            };
            let mut gpu = Self { context, surfaces: None, device, immediate, done, interop, gl, _window: window };
            // Find out now, while there is still a choice, whether this driver can really do it.
            gpu.surfaces(64, 64)?;
            Ok(gpu)
        }
    }

    fn surfaces(&mut self, width: u32, height: u32) -> Result<&mut Surfaces, PlayerError> {
        if self.surfaces.as_ref().is_none_or(|s| s.size != (width, height)) {
            self.release();
            self.surfaces = Some(self.make(width, height)?);
        }
        self.surfaces.as_mut().ok_or_else(|| failed("no surfaces"))
    }

    fn make(&self, width: u32, height: u32) -> Result<Surfaces, PlayerError> {
        let describe = |misc: D3D11_RESOURCE_MISC_FLAG| D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: misc.0 as u32,
        };
        let create = |misc| -> Result<ID3D11Texture2D, PlayerError> {
            let mut texture = None;
            // SAFETY: a complete description and a live out pointer.
            unsafe { self.device.CreateTexture2D(&describe(misc), None, Some(&mut texture))? };
            texture.ok_or_else(|| failed("no texture"))
        };
        let canvas = create(D3D11_RESOURCE_MISC_FLAG(0))?;
        let slots = (0..POOL)
            .map(|_| {
                let texture = create(D3D11_RESOURCE_MISC_SHARED | D3D11_RESOURCE_MISC_SHARED_NTHANDLE)?;
                let resource = texture.cast::<IDXGIResource1>()?;
                Ok(Slot { texture, resource, busy: Arc::default() })
            })
            .collect::<Result<Vec<_>, PlayerError>>()?;

        let gl = &self.gl;
        let (mut texture, mut framebuffer) = (0u32, 0u32);
        // SAFETY: the context is current on this thread and the names are fresh; a failure hands
        // the half-made set to `destroy`.
        unsafe {
            glGenTextures(1, &mut texture);
            let interop =
                (gl.dx_register)(self.interop, canvas.as_raw(), texture, GL_TEXTURE_2D, WGL_ACCESS_WRITE_DISCARD_NV);
            (gl.gen_framebuffers)(1, &mut framebuffer);
            let mut made = Surfaces { size: (width, height), canvas, interop, texture, framebuffer, slots };
            let mut complete = false;
            if !interop.is_null() && (gl.dx_lock)(self.interop, 1, &mut made.interop) != 0 {
                (gl.bind_framebuffer)(GL_FRAMEBUFFER, framebuffer);
                (gl.framebuffer_texture)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0);
                complete = (gl.framebuffer_status)(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE;
                (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                (gl.dx_unlock)(self.interop, 1, &mut made.interop);
            }
            if !complete {
                self.destroy(made);
                return Err(failed("the graphics driver can't draw into a shared texture"));
            }
            Ok(made)
        }
    }

    fn destroy(&self, s: Surfaces) {
        // SAFETY: names made by `make` on this thread, released once and unlocked.
        unsafe {
            (self.gl.delete_framebuffers)(1, &s.framebuffer);
            if !s.interop.is_null() {
                (self.gl.dx_unregister)(self.interop, s.interop);
            }
            glDeleteTextures(1, &s.texture);
        }
    }

    fn release(&mut self) {
        if let Some(s) = self.surfaces.take() {
            self.destroy(s);
        }
    }

    /// Waits until the GPU has finished the copy, so the reader never sees half a frame.
    fn finish(&self) {
        // SAFETY: a query of this device's, ended before it is asked about.
        unsafe {
            self.immediate.End(&self.done);
            self.immediate.Flush();
            for tries in 0..2000 {
                // S_FALSE while it runs, which `GetData` maps to `Ok` with the flag still unset.
                let mut finished = 0i32;
                let ptr = std::ptr::from_mut(&mut finished).cast::<c_void>();
                let answer = self.immediate.GetData(&self.done, Some(ptr), size_of::<i32>() as u32, 0);
                if answer.is_err() || finished != 0 {
                    return;
                }
                if tries < 50 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
            }
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.release();
        // SAFETY: opened once in `new`; nothing is registered with it any more.
        unsafe { (self.gl.dx_close)(self.interop) };
    }
}

#[repr(C)]
struct Fbo {
    fbo: c_int,
    width: c_int,
    height: c_int,
    format: c_int,
}

impl Target for Gpu {
    fn context(&self) -> &Context {
        &self.context
    }

    fn draw(&mut self, width: u32, height: u32, sink: &dyn FrameSink) -> Result<(), PlayerError> {
        let mut interop = {
            let s = self.surfaces(width, height)?;
            (s.interop, s.framebuffer)
        };
        // SAFETY: a registered object, locked for the drawing and unlocked before Direct3D reads.
        unsafe {
            if (self.gl.dx_lock)(self.interop, 1, &mut interop.0) == 0 {
                return Err(failed("the canvas is in use"));
            }
        }
        let mut fbo = Fbo { fbo: interop.1 as c_int, width: width as c_int, height: height as c_int, format: GL_RGBA8 };
        // Direct3D's first row is the top one, as is the first row libmpv writes unflipped.
        let (mut flip, mut wait) = (0, 1);
        let drawn = self.context.render(&mut [
            ffi::RenderParam { kind: ffi::render::OPENGL_FBO, data: std::ptr::from_mut(&mut fbo).cast() },
            int_param(ffi::render::FLIP_Y, &mut flip),
            int_param(ffi::render::BLOCK_FOR_TARGET_TIME, &mut wait),
            ffi::RenderParam { kind: 0, data: std::ptr::null_mut() },
        ]);
        // SAFETY: as above.
        unsafe { (self.gl.dx_unlock)(self.interop, 1, &mut interop.0) };
        drawn?;

        let Some(s) = &self.surfaces else { return Ok(()) };
        // All shown or queued: the UI is behind, and dropping this frame lets it catch up.
        let Some(slot) = s.slots.iter().find(|slot| !slot.busy.load(Ordering::Acquire)) else { return Ok(()) };
        // SAFETY: two textures of the same device, size and format; the handle is new and ours.
        let handle = unsafe {
            self.immediate.CopyResource(&slot.texture, &s.canvas);
            self.finish();
            let handle: HANDLE = slot.resource.CreateSharedHandle(None, GENERIC_ALL.0, None)?;
            OwnedHandle::from_raw_handle(handle.0)
        };
        slot.busy.store(true, Ordering::Release);
        let busy = slot.busy.clone();
        let release = Box::new(move || busy.store(false, Ordering::Release));
        sink.shared(SharedFrame { width, height, handle, release });
        // SAFETY: tells libmpv the frame is out, which keeps its timing estimate honest.
        unsafe { (self.context.core.api.render_swapped)(self.context.raw) };
        Ok(())
    }
}
