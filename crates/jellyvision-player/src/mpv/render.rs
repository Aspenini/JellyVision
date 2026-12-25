//! The render thread: sleeps until libmpv has a new frame, draws it, hands it to the sink.

use super::{Core, ffi, lock};
use crate::{FrameSink, PlayerError};
use std::ffi::{c_int, c_void};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;

/// Something that can draw libmpv's current frame at a size and deliver it.
pub(super) trait Target {
    fn context(&self) -> &Context;
    fn draw(&mut self, width: u32, height: u32, sink: &dyn FrameSink) -> Result<(), PlayerError>;
}

/// A libmpv render context. Used and dropped on the thread that made it.
pub(super) struct Context {
    pub core: Arc<Core>,
    pub raw: *mut ffi::RenderContext,
}

impl Context {
    pub fn new(
        core: Arc<Core>,
        api_type: &std::ffi::CStr,
        extra: Option<ffi::RenderParam>,
    ) -> Result<Self, PlayerError> {
        let mut params = vec![ffi::RenderParam { kind: ffi::render::API_TYPE, data: api_type.as_ptr() as *mut c_void }];
        params.extend(extra);
        params.push(ffi::RenderParam { kind: 0, data: std::ptr::null_mut() });
        let mut raw = std::ptr::null_mut();
        // SAFETY: a zero-terminated parameter list, read before returning.
        let code = unsafe { (core.api.render_create)(&mut raw, core.mpv, params.as_mut_ptr()) };
        core.check(code, "renderer")?;
        Ok(Self { core, raw })
    }

    pub fn render(&self, params: &mut [ffi::RenderParam]) -> Result<(), PlayerError> {
        debug_assert!(params.last().is_some_and(|p| p.kind == 0));
        // SAFETY: zero-terminated, and every pointer outlives the call.
        let code = unsafe { (self.core.api.render)(self.raw, params.as_mut_ptr()) };
        self.core.check(code, "draw")
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: once the callback is unset libmpv no longer touches the signal, and the context
        // is freed on the thread it was made on.
        unsafe {
            (self.core.api.render_set_callback)(self.raw, None, std::ptr::null_mut());
            (self.core.api.render_free)(self.raw);
        }
    }
}

#[derive(Default)]
struct Wanted {
    update: bool,
    resized: bool,
    size: (u32, u32),
    quit: bool,
}

#[derive(Default)]
struct Signal {
    wanted: Mutex<Wanted>,
    bell: Condvar,
}

pub(super) struct Renderer {
    signal: Arc<Signal>,
    thread: Option<JoinHandle<()>>,
    pub on_gpu: bool,
}

unsafe extern "C" fn on_update(signal: *mut c_void) {
    // SAFETY: points at the `Signal` the render thread keeps alive while the callback is set.
    let signal = unsafe { &*signal.cast::<Signal>() };
    lock(&signal.wanted).update = true;
    signal.bell.notify_one();
}

impl Renderer {
    /// Returns once the renderer is ready, or with why there is none.
    pub fn start(core: Arc<Core>, sink: Arc<dyn FrameSink>) -> Result<Self, PlayerError> {
        let signal = Arc::new(Signal::default());
        let (ready, started) = mpsc::channel();
        let thread = {
            let signal = signal.clone();
            std::thread::Builder::new()
                .name("mpv-render".into())
                .spawn(move || {
                    let (mut target, on_gpu) = match open(&core, &*sink) {
                        Ok(target) => target,
                        Err(e) => return drop(ready.send(Err(e))),
                    };
                    let ptr = Arc::as_ptr(&signal).cast_mut().cast::<c_void>();
                    // SAFETY: `signal` outlives `target`, whose drop unsets the callback.
                    unsafe { (core.api.render_set_callback)(target.context().raw, Some(on_update), ptr) };
                    let _ = ready.send(Ok(on_gpu));
                    run(&signal, &mut *target, &*sink);
                    drop(target);
                })
                .map_err(|e| PlayerError::Failed(e.to_string()))?
        };
        let on_gpu = started.recv().map_err(|_| PlayerError::Failed("renderer stopped".into()))??;
        Ok(Self { signal, thread: Some(thread), on_gpu })
    }

    pub fn resize(&self, width: u32, height: u32) {
        let mut wanted = lock(&self.signal.wanted);
        if wanted.size != (width, height) {
            wanted.size = (width, height);
            wanted.resized = true;
            self.signal.bell.notify_one();
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        lock(&self.signal.wanted).quit = true;
        self.signal.bell.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn open(core: &Arc<Core>, sink: &dyn FrameSink) -> Result<(Box<dyn Target>, bool), PlayerError> {
    #[cfg(windows)]
    if let Some(adapter) = sink.adapter() {
        // Hybrid laptops and remote sessions can't always share textures; the CPU path works anywhere.
        if let Ok(gpu) = super::gpu_windows::Gpu::new(core.clone(), adapter) {
            return Ok((Box::new(gpu), true));
        }
    }
    #[cfg(not(windows))]
    let _ = sink;
    Ok((Box::new(super::software::Software::new(core.clone())?), false))
}

fn run(signal: &Signal, target: &mut dyn Target, sink: &dyn FrameSink) {
    loop {
        let (update, resized, (w, h)) = {
            let mut wanted = lock(&signal.wanted);
            while !(wanted.update || wanted.resized || wanted.quit) {
                wanted = signal.bell.wait(wanted).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if wanted.quit {
                return;
            }
            (std::mem::take(&mut wanted.update), std::mem::take(&mut wanted.resized), wanted.size)
        };
        let context = target.context();
        // SAFETY: called on the render thread with a live context.
        let flags = if update { unsafe { (context.core.api.render_update)(context.raw) } } else { 0 };
        // Redrawing on a resize keeps a paused picture sharp.
        if (flags & ffi::render::UPDATE_FRAME != 0 || resized) && w >= 16 && h >= 16 {
            // One bad frame isn't worth stopping for: the next one tries again.
            let _ = target.draw(w, h, sink);
        }
    }
}

pub(super) fn int_param(kind: i32, value: &mut c_int) -> ffi::RenderParam {
    ffi::RenderParam { kind, data: std::ptr::from_mut(value).cast() }
}
