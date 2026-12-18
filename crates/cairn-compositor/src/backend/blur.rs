//! Vidrio: desenfoque del contenido situado detrás de las superficies que lo
//! piden mediante `ext-background-effect-v1`.
//!
//! Cada cuadro se compone en una textura todo lo que queda bajo las capas
//! superiores (ventanas y capas `Bottom`/`Background`). Después se desenfoca con
//! dual Kawase (escena a 1/2, 3 pases de bajada hasta 1/16 y 2 de subida,
//! resultado a 1/4 de resolución) y
//! se dibuja el recorte de cada región con saturación 1.9, debajo de la
//! superficie translúcida del cliente. Equivale a `backdrop-filter: blur(38px)
//! saturate(1.9)` del contrato visual.

use std::borrow::BorrowMut;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::gles::element::TextureShaderElement;
use smithay::backend::renderer::gles::{
    GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::glow::{GlowFrame, GlowRenderer};
use smithay::backend::renderer::{Bind, Frame, Offscreen, Renderer, Texture};
use smithay::utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, Transform};

use crate::scene::BACKGROUND_RGBA;

/// Desplazamiento de muestreo por pase; con 3 niveles desde 1/2 aproxima un desenfoque
/// gaussiano de ~38 px de radio CSS a 1:1.
const KAWASE_OFFSET: f32 = 2.6;
/// `saturate(1.9)` del contrato visual (`GLASS.saturate`).
const GLASS_SATURATE: f32 = 1.9;
const LEVELS: usize = 3;

const HEADER: &str = "#version 100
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
";

const DOWN: &str = "uniform vec2 halfpixel;
void main() {
    vec4 sum = texture2D(tex, v_coords) * 4.0;
    sum += texture2D(tex, v_coords - halfpixel);
    sum += texture2D(tex, v_coords + halfpixel);
    sum += texture2D(tex, v_coords + vec2(halfpixel.x, -halfpixel.y));
    sum += texture2D(tex, v_coords - vec2(halfpixel.x, -halfpixel.y));
    gl_FragColor = sum / 8.0 * alpha;
}";

