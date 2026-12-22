//! egui's own OpenGL painter on a surface without a window (EGL, for which
//! Mesa's software renderer is enough), as in Bluebox's screenshots.

use std::sync::Arc;

use khronos_egl as egl;
use nih_plug_egui::egui::{ClippedPrimitive, TexturesDelta};
use nih_plug_egui::egui_glow::{self, glow, glow::HasContext as _};

/// `EGL_PLATFORM_SURFACELESS_MESA`: a display without a window system.
const SURFACELESS: egl::Enum = 0x31DD;

type Egl = egl::DynamicInstance<egl::EGL1_5>;

pub struct Painter {
    size: [u32; 2],
    painter: egui_glow::Painter,
    egl: Egl,
    display: egl::Display,
    surface: egl::Surface,
    context: egl::Context,
}

impl Painter {
    /// Makes an OpenGL 3.2 core context, as the plugin's window has.
    pub fn new(w: usize, h: usize) -> Result<Self, String> {
        let error = |e: egl::Error| e.to_string();
        // SAFETY: the system's own library, loaded once per painter.
        let egl = unsafe { Egl::load_required() }.map_err(|e| e.to_string())?;
        // SAFETY: this platform takes no native display.
        let display = unsafe {
            egl.get_platform_display(SURFACELESS, egl::DEFAULT_DISPLAY, &[egl::ATTRIB_NONE])
        }
        .map_err(error)?;
        egl.initialize(display).map_err(error)?;
        let wanted = [
            [egl::SURFACE_TYPE, egl::PBUFFER_BIT],
            [egl::RENDERABLE_TYPE, egl::OPENGL_BIT],
            [egl::RED_SIZE, 8],
            [egl::GREEN_SIZE, 8],
            [egl::BLUE_SIZE, 8],
            [egl::ALPHA_SIZE, 8],
            [egl::DEPTH_SIZE, 24],
            [egl::STENCIL_SIZE, 8],
        ];
        let wanted = [wanted.as_flattened(), &[egl::NONE]].concat();
        let config = egl
            .choose_first_config(display, &wanted)
            .map_err(error)?
            .ok_or("no fitting EGL configuration")?;
        let size = [w, h].map(|n| n as egl::Int);
        let surface = egl
            .create_pbuffer_surface(
                display,
                config,
                &[egl::WIDTH, size[0], egl::HEIGHT, size[1], egl::NONE],
            )
            .map_err(error)?;
        egl.bind_api(egl::OPENGL_API).map_err(error)?;
        let version = [
            egl::CONTEXT_MAJOR_VERSION,
            3,
            egl::CONTEXT_MINOR_VERSION,
            2,
            egl::CONTEXT_OPENGL_PROFILE_MASK,
            egl::CONTEXT_OPENGL_CORE_PROFILE_BIT,
            egl::NONE,
        ];
        let context = egl
            .create_context(display, config, None, &version)
            .map_err(error)?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(error)?;
        // SAFETY: the context is current.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const _)
            })
        };
        #[allow(clippy::arc_with_non_send_sync)]
        let gl = Arc::new(gl);
        let painter = egui_glow::Painter::new(gl, "", None, false).map_err(|e| e.to_string())?;
        Ok(Self {
            size: [w as u32, h as u32],
            painter,
            egl,
            display,
            surface,
            context,
        })
    }

    pub fn textures(&mut self, delta: &TexturesDelta) {
        for (id, image) in &delta.set {
            self.painter.set_texture(*id, image);
        }
        for &id in &delta.free {
            self.painter.free_texture(id);
        }
    }

    /// Paints a frame as the window does and returns it as RGB, top row first.
    pub fn paint(&mut self, shapes: &[ClippedPrimitive], ppp: f32) -> Vec<u8> {
        self.painter.clear(self.size, [0.0, 0.0, 0.0, 1.0]);
        self.painter.paint_primitives(self.size, ppp, shapes);
        let [w, h] = self.size;
        let mut px = vec![0; (w * h * 4) as usize];
        let gl = self.painter.gl();
        // SAFETY: `px` holds one RGBA frame of the surface.
        let error = unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut px)),
            );
            gl.get_error()
        };
        assert_eq!(error, glow::NO_ERROR, "OpenGL error {error:#x}");
        px.chunks_exact(w as usize * 4)
            .rev()
            .flat_map(|row| row.as_chunks::<4>().0)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect()
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        self.painter.destroy();
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.destroy_surface(self.display, self.surface);
    }
}
