//! Recorte del contenido de las ventanas a la forma redondeada de su marco.
//!
//! Los clientes pintan rectángulos; sin esto, las esquinas inferiores de una
//! app sobresalen del marco.

use std::borrow::BorrowMut;
use std::cell::RefCell;

use smithay::backend::renderer::Texture;
use smithay::backend::renderer::element::surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::glow::{GlowFrame, GlowRenderer};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Transform};

/// `area` es la parte de la textura que se dibuja; `size`, lo que ocupa en
/// píxeles, y `clip`, el marco (posición y tamaño) respecto a su esquina.
const SHADER: &str = "#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec4 area;
uniform vec2 size;
uniform vec4 clip;
uniform float radius;
void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    vec2 half_size = clip.zw * 0.5;
    vec2 q = abs((v_coords - area.xy) / area.zw * size - clip.xy - half_size) - half_size + radius;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    gl_FragColor = color * alpha * clamp(0.5 - d, 0.0, 1.0);
}";

thread_local! {
    static PROGRAM: RefCell<Option<Option<GlesTexProgram>>> = const { RefCell::new(None) };
}

/// Programa de recorte del renderer de este hilo, compilado una vez.
pub fn program(renderer: &mut GlowRenderer) -> Option<GlesTexProgram> {
    PROGRAM.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| {
                let gles: &mut GlesRenderer = renderer.borrow_mut();
                let uniforms = [
                    UniformName::new("area", UniformType::_4f),
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("clip", UniformType::_4f),
                    UniformName::new("radius", UniformType::_1f),
                ];
                gles.compile_custom_texture_shader(SHADER, &uniforms)
                    .map_err(|error| eprintln!("cairn-compositor: recorte de ventanas: {error}"))
                    .ok()
            })
            .clone()
    })
}

/// Superficie recortada al rectángulo redondeado `clip`.
pub struct ClippedSurface {
    inner: WaylandSurfaceRenderElement<GlowRenderer>,
    program: GlesTexProgram,
    clip: Rectangle<i32, Physical>,
    radius: f32,
    scale: f64,
}

impl ClippedSurface {
    /// `clip` y `radius`, en píxeles de la salida a escala `scale`.
    pub fn new(
        inner: WaylandSurfaceRenderElement<GlowRenderer>,
        program: GlesTexProgram,
        clip: Rectangle<i32, Physical>,
        radius: f32,
        scale: f64,
    ) -> Self {
        Self { inner, program, clip, radius, scale }
    }
}

impl Element for ClippedSurface {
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

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    /// Lo opaco de la superficie que queda dentro del marco, sin las filas de
    /// las esquinas: ahí se ve lo que hay detrás.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let origin = self.inner.geometry(scale).loc;
        let inset = self.radius.ceil() as i32;
        let mut solid = self.clip;
        solid.loc -= origin;
        solid.loc.y += inset;
        solid.size.h = (solid.size.h - 2 * inset).max(0);
        self.inner
            .opaque_regions(scale)
            .iter()
            .filter_map(|region| region.intersection(solid))
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlowRenderer> for ClippedSurface {
    fn draw(
        &self,
        frame: &mut GlowFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let natural = self.inner.geometry(self.scale.into());
        let texture = match self.inner.texture() {
            WaylandSurfaceTexture::Texture(texture)
                if self.inner.transform() == Transform::Normal && !natural.is_empty() && !src.is_empty() =>
            {
                texture.size()
            }
            // Colores lisos y búferes girados: sin recorte.
            _ => return RenderElement::<GlowRenderer>::draw(&self.inner, frame, src, dst, damage, opaque_regions),
        };
        // Las animaciones escalan la superficie y el marco por igual.
        let fx = dst.size.w as f32 / natural.size.w as f32;
        let fy = dst.size.h as f32 / natural.size.h as f32;
        let (tw, th) = (texture.w as f64, texture.h as f64);
        let uniforms = vec![
            Uniform::new(
                "area",
                (
                    (src.loc.x / tw) as f32,
                    (src.loc.y / th) as f32,
                    (src.size.w / tw) as f32,
                    (src.size.h / th) as f32,
                ),
            ),
            Uniform::new("size", (dst.size.w as f32, dst.size.h as f32)),
            Uniform::new(
                "clip",
                (
                    (self.clip.loc.x - natural.loc.x) as f32 * fx,
                    (self.clip.loc.y - natural.loc.y) as f32 * fy,
                    self.clip.size.w as f32 * fx,
                    self.clip.size.h as f32 * fy,
                ),
            ),
            Uniform::new("radius", self.radius * fx.min(fy)),
        ];
        let gles: &mut GlesFrame<'_, '_> = frame.borrow_mut();
        gles.override_default_tex_program(self.program.clone(), uniforms);
        let result = RenderElement::<GlowRenderer>::draw(&self.inner, frame, src, dst, damage, opaque_regions);
        let gles: &mut GlesFrame<'_, '_> = frame.borrow_mut();
        gles.clear_tex_program_override();
        result
    }
}
