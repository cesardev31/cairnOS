//! Marco de ventana en una textura pequeña: conserva esquinas y estira bandas
//! uniformes en GPU. Una sola llamada de dibujo, sin nueve texturas ni copias CPU.
use smithay::backend::renderer::{
    element::memory::MemoryRenderBufferRenderElement,
    element::{Element, Id, Kind, RenderElement},
    gles::{GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType},
    glow::{GlowFrame, GlowRenderer},
    utils::{CommitCounter, DamageSet, OpaqueRegions},
};
use smithay::utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, Transform};
use std::{borrow::BorrowMut, cell::RefCell};

const SHADER: &str = "#version 100
//_DEFINES_
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
uniform sampler2D tex;
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec2 source_size;
uniform vec2 target_size;
uniform vec4 insets;
float source_at(float p, float source, float target, float leading, float trailing) {
    if (source == target || p < leading) return p;
    if (p >= target - trailing) return source - (target - p);
    return leading + (p - leading) * (source - leading - trailing) / (target - leading - trailing);
}
void main() {
    vec2 position = v_coords * target_size;
    vec2 mapped = vec2(
        source_at(position.x, source_size.x, target_size.x, insets.x, insets.z),
        source_at(position.y, source_size.y, target_size.y, insets.y, insets.w));
    gl_FragColor = texture2D(tex, mapped / source_size) * alpha;
}";

thread_local! {
    static PROGRAM: RefCell<Option<Option<GlesTexProgram>>> = const { RefCell::new(None) };
}

pub fn program(renderer: &mut GlowRenderer) -> Option<GlesTexProgram> {
    PROGRAM.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| {
                let gles: &mut GlesRenderer = renderer.borrow_mut();
                gles.compile_custom_texture_shader(
                    SHADER,
                    &[
                        UniformName::new("source_size", UniformType::_2f),
                        UniformName::new("target_size", UniformType::_2f),
                        UniformName::new("insets", UniformType::_4f),
                    ],
                )
                .map_err(|error| eprintln!("cairn-compositor: marco sin plantilla GPU: {error}"))
                .ok()
            })
            .clone()
    })
}

pub struct FrameElement {
    inner: MemoryRenderBufferRenderElement<GlowRenderer>,
    sliced: Option<(GlesTexProgram, Size<i32, Logical>, Size<i32, Logical>)>,
}

impl FrameElement {
    pub fn plain(inner: MemoryRenderBufferRenderElement<GlowRenderer>) -> Self {
        Self {
            inner,
            sliced: None,
        }
    }
    pub fn sliced(
        inner: MemoryRenderBufferRenderElement<GlowRenderer>,
        program: GlesTexProgram,
        source: Size<i32, Logical>,
        target: Size<i32, Logical>,
    ) -> Self {
        Self {
            inner,
            sliced: Some((program, source, target)),
        }
    }
}

impl Element for FrameElement {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.inner.opaque_regions(scale)
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlowRenderer> for FrameElement {
    fn draw(
        &self,
        frame: &mut GlowFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        if let Some((program, source, target)) = &self.sliced {
            let [left, top, right, bottom] = cairn_shell::decoration::FRAME_INSETS;
            let gles: &mut GlesFrame<'_, '_> = frame.borrow_mut();
            gles.override_default_tex_program(
                program.clone(),
                vec![
                    Uniform::new("source_size", (source.w as f32, source.h as f32)),
                    Uniform::new("target_size", (target.w as f32, target.h as f32)),
                    Uniform::new(
                        "insets",
                        (left as f32, top as f32, right as f32, bottom as f32),
                    ),
                ],
            );
        }
        let result = RenderElement::<GlowRenderer>::draw(
            &self.inner,
            frame,
            src,
            dst,
            damage,
            opaque_regions,
        );
        if self.sliced.is_some() {
            let gles: &mut GlesFrame<'_, '_> = frame.borrow_mut();
            gles.clear_tex_program_override();
        }
        result
    }
}

#[cfg(all(test, feature = "backend-drm"))]
mod tests {
    use super::*;
    use cairn_shell::{
        decoration::{self, Fill, FrameStyle},
        desktop_render::NoText,
    };
    use cairn_theme::colors::{Accent, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};
    use smithay::backend::renderer::{
        Bind, ExportMem, Offscreen, damage::OutputDamageTracker,
        element::memory::MemoryRenderBuffer, gles::GlesTexture,
    };
    use smithay::backend::{
        allocator::{Fourcc, gbm::GbmDevice},
        egl::{EGLContext, EGLDisplay},
    };
    use smithay::utils::DeviceFd;
    use std::os::fd::OwnedFd;

    fn pixels(
        renderer: &mut GlowRenderer,
        canvas: &cairn_shell::paint::Canvas,
        target_size: Size<i32, Logical>,
        program: Option<GlesTexProgram>,
    ) -> Vec<u8> {
        let source: Size<i32, Logical> = (canvas.width as i32, canvas.height as i32).into();
        let mut bytes = vec![0; canvas.width * canvas.height * 4];
        canvas.write_argb8888(&mut bytes);
        let buffer = MemoryRenderBuffer::from_slice(
            &bytes,
            Fourcc::Argb8888,
            (canvas.width as i32, canvas.height as i32),
            1,
            Transform::Normal,
            None,
        );
        let inner = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (0.0, 0.0),
            &buffer,
            None,
            Some(Rectangle::from_size(source.to_f64())),
            Some(target_size),
            Kind::Unspecified,
        )
        .unwrap();
        let element = match program {
            Some(program) => FrameElement::sliced(inner, program, source, target_size),
            None => FrameElement::plain(inner),
        };
        pixels_from_elements(renderer, &[element], target_size)
    }