const UP: &str = "uniform vec2 halfpixel;
void main() {
    vec4 sum = texture2D(tex, v_coords + vec2(-halfpixel.x * 2.0, 0.0));
    sum += texture2D(tex, v_coords + vec2(-halfpixel.x, halfpixel.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(0.0, halfpixel.y * 2.0));
    sum += texture2D(tex, v_coords + vec2(halfpixel.x, halfpixel.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(halfpixel.x * 2.0, 0.0));
    sum += texture2D(tex, v_coords + vec2(halfpixel.x, -halfpixel.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(0.0, -halfpixel.y * 2.0));
    sum += texture2D(tex, v_coords + vec2(-halfpixel.x, -halfpixel.y)) * 2.0;
    gl_FragColor = sum / 12.0 * alpha;
}";

// El recorte llega como un rectángulo: las esquinas se redondean aquí, con
// `area` (origen y tamaño en la textura), `size` y `radius` en píxeles.
const GLASS: &str = "uniform float saturation;
uniform vec4 area;
uniform vec2 size;
uniform float radius;
void main() {
    vec2 half_size = size * 0.5;
    vec2 q = abs((v_coords - area.xy) / area.zw * size - half_size) - half_size + radius;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    vec3 color = texture2D(tex, v_coords).rgb;
    float luma = dot(color, vec3(0.2126, 0.7152, 0.0722));
    color = clamp(mix(vec3(luma), color, saturation), 0.0, 1.0);
    gl_FragColor = vec4(color, 1.0) * alpha * clamp(0.5 - d, 0.0, 1.0);
}";

/// Contorno (x, y, ancho, alto) en la salida y radio de sus esquinas.
pub type GlassShape = ((i32, i32, i32, i32), f32);

/// Contorno con la opacidad de su superficie.
pub type FadedShape = (GlassShape, f32);

pub struct Blur {
    down: GlesTexProgram,
    up: GlesTexProgram,
    glass: GlesTexProgram,
    size: Size<i32, Physical>,
    scene: Option<GlesTexture>,
    scene_damage: Option<OutputDamageTracker>,
    levels: Vec<GlesTexture>,
    /// Estado de lo que hay debajo en el último desenfoque: si no cambia, se
    /// reutiliza el resultado y los elementos no generan daño.
    key: Vec<(Id, CommitCounter, Rectangle<i32, Physical>, u32, Transform, Rectangle<f64, Buffer>)>,
    /// Identificadores estables por región; se renuevan al recalcular.
    ids: Vec<Id>,
    /// Primera región libre en este cuadro: varias llamadas a `elements` (una
    /// por ventana) no comparten identificadores.
    next: usize,
}

impl Blur {
    pub fn new(renderer: &mut GlowRenderer) -> Result<Self, String> {
        let gles: &mut GlesRenderer = renderer.borrow_mut();
        let halfpixel = [UniformName::new("halfpixel", UniformType::_2f)];
        let compile = |gles: &mut GlesRenderer, body: &str, uniforms: &[UniformName<'_>]| {
            gles.compile_custom_texture_shader(format!("{HEADER}{body}"), uniforms)
                .map_err(|e| format!("shader de vidrio: {e}"))
        };
        Ok(Self {
            down: compile(gles, DOWN, &halfpixel)?,
            up: compile(gles, UP, &halfpixel)?,
            glass: compile(gles, GLASS, &[
                UniformName::new("saturation", UniformType::_1f),
                UniformName::new("area", UniformType::_4f),
                UniformName::new("size", UniformType::_2f),
                UniformName::new("radius", UniformType::_1f),
            ])?,
            size: Size::from((0, 0)),
            scene: None,
            scene_damage: None,
            levels: Vec::new(),
            key: Vec::new(),
            ids: Vec::new(),
            next: 0,
        })
    }

    fn ensure_textures(&mut self, renderer: &mut GlowRenderer, size: Size<i32, Physical>) -> Result<(), String> {
        if self.size == size && self.scene.is_some() {
            return Ok(());
        }
        let create = |renderer: &mut GlowRenderer, w: i32, h: i32| -> Result<GlesTexture, String> {
            Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, (w.max(1), h.max(1)).into())
                .map_err(|e| format!("textura de vidrio: {e}"))
        };
        self.scene = Some(create(renderer, size.w / 2, size.h / 2)?);
        self.scene_damage = Some(OutputDamageTracker::new((size.w / 2, size.h / 2), 0.5, Transform::Normal));
        self.levels.clear();
        for level in 1..=LEVELS {
            let div = 2 << level;
            self.levels.push(create(renderer, size.w / div, size.h / div)?);
        }
        self.size = size;
        Ok(())
    }

    /// Compone `below` y deja el resultado desenfocado en el primer nivel.
    pub fn update<E: RenderElement<GlowRenderer>>(
        &mut self,
        renderer: &mut GlowRenderer,
        below: &[E],
        size: Size<i32, Physical>,
    ) -> Result<(), String> {
        self.next = 0;
        let resized = self.size != size || self.scene.is_none();
        self.ensure_textures(renderer, size)?;
        let scale = Scale::from(1.0);
        let key: Vec<_> = below
            .iter()
            .map(|e| (e.id().clone(), e.current_commit(), e.geometry(scale), e.alpha().to_bits(), e.transform(), e.src()))
            .collect();
        if !resized && key == self.key {
            return Ok(());
        }
        self.key = key;
        let scene = self.scene.as_mut().expect("textura de escena");
        {
            let mut target = renderer.bind(scene).map_err(|e| e.to_string())?;
            // La textura persiste entre cuadros: edad 1, sin volver a dibujar
            // las regiones que siguen iguales o que están completamente tapadas.
            let changed = self.scene_damage.as_mut().expect("daño de la escena")
                .render_output(renderer, &mut target, 1, below, BACKGROUND_RGBA)
                .map_err(|e| format!("escena de vidrio: {e:?}"))?.damage.is_some();
            if !changed { return Ok(()); }
        }
        self.ids.clear();
        let gles: &mut GlesRenderer = renderer.borrow_mut();
        let scene = self.scene.as_ref().expect("textura de escena");
        pass(gles, scene, &mut self.levels[0], &self.down)?;
        for i in 1..LEVELS {
            let (src, dst) = self.levels.split_at_mut(i);
            pass(gles, &src[i - 1], &mut dst[0], &self.down)?;
        }
        for i in (0..LEVELS - 1).rev() {
            let (dst, src) = self.levels.split_at_mut(i + 1);
            pass(gles, &src[0], &mut dst[i], &self.up)?;
        }
        Ok(())
    }

    /// Elementos de vidrio para las formas dadas (coordenadas de la salida).
    pub fn elements(&mut self, renderer: &GlowRenderer, shapes: &[FadedShape]) -> Vec<GlassElement> {
        let texture = &self.levels[0];
        let tex_size = texture.size();
        let scale_x = tex_size.w as f64 / self.size.w.max(1) as f64;
        let scale_y = tex_size.h as f64 / self.size.h.max(1) as f64;
        let first = self.next;
        let shapes: Vec<_> = shapes.iter().filter(|((r, _), alpha)| r.2 > 0 && r.3 > 0 && *alpha > 0.0).collect();
        self.next += shapes.len();
        shapes
            .into_iter()
            .enumerate()
            .map(|(index, &(((x, y, w, h), radius), alpha))| {
                let rect: Rectangle<i32, Logical> = Rectangle::new((x, y).into(), (w, h).into());
                let index = first + index;
                if self.ids.len() <= index {
                    self.ids.push(Id::new());
                }
                let src = Rectangle::new(
                    (rect.loc.x as f64 * scale_x, rect.loc.y as f64 * scale_y).into(),
                    (rect.size.w as f64 * scale_x, rect.size.h as f64 * scale_y).into(),
                );
                let inner = TextureRenderElement::from_static_texture(
                    self.ids[index].clone(),
                    renderer.context_id(),
                    (rect.loc.x as f64, rect.loc.y as f64),
                    texture.clone(),
                    1,
                    Transform::Normal,
                    Some(alpha),
                    Some(src),
                    Some(rect.size),
                    None,
                    Kind::Unspecified,
                );
                let area = (
                    (src.loc.x / tex_size.w as f64) as f32,
                    (src.loc.y / tex_size.h as f64) as f32,
                    (src.size.w / tex_size.w as f64) as f32,
                    (src.size.h / tex_size.h as f64) as f32,
                );
                let uniforms = vec![
                    Uniform::new("saturation", GLASS_SATURATE),
                    Uniform::new("area", area),
                    Uniform::new("size", (w as f32, h as f32)),
                    Uniform::new("radius", radius),
                ];
                GlassElement {
                    id: self.ids[index].clone(),
                    inner: TextureShaderElement::new(inner, self.glass.clone(), uniforms),
                }
            })
            .collect()
    }
}

/// Recorte de vidrio. `TextureShaderElement` estrena identidad cada vez que se
/// crea y eso marcaría el vidrio como cambiado en todos los cuadros; este
/// conserva la suya mientras el desenfoque sea el mismo.
pub struct GlassElement {
    id: Id,
    inner: TextureShaderElement,
}

impl Element for GlassElement {
    fn id(&self) -> &Id {
        &self.id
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

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlowRenderer> for GlassElement {
    fn draw(
        &self,
        frame: &mut GlowFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        RenderElement::<GlowRenderer>::draw(&self.inner, frame, src, dst, damage, opaque_regions)
    }
}

/// Un pase de Kawase de `src` a `dst` (tamaño completo del destino).
fn pass(gles: &mut GlesRenderer, src: &GlesTexture, dst: &mut GlesTexture, program: &GlesTexProgram) -> Result<(), String> {
    let src_size = src.size();
    let dst_size = dst.size();
    let size: Size<i32, Physical> = (dst_size.w, dst_size.h).into();
    let halfpixel = (
        KAWASE_OFFSET * 0.5 / src_size.w.max(1) as f32,
        KAWASE_OFFSET * 0.5 / src_size.h.max(1) as f32,
    );
    let mut target = gles.bind(dst).map_err(|e| e.to_string())?;
    let mut frame = gles.render(&mut target, size, Transform::Normal).map_err(|e| e.to_string())?;
    let dest = Rectangle::from_size(size);
    frame
        .render_texture_from_to(
            src,
            Rectangle::from_size((src_size.w as f64, src_size.h as f64).into()),
            dest,
            &[dest],
            &[],
            Transform::Normal,
            1.0,
            Some(program),
            &[Uniform::new("halfpixel", halfpixel)],
        )
        .map_err(|e| e.to_string())?;
    // Mismo contexto GL: los pases siguientes se ordenan tras este sin valla.
    let _sync = frame.finish().map_err(|e| e.to_string())?;
    Ok(())
}
