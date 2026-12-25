//! Drawing on the CPU. Works everywhere; costs a copy of every frame.

use super::render::{Context, Target};
use super::{Core, ffi};
use crate::{FrameSink, MemoryFrame, PlayerError};
use std::ffi::c_int;
use std::sync::Arc;

/// Scaling and copying more than this on the CPU, sixty times a second, drops frames.
const MAX: (u32, u32) = (1920, 1080);

pub(super) struct Software(Context);

impl Software {
    pub fn new(core: Arc<Core>) -> Result<Self, PlayerError> {
        Context::new(core, c"sw", None).map(Self)
    }
}

/// `w` × `h` shrunk to fit `MAX`, rows a multiple of 64 bytes as libmpv's fast paths want.
fn fit(w: u32, h: u32) -> (u32, u32) {
    let scale = (MAX.0 as f64 / w as f64).min(MAX.1 as f64 / h as f64).min(1.0);
    let side = |n: u32| (n as f64 * scale).round() as u32;
    ((side(w) & !15).max(16), side(h).max(16))
}

impl Target for Software {
    fn context(&self) -> &Context {
        &self.0
    }

    fn draw(&mut self, width: u32, height: u32, sink: &dyn FrameSink) -> Result<(), PlayerError> {
        let (width, height) = fit(width, height);
        let mut stride = width as usize * 4;
        let mut pixels = sink.recycled().unwrap_or_default();
        pixels.resize(stride * height as usize, 0);
        let mut size = [width as c_int, height as c_int];
        self.0.render(&mut [
            ffi::RenderParam { kind: ffi::render::SW_SIZE, data: size.as_mut_ptr().cast() },
            ffi::RenderParam { kind: ffi::render::SW_FORMAT, data: c"bgr0".as_ptr().cast_mut().cast() },
            ffi::RenderParam { kind: ffi::render::SW_STRIDE, data: std::ptr::from_mut(&mut stride).cast() },
            ffi::RenderParam { kind: ffi::render::SW_POINTER, data: pixels.as_mut_ptr().cast() },
            ffi::RenderParam { kind: 0, data: std::ptr::null_mut() },
        ])?;
        sink.memory(MemoryFrame { width, height, pixels });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frames_keep_their_shape_and_stay_affordable() {
        assert_eq!(super::fit(3840, 2160), (1920, 1080));
        assert_eq!(super::fit(1283, 720), (1280, 720));
        assert_eq!(super::fit(1000, 3000), (352, 1080));
    }
}