    fn pixels_from_elements<E: RenderElement<GlowRenderer>>(
        renderer: &mut GlowRenderer,
        elements: &[E],
        target_size: Size<i32, Logical>,
    ) -> Vec<u8> {
        let mut texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, (target_size.w, target_size.h).into())
            .unwrap();
        let mut target = renderer.bind(&mut texture).unwrap();
        OutputDamageTracker::new((target_size.w, target_size.h), 1.0, Transform::Normal)
            .render_output(renderer, &mut target, 0, elements, [0.0; 4])
            .unwrap();
        let mapping = renderer
            .copy_framebuffer(
                &target,
                Rectangle::from_size((target_size.w, target_size.h).into()),
                Fourcc::Abgr8888,
            )
            .unwrap();
        renderer.map_texture(&mapping).unwrap().to_vec()
    }

    #[test]
    #[ignore = "requiere acceso a un render node de GPU; no cambia DRM/KMS ni la sesión"]
    fn la_plantilla_gpu_conserva_los_pixeles_del_marco() {
        let device = std::env::var("CAIRN_TEST_RENDER_NODE")
            .unwrap_or_else(|_| "/dev/dri/renderD128".into());
        let fd: OwnedFd = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(device)
            .unwrap()
            .into();
        let gbm = GbmDevice::new(DeviceFd::from(fd)).unwrap();
        let display = unsafe { EGLDisplay::new(gbm) }.unwrap();
        let context = EGLContext::new(&display).unwrap();
        let mut renderer = unsafe { GlowRenderer::new(context) }.unwrap();
        let program = program(&mut renderer).expect("el shader de plantilla debe compilar");
        let mut maximum = 0;
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let theme = theme_vars(mode, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
            for (w, h, fill) in [
                (700, 500, Fill::Glass),
                (1366, 768, Fill::SolidBody),
                (192, 400, Fill::Solid),
            ] {
                let style = FrameStyle {
                    title: String::new(),
                    active: false,
                    lights_hover: false, terminal_tabs: false, bare: false,
                    maximized: false,
                    fill, tabs: Vec::new(), tab: 0,
};
                let full = decoration::draw_frame_base(w, h, &style, &theme, &mut NoText);
                let (tw, th) = decoration::frame_template_size(w, h);
                let template = decoration::draw_frame_base(tw, th, &style, &theme, &mut NoText);
                let target_size = (full.width as i32, full.height as i32).into();
                let a = pixels(&mut renderer, &full, target_size, None);
                let b = pixels(&mut renderer, &template, target_size, Some(program.clone()));
                assert_eq!(a.len(), b.len());
                let error = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                maximum = maximum.max(error);
                assert!(error <= 2, "{mode:?} {fill:?} {w}x{h}: error GPU {error}");
            }
        }
        println!("{{\"gpu_cases\":6,\"maximum_channel_error\":{maximum}}}");
    }
    #[test]
    #[ignore = "requiere un render node; compara desenfoque parcial con recomposición completa"]
    fn el_dano_parcial_del_vidrio_conserva_el_resultado_completo() {
        use crate::backend::blur::Blur;
        let device = std::env::var("CAIRN_TEST_RENDER_NODE")
            .unwrap_or_else(|_| "/dev/dri/renderD128".into());
        let fd: OwnedFd = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(device)
            .unwrap()
            .into();
        let gbm = GbmDevice::new(DeviceFd::from(fd)).unwrap();
        let display = unsafe { EGLDisplay::new(gbm) }.unwrap();
        let context = EGLContext::new(&display).unwrap();
        let mut renderer = unsafe { GlowRenderer::new(context) }.unwrap();
        let mut incremental = Blur::new(&mut renderer).unwrap();
        let bytes: Vec<u8> = [70, 120, 200, 255]
            .into_iter()
            .cycle()
            .take(80 * 80 * 4)
            .collect();
        let buffer = MemoryRenderBuffer::from_slice(
            &bytes,
            Fourcc::Argb8888,
            (80, 80),
            1,
            Transform::Normal,
            None,
        );
        let mut maximum = 0;
        for (x, alpha) in [(0.0, 1.0), (32.0, 1.0), (32.0, 0.4), (32.0, 0.4)] {
            let element = MemoryRenderBufferRenderElement::from_buffer(
                &mut renderer,
                (x * 0.5, 10.0),
                &buffer,
                Some(alpha),
                None,
                None,
                Kind::Unspecified,
            )
            .unwrap();
            let below = [element];
            incremental
                .update(&mut renderer, &below, (320, 200).into())
                .unwrap();
            let mut full = Blur::new(&mut renderer).unwrap();
            full.update(&mut renderer, &below, (320, 200).into())
                .unwrap();
            let shapes = [(((0, 0, 320, 200), 0.0), 1.0)];
            let a = incremental.elements(&renderer, &shapes);
            let b = full.elements(&renderer, &shapes);
            let a = pixels_from_elements(&mut renderer, &a, (320, 200).into());
            let b = pixels_from_elements(&mut renderer, &b, (320, 200).into());
            let error = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            maximum = maximum.max(error);
            assert!(
                error <= 1,
                "x={x} alpha={alpha}: error de desenfoque {error}"
            );
        }
        println!("{{\"blur_gpu_cases\":4,\"maximum_channel_error\":{maximum}}}");
    }
}
