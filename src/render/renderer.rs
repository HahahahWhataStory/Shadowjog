//! Draws the picture on the graphics card: sprites as quads, then backgrounds and
//! color math, then the passes of an effect. Effects are WGSL files, and those
//! in the shaders folder are loaded again when they change.
use crate::assets::levels::PADDED;
use crate::assets::meshes::PACKED;
use crate::assets::sprites::{MASK, MASK_FOOT, MASK_WORDS, MASKS as MOST_MASKS};
use crate::devices::picture::{
    ATLAS, HEIGHT, MARGIN, Picture, REFLECTION_TOP, Row, SHEET_BYTES, SPRITES as COUNT, Sprite,
    TileSources, WIDTH,
};
use crate::host::Window;
use crate::render::overlay::Image;
use crate::render::wide::ROWS;
use crate::scripts::effects::{Art, PARAM_ROWS};
use std::{
    fs, mem,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
    time::SystemTime,
};
use wgpu::{
    TextureFormat as Format,
    rwh::{HasDisplayHandle, HasWindowHandle},
};

const FOLDER: &str = "shaders";
const EFFECTS: [(&str, &str); 4] = [
    ("sharp", include_str!("../../shaders/sharp.wgsl")),
    ("smooth", include_str!("../../shaders/smooth.wgsl")),
    ("crt", include_str!("../../shaders/crt.wgsl")),
    ("lights", include_str!("../../shaders/lights.wgsl")),
];
/// Passes before the last one can go beyond white.
const BETWEEN: Format = Format::Rgba16Float;
const SCENE: Format = Format::Rgba8Unorm;
const INFO: Format = Format::Rgba8Uint;
const SPRITES: Format = Format::R32Uint;
const DEPTH: Format = Format::Depth32Float;
/// The most sprites there can be beside the screen.
const BESIDE: usize = 1024;
/// Where the meshes begin in the buffer for mods, after the map and its sources.
const SURFACES: usize = 4 * PADDED * ROWS + 1024 * mem::size_of::<TileSources>();
/// The masks of actors follow the meshes.
const MASKS: usize = SURFACES + 4 * PACKED;
/// Bytes of the record `Wide` before the cells, and with them.
const WIDE_HEAD: usize = 16;
const WIDE: usize = WIDE_HEAD + 4 * PADDED * ROWS;
type Result<T = ()> = std::result::Result<T, String>;

struct Effect {
    name: String,
    /// Time of the file, if there is one.
    changed: Option<SystemTime>,
    passes: Vec<wgpu::RenderPipeline>,
}
/// Images with one pixel for each of the game's.
struct Layers {
    sprites: wgpu::TextureView,
    sprite_group: wgpu::BindGroup,
    depth: wgpu::TextureView,
    scene: wgpu::Texture,
    background: wgpu::Texture,
    info: wgpu::Texture,
    world: wgpu::Texture,
}
impl Layers {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, margin: i32) -> Self {
        let size = (width(margin), HEIGHT as u32);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let target = |format| texture(device, size, format, usage);
        // The sprite and depth targets are reused for the taller reflection pass.
        let tall = (size.0, size.1 + REFLECTION_TOP as u32);
        let sprites = view(&texture(device, tall, SPRITES, usage));
        Self {
            sprite_group: group(
                device,
                layout,
                vec![wgpu::BindingResource::TextureView(&sprites)],
            ),
            sprites,
            depth: view(&texture(device, tall, DEPTH, wgpu::TextureUsages::empty())),
            world: texture(device, tall, SCENE, usage),
            scene: target(SCENE),
            background: target(SCENE),
            info: target(INFO),
        }
    }
}
fn width(margin: i32) -> u32 {
    (WIDTH as i32 + 2 * margin) as u32
}
/// Non-map side treatments. Value 1 in the shader is reserved for live maps.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum Sides {
    Black = 0,
    Card = 2,
    Title = 3,
}
struct ScenePass {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    output: wgpu::Texture,
}

pub struct Renderer {
    mod_layout: wgpu::BindGroupLayout,
    mod_frame: wgpu::Buffer,
    mod_data: wgpu::Buffer,
    mod_tiles: wgpu::Buffer,
    // Remember failed compilations too, until a script reload or width change.
    mod_pass: Option<(Rc<Art>, Option<ScenePass>)>,
    mod_active: bool,
    pub sides: Sides,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    format: Format,
    /// The first error outside of an effect.
    failure: Arc<Mutex<Option<String>>>,

    rows: wgpu::Buffer,
    memory: wgpu::Buffer,
    palettes: wgpu::Buffer,
    sprites: wgpu::Buffer,
    /// The tile memory in the buffer. Its address tells whether it changed.
    loaded: Option<Rc<[u8]>>,
    wide: wgpu::Buffer,
    /// The same for the scene's map.
    loaded_map: Option<Rc<[u16]>>,
    loaded_surfaces: Option<Rc<[u32]>>,
    data_layout: wgpu::BindGroupLayout,
    sprite_layout: wgpu::BindGroupLayout,
    draw_sprites: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    compose_world: wgpu::RenderPipeline,

    /// Columns on each side of the game's screen.
    margin: i32,
    layers: Layers,
    frame: wgpu::Buffer,
    samplers: [wgpu::Sampler; 2],
    effect_layout: wgpu::BindGroupLayout,
    effect: Effect,
    /// Results of the passes before the last one.
    between: Vec<wgpu::Texture>,
    overlay_layout: wgpu::BindGroupLayout,
    draw_overlay: wgpu::RenderPipeline,
    /// A menu over the picture.
    overlay: Option<wgpu::Texture>,
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(FOLDER).join(name).with_extension("wgsl")
}
fn changed(name: &str) -> Option<SystemTime> {
    fs::metadata(path(name)).and_then(|m| m.modified()).ok()
}
/// The effects built in, then others in the folder.
pub fn names() -> Vec<String> {
    let mut names: Vec<_> = EFFECTS.iter().map(|(name, _)| name.to_string()).collect();
    let files = fs::read_dir(FOLDER).into_iter().flatten().flatten();
    let mut others: Vec<_> = files
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wgsl"))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_string()))
        .filter(|name| !names.contains(name))
        .collect();
    others.sort();
    names.append(&mut others);
    names
}
/// Names of the fragment functions, in the order of the file.
fn passes(source: &str) -> Vec<String> {
    let code: Vec<_> = source
        .lines()
        .map(|l| l.split("//").next().unwrap())
        .collect();
    let code = code.join("\n");
    code.split("@fragment")
        .skip(1)
        .filter_map(|s| s.split_once("fn ")?.1.split_once('('))
        .map(|(name, _)| name.trim().to_string())
        .collect()
}
fn texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: Format,
    extra: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
fn view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&Default::default())
}
fn buffer(device: &wgpu::Device, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
fn layout(
    device: &wgpu::Device,
    stages: wgpu::ShaderStages,
    types: &[wgpu::BindingType],
) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = types
        .iter()
        .zip(0..)
        .map(|(&ty, binding)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stages,
            ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}
fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: Vec<wgpu::BindingResource>,
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .into_iter()
        .zip(0..)
        .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}
fn sampled(sample_type: wgpu::TextureSampleType) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}
fn bound(ty: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}
/// A pipeline that covers the target, or one that draws sprites with a depth test.
fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    [vertex, fragment]: [&str; 2],
    groups: &[&wgpu::BindGroupLayout],
    targets: &[Format],
    sprites: bool,
) -> wgpu::RenderPipeline {
    let groups: Vec<_> = groups.iter().map(|g| Some(*g)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &groups,
        immediate_size: 0,
    });
    let targets: Vec<_> = targets.iter().map(|&f| Some(f.into())).collect();
    let attributes = wgpu::vertex_attr_array![0 => Sint32x2, 1 => Uint32x4];
    let instances = [Some(wgpu::VertexBufferLayout {
        array_stride: mem::size_of::<Sprite>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &attributes,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: if sprites { &instances } else { &[] },
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: sprites.then(|| wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}
fn clear(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })
}

impl Renderer {
    /// Draw into the window, or without one for captures only. The window has
    /// to outlive the renderer.
    pub fn new(window: Option<&Window>, effect: &str) -> Result<Self> {
        // Concurrent Vulkan probes can crash in the driver on Linux hosts
        // without GPU access. The game itself opens one renderer at a time.
        #[cfg(all(test, target_os = "linux"))]
        static PROBE: Mutex<()> = Mutex::new(());
        #[cfg(all(test, target_os = "linux"))]
        let _probe = PROBE.lock().unwrap_or_else(|e| e.into_inner());
        let text = |e: &dyn std::fmt::Display| e.to_string();
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
        let surface = window
            .map(|w| {
                #[cfg(target_os = "linux")]
                let w = &w.native;
                let target = wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(w.display_handle().map_err(|e| text(&e))?.as_raw()),
                    raw_window_handle: w.window_handle().map_err(|e| text(&e))?.as_raw(),
                };
                // SAFETY: the handles are those of an open window. Host drops
                // its renderer before the window.
                unsafe { instance.create_surface_unsafe(target) }.map_err(|e| text(&e))
            })
            .transpose()?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface.as_ref(),
            ..Default::default()
        }))
        .map_err(|e| text(&e))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| text(&e))?;
        let card = adapter.get_info();
        println!("Graphics: {} ({})", card.name, card.backend);

        let failure = Arc::new(Mutex::new(None));
        let (uncaptured, lost) = (failure.clone(), failure.clone());
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            uncaptured.lock().unwrap().get_or_insert(e.to_string());
        }));
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                lost.lock().unwrap().get_or_insert(message);
            }
        });

        let surface = surface
            .map(|surface| {
                let caps = surface.get_capabilities(&adapter);
                let mut config = surface
                    .get_default_config(&adapter, 1, 1)
                    .ok_or("the window cannot be drawn to")?;
                // The game's colors are meant for the screen as they are.
                config.format = config.format.remove_srgb_suffix();
                if !caps.formats.contains(&config.format) {
                    return Err("no plain color format".to_string());
                }
                // Host keeps the time. Waiting for the screen would slow the sound.
                if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                    config.present_mode = wgpu::PresentMode::Mailbox
                }
                Ok((surface, config))
            })
            .transpose()?;
        let format = surface.as_ref().map_or(SCENE, |(_, c)| c.format);

        let storage = wgpu::BufferUsages::STORAGE;
        let read = bound(wgpu::BufferBindingType::Storage { read_only: true });
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let data_layout = layout(&device, both, &[read; 4]);
        let uint = sampled(wgpu::TextureSampleType::Uint);
        let float = sampled(wgpu::TextureSampleType::Float { filterable: true });
        let sprite_layout = layout(&device, both, &[uint]);
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let uniform = bound(wgpu::BufferBindingType::Uniform);
        let effect_layout = layout(
            &device,
            both,
            &[uniform, float, float, uint, float, sampler, sampler],
        );

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene.wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "const EXTRA_ROWS = {REFLECTION_TOP}i;\nconst BORDER = {MARGIN}i;\n{}",
                    include_str!("scene.wgsl")
                )
                .into(),
            ),
        });
        let draw_sprites = pipeline(
            &device,
            &module,
            ["sprite_corner", "sprite_pixel"],
            &[&data_layout],
            &[SPRITES],
            true,
        );
        let compose = pipeline(
            &device,
            &module,
            ["whole", "compose"],
            &[&data_layout, &sprite_layout],
            &[SCENE, SCENE, INFO],
            false,
        );
        let compose_world = pipeline(
            &device,
            &module,
            ["whole", "compose_world"],
            &[&data_layout, &sprite_layout],
            &[SCENE],
            false,
        );
        let overlay_layout = layout(&device, both, &[float]);
        let module = device.create_shader_module(wgpu::include_wgsl!("overlay.wgsl"));
        let draw_overlay = pipeline(
            &device,
            &module,
            ["corner", "pixel"],
            &[&overlay_layout],
            &[format],
            false,
        );
        let samplers = [wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest].map(|filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        });
        let mut renderer = Self {
            mod_layout: layout(&device, both, &[uniform, float, read, float]),
            mod_tiles: buffer(&device, MASKS + 4 * MASK_WORDS * MOST_MASKS, storage),
            mod_frame: buffer(&device, 16, wgpu::BufferUsages::UNIFORM),
            mod_data: buffer(&device, 16 * (1 + PARAM_ROWS), wgpu::BufferUsages::UNIFORM),
            mod_pass: None,
            mod_active: false,
            rows: buffer(&device, HEIGHT * mem::size_of::<Row>(), storage),
            memory: buffer(&device, SHEET_BYTES + ATLAS, storage),
            palettes: buffer(&device, 512, storage),
            sprites: buffer(
                &device,
                (COUNT + 2 * BESIDE) * mem::size_of::<Sprite>(),
                wgpu::BufferUsages::VERTEX,
            ),
            loaded: None,
            wide: buffer(&device, WIDE, storage),
            loaded_map: None,
            loaded_surfaces: None,
            data_layout,
            layers: Layers::new(&device, &sprite_layout, 0),
            margin: 0,
            sides: Sides::Black,
            sprite_layout,
            draw_sprites,
            compose,
            compose_world,
            frame: buffer(&device, 16, wgpu::BufferUsages::UNIFORM),
            samplers,
            effect_layout,
            effect: Effect {
                name: String::new(),
                changed: None,
                passes: vec![],
            },
            between: vec![],
            overlay_layout,
            draw_overlay,
            overlay: None,
            surface,
            format,
            failure,
            device,
            queue,
        };
        renderer.effect = renderer.load(effect)?;
        renderer.check()?;
        Ok(renderer)
    }
    fn check(&self) -> Result {
        self.failure.lock().unwrap().take().map_or(Ok(()), Err)
    }
    pub fn effect(&self) -> &str {
        &self.effect.name
    }
    fn load(&self, name: &str) -> Result<Effect> {
        // The time comes first, so that a later change is not missed.
        let changed = changed(name);
        let built_in = EFFECTS.iter().find(|(n, _)| *n == name);
        let source = match (changed, built_in) {
            (Some(_), _) => fs::read_to_string(path(name)).map_err(|e| e.to_string())?,
            (None, Some((_, source))) => source.to_string(),
            (None, None) => {
                return Err(format!("Unknown shader {name}. Try {}", names().join(", ")));
            }
        };
        let passes = self.compile(name, &source, false)?;
        Ok(Effect {
            name: name.into(),
            changed,
            passes,
        })
    }
    fn compile(
        &self,
        name: &str,
        source: &str,
        scene_pass: bool,
    ) -> Result<Vec<wgpu::RenderPipeline>> {
        let mut layouts = vec![&self.effect_layout];
        let (extra, passes, format) = if scene_pass {
            layouts.push(&self.mod_layout);
            (
                format!(
                    "const PARAM_ROWS = {PARAM_ROWS}u;\nconst MAP_BORDER = {}i;\nconst MAP_SIZE = vec2i({PADDED}, {ROWS});\n\
                     const SURFACES = {}u;\nconst MESHES = {}u;\n\
                     const MASKS = {}u;\nconst MASK = {MASK}i;\n\
                     const MASK_FOOT = vec2i({}, {});\n{}",
                    crate::assets::levels::BORDER,
                    SURFACES / 4,
                    crate::assets::meshes::MOST,
                    MASKS / 4,
                    MASK_FOOT[0],
                    MASK_FOOT[1],
                    include_str!("mod_effect.wgsl")
                ),
                vec!["mod_pixel".to_owned()],
                SCENE,
            )
        } else {
            (String::new(), passes(source), self.format)
        };
        if passes.is_empty() {
            return Err(format!("Shader {name} has no @fragment function"));
        }
        let prelude = format!(
            "const SIZE = vec2f({}.0, {HEIGHT}.0);\n{}{extra}",
            width(self.margin),
            include_str!("effect.wgsl")
        );
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(format!("{prelude}{source}").into()),
            });
        // Say where an error is in the effect's own file.
        let info = pollster::block_on(module.get_compilation_info());
        let errors: Vec<_> = info
            .messages
            .iter()
            .filter(|m| m.message_type == wgpu::CompilationMessageType::Error)
            .map(|m| match m.location {
                Some(at) => {
                    let line = (at.line_number as usize).saturating_sub(prelude.lines().count());
                    format!("line {line}: {}", m.message)
                }
                None => m.message.clone(),
            })
            .collect();
        let pipelines = if errors.is_empty() {
            let last = passes.len() - 1;
            let one = |(i, pass): (usize, &String)| {
                pipeline(
                    &self.device,
                    &module,
                    ["effect_corner", pass],
                    &layouts,
                    &[if i == last { format } else { BETWEEN }],
                    false,
                )
            };
            passes.iter().enumerate().map(one).collect()
        } else {
            vec![]
        };
        let invalid = pollster::block_on(scope.pop());
        if !errors.is_empty() {
            return Err(format!("Shader {name}: {}", errors.join("\n")));
        }
        if let Some(e) = invalid {
            return Err(format!("Shader {name}: {e}"));
        }
        Ok(pipelines)
    }
    /// Use another effect. If it has a mistake, the old one stays.
    pub fn choose(&mut self, name: &str) -> Result {
        self.effect = self.load(name)?;
        Ok(())
    }
    /// Show more of the scene at both sides.
    pub fn set_wide(&mut self, on: bool) -> Result {
        let margin = if on { MARGIN } else { 0 };
        if margin == self.margin {
            return Ok(());
        }
        self.mod_pass = None;
        self.mod_active = false;
        self.margin = margin;
        self.layers = Layers::new(&self.device, &self.sprite_layout, margin);
        // Effects have the size as a constant. The file may have a mistake by now.
        let name = self.effect.name.clone();
        self.choose(&name).or_else(|e| {
            eprintln!("{e}");
            self.choose(EFFECTS[0].0)
        })
    }
    /// Put a menu over the picture, or take it away.
    pub fn set_overlay(&mut self, image: Option<&Image>) {
        self.overlay = image.map(|image| {
            self.upload(
                (image.width as u32, image.height as u32),
                bytemuck::cast_slice(&image.pixels),
            )
        });
    }
    fn upload(&self, size: (u32, u32), pixels: &[u8]) -> wgpu::Texture {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let target = texture(&self.device, size, SCENE, usage);
        self.queue.write_texture(
            target.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.0),
                rows_per_image: None,
            },
            target.size(),
        );
        target
    }
    /// Load the effect again if its file is new. A mistake in it leaves the old one.
    pub fn reload(&mut self) {
        let changed = changed(&self.effect.name);
        if changed == self.effect.changed {
            return;
        }
        match self.load(&self.effect.name) {
            Ok(effect) => {
                println!("Shader {} loaded again", effect.name);
                self.effect = effect
            }
            Err(e) => {
                eprintln!("{e}");
                self.effect.changed = changed
            }
        }
    }

    /// Send the picture to the card and draw the scene and its layers.
    fn draw_scene(&mut self, picture: &Picture) {
        let memory = &picture.memory;
        if !self.loaded.as_ref().is_some_and(|m| Rc::ptr_eq(m, memory)) {
            self.queue.write_buffer(&self.memory, 0, memory);
            self.queue
                .write_buffer(&self.memory, SHEET_BYTES as u64, &picture.atlas);
            self.loaded = Some(memory.clone())
        }
        let queue = &self.queue;
        queue.write_buffer(&self.rows, 0, bytemuck::cast_slice(&picture.rows));
        queue.write_buffer(&self.palettes, 0, bytemuck::cast_slice(&picture.colors));
        let mut sprites = picture.sprites.clone();
        let mut head = [self.margin, self.sides as i32, 0, 0];
        if let Some(map) = &picture.map
            && !map.covered
            && (self.margin > 0 || map.effect.is_some())
        {
            let [x, y] = map.camera;
            head = [self.margin, 1, x, y];
            if self.margin > 0 {
                sprites.extend(map.sprites.iter().take(BESIDE).map(|s| s.1));
            }
            let cells = &map.cells;
            let loaded = self.loaded_map.as_ref();
            if !loaded.is_some_and(|m| Rc::ptr_eq(m, cells)) {
                queue.write_buffer(&self.wide, WIDE_HEAD as u64, bytemuck::cast_slice(cells));
                if let Some(tiles) = &map.sources {
                    queue.write_buffer(&self.mod_tiles, 0, bytemuck::cast_slice(cells));
                    queue.write_buffer(
                        &self.mod_tiles,
                        (4 * PADDED * ROWS) as u64,
                        bytemuck::cast_slice(tiles),
                    );
                }
                self.loaded_map = Some(cells.clone())
            }
            let same = match (&self.loaded_surfaces, &map.surfaces) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            };
            if !same {
                let none = vec![0; PACKED];
                let words = map.surfaces.as_deref().unwrap_or(&none);
                queue.write_buffer(
                    &self.mod_tiles,
                    SURFACES as u64,
                    bytemuck::cast_slice(words),
                );
                self.loaded_surfaces.clone_from(&map.surfaces)
            }
        }
        let screen_count = sprites.len() as u32;
        let world = picture
            .map
            .as_ref()
            .filter(|m| !m.covered && m.effect.is_some());
        if let Some(map) = world {
            sprites.extend(map.actors.iter().take(BESIDE).map(|s| Sprite {
                y: s.y + REFLECTION_TOP,
                ..*s
            }));
        }
        queue.write_buffer(&self.wide, 0, bytemuck::cast_slice(&head));
        queue.write_buffer(&self.sprites, 0, bytemuck::cast_slice(&sprites));
        let data = group(
            &self.device,
            &self.data_layout,
            [&self.rows, &self.memory, &self.palettes, &self.wide]
                .map(wgpu::Buffer::as_entire_binding)
                .to_vec(),
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let layers = &self.layers;
        let draw_sprites = |encoder: &mut wgpu::CommandEncoder, instances| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[clear(&layers.sprites)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &layers.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.draw_sprites);
            pass.set_bind_group(0, &data, &[]);
            pass.set_vertex_buffer(0, self.sprites.slice(..));
            pass.draw(0..4, instances)
        };
        draw_sprites(&mut encoder, 0..screen_count);
        {
            let targets = [&layers.scene, &layers.background, &layers.info].map(view);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &targets.each_ref().map(clear),
                ..Default::default()
            });
            pass.set_pipeline(&self.compose);
            pass.set_bind_group(0, &data, &[]);
            pass.set_bind_group(1, &layers.sprite_group, &[]);
            pass.draw(0..3, 0..1)
        }
        if world.is_some() {
            draw_sprites(&mut encoder, screen_count..sprites.len() as u32);
            let output = view(&layers.world);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[clear(&output)],
                ..Default::default()
            });
            pass.set_pipeline(&self.compose_world);
            pass.set_bind_group(0, &data, &[]);
            pass.set_bind_group(1, &layers.sprite_group, &[]);
            pass.draw(0..3, 0..1)
        }
        self.queue.submit([encoder.finish()]);
    }
    fn scene_pass(&self, art: &Art) -> Result<ScenePass> {
        let pipeline = self.compile(&art.name, &art.source, true)?.remove(0);
        let texture_view = view(&self.upload(art.size, &art.rgba));
        let bindings = group(
            &self.device,
            &self.mod_layout,
            vec![
                self.mod_data.as_entire_binding(),
                wgpu::BindingResource::TextureView(&texture_view),
                self.mod_tiles.as_entire_binding(),
                wgpu::BindingResource::TextureView(&view(&self.layers.world)),
            ],
        );
        let output = texture(
            &self.device,
            (width(self.margin), HEIGHT as u32),
            SCENE,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        Ok(ScenePass {
            pipeline,
            bindings,
            output,
        })
    }

    fn draw_mod(&mut self, picture: &Picture) {
        self.mod_active = false;
        let Some(map) = picture.map.as_ref().filter(|m| !m.covered) else {
            return;
        };
        let Some(effect) = &map.effect else { return };
        if !self
            .mod_pass
            .as_ref()
            .is_some_and(|(art, _)| Rc::ptr_eq(art, &effect.art))
        {
            let pass = self
                .scene_pass(&effect.art)
                .inspect_err(|e| eprintln!("{e}"))
                .ok();
            self.mod_pass = Some((effect.art.clone(), pass));
        }
        let Some((_, Some(pass))) = &self.mod_pass else {
            return;
        };
        let n = effect.frame as f32;
        let frame = [width(self.margin) as f32, HEIGHT as f32, n / 60.0988, n];
        let data = [
            map.camera[0] as f32,
            map.camera[1] as f32,
            self.margin as f32,
            map.scene_id as f32,
        ];
        self.queue
            .write_buffer(&self.mod_frame, 0, bytemuck::cast_slice(&frame));
        self.queue
            .write_buffer(&self.mod_data, 0, bytemuck::cast_slice(&data));
        self.queue
            .write_buffer(&self.mod_data, 16, bytemuck::cast_slice(&effect.params));
        let masks = &effect.masks[..effect.masks.len().min(MASK_WORDS * MOST_MASKS)];
        self.queue
            .write_buffer(&self.mod_tiles, MASKS as u64, bytemuck::cast_slice(masks));
        let scene = view(&self.layers.scene);
        let inputs = self.inputs(&self.mod_frame, &scene, &scene);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let output = view(&pass.output);
            let mut draw = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[clear(&output)],
                ..Default::default()
            });
            draw.set_pipeline(&pass.pipeline);
            draw.set_bind_group(0, &inputs, &[]);
            draw.set_bind_group(1, &pass.bindings, &[]);
            draw.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.mod_active = true;
    }

    fn inputs(
        &self,
        frame: &wgpu::Buffer,
        scene: &wgpu::TextureView,
        previous: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        use wgpu::BindingResource::{Sampler, TextureView};
        group(
            &self.device,
            &self.effect_layout,
            vec![
                frame.as_entire_binding(),
                TextureView(scene),
                TextureView(&view(&self.layers.background)),
                TextureView(&view(&self.layers.info)),
                TextureView(previous),
                Sampler(&self.samplers[0]),
                Sampler(&self.samplers[1]),
            ],
        )
    }

    /// Run the effect into the middle of the target, with bars at two sides.
    fn draw_effect(&mut self, target: &wgpu::Texture, number: usize) {
        let (width, height) = (target.width() as f32, target.height() as f32);
        let columns = if self.surface.is_some() {
            crate::devices::picture::display_width(self.margin != 0)
        } else {
            self::width(self.margin) as f32
        };
        let scale = (width / columns).min(height / HEIGHT as f32);
        let w = (columns * scale).round().clamp(1., width);
        let h = (HEIGHT as f32 * scale).round().clamp(1., height);
        let (x, y) = (((width - w) / 2.).floor(), ((height - h) / 2.).floor());
        // Always the same for a frame, also in captures.
        let time = number as f32 / 60.0988;
        let frame = [w, h, time, number as f32];
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::cast_slice(&frame));

        let last = self.effect.passes.len() - 1;
        let size = (w as u32, h as u32);
        self.between.truncate(last);
        self.between.retain(|t| (t.width(), t.height()) == size);
        while self.between.len() < last {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING;
            self.between
                .push(texture(&self.device, size, BETWEEN, usage))
        }
        let scene = view(match &self.mod_pass {
            Some((_, Some(pass))) if self.mod_active => &pass.output,
            _ => &self.layers.scene,
        });
        let mut previous = scene.clone();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (i, pipeline) in self.effect.passes.iter().enumerate() {
            let inputs = self.inputs(&self.frame, &scene, &previous);
            let output = view(self.between.get(i).unwrap_or(target));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[clear(&output)],
                ..Default::default()
            });
            if i == last {
                pass.set_viewport(x, y, w, h, 0., 1.)
            }
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &inputs, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            previous = output
        }
        if let Some(overlay) = &self.overlay {
            // Whole pixels, in the middle, unless the window is very small.
            let size = [overlay.width(), overlay.height()].map(|v| v as f32);
            let fit = (width / size[0]).min(height / size[1]);
            let [w, h] = size.map(|v| v * scale.floor().max(1.).min(fit));
            let image = wgpu::BindingResource::TextureView(&view(overlay));
            let inputs = group(&self.device, &self.overlay_layout, vec![image]);
            let output = view(target);
            let mut over = clear(&output).unwrap();
            over.ops.load = wgpu::LoadOp::Load;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(over)],
                ..Default::default()
            });
            let (x, y) = (((width - w) / 2.).floor(), ((height - h) / 2.).floor());
            pass.set_viewport(x, y, w, h, 0., 1.);
            pass.set_pipeline(&self.draw_overlay);
            pass.set_bind_group(0, &inputs, &[]);
            pass.draw(0..3, 0..1)
        }
        self.queue.submit([encoder.finish()]);
    }
    /// Show the picture in a window of this size. An error means that the card
    /// cannot be used any more.
    pub fn present(&mut self, picture: &Picture, number: usize, size: (usize, usize)) -> Result {
        use wgpu::CurrentSurfaceTexture::*;
        self.draw_scene(picture);
        self.draw_mod(picture);
        let (width, height) = (size.0 as u32, size.1 as u32);
        // A minimized window has no size.
        if let Some((surface, config)) = &mut self.surface
            && width * height > 0
        {
            if (config.width, config.height) != (width, height) {
                (config.width, config.height) = (width, height);
                surface.configure(&self.device, config)
            }
            match surface.get_current_texture() {
                Success(image) | Suboptimal(image) => {
                    self.draw_effect(&image.texture, number);
                    self.queue.present(image)
                }
                // Set it up again for the next frame.
                Outdated | Lost => config.width = 0,
                Timeout | Occluded | Validation => {}
            }
        }
        self.check()
    }
    /// The picture last drawn, with its effect, as red, green and blue.
    pub fn capture(&mut self, number: usize) -> Result<(u32, u32, Vec<u8>)> {
        let size = match &self.surface {
            Some((_, c)) if c.width > 1 => (c.width, c.height),
            _ => (4 * width(self.margin), 4 * HEIGHT as u32),
        };
        let target = texture(
            &self.device,
            size,
            self.format,
            wgpu::TextureUsages::COPY_SRC,
        );
        self.draw_effect(&target, number);
        let mut pixels = self.read(&target)?;
        if self.format == Format::Bgra8Unorm {
            pixels.chunks_exact_mut(3).for_each(|c| c.swap(0, 2))
        }
        Ok((size.0, size.1, pixels))
    }
    /// The first three of four bytes of each pixel.
    fn read(&self, source: &wgpu::Texture) -> Result<Vec<u8>> {
        let row = 4 * source.width();
        let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let copy = buffer(
            &self.device,
            (stride * source.height()) as usize,
            wgpu::BufferUsages::MAP_READ,
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            source.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &copy,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            source.size(),
        );
        self.queue.submit([encoder.finish()]);
        copy.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        self.check()?;
        let bytes = copy
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        Ok(bytes
            .chunks_exact(stride as usize)
            .flat_map(|line| line[..row as usize].chunks_exact(4))
            .flat_map(|c| [c[0], c[1], c[2]])
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::levels::BORDER;
    use crate::devices::settings::{Axis, Setting::*};

    /// The card draws the same scene as the software, and the map beside the
    /// screen goes on from what is on it.
    #[test]
    #[ignore = "needs ROM assets"]
    fn scene_matches_software() {
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut maps = 0;
        for limit in [250, 700, 1650, 3900, 4200, 4500, 4900] {
            let mut game = crate::test_game(limit);
            game.scripts = Some(crate::test_scripts());
            // Start the game, then open Items and the Matchbox.
            for (frame, button) in [(1500, 3), (1800, 3), (4100, 3), (4280, 5), (4310, 0)] {
                game.host.events.push((frame, 0x8000 >> button))
            }
            assert_eq!(game.run(), Err(String::new()));
            let picture = game.devices.picture();
            assert!(picture.drawable(), "frame {limit}");
            if let Some(map) = &picture.map {
                maps += 1;
                let [x, y] = map.camera;
                // The frame hides the outer cells, which can be old.
                for (column, row) in (1..31).flat_map(|c| (1..27).map(move |r| (c, r))) {
                    let (c, r) = (x as usize / 8 + column, (y as usize + 1) / 8 + row);
                    let shown = 0xe000 + 2 * (c % 32 + r % 32 * 32);
                    for (layer, at) in [shown, shown + 0x800].into_iter().enumerate() {
                        let cell = u16::from_le_bytes([picture.memory[at], picture.memory[at + 1]]);
                        let whole = map.cells[(layer * PADDED + BORDER + c) * ROWS + r];
                        assert_eq!(cell, whole, "frame {limit}, layer {layer} at {c}, {r}")
                    }
                }
            }
            r.draw_scene(picture);
            let card = r.read(&r.layers.scene).unwrap();
            let software = crate::render::raster::pixels(picture);
            for (i, pixel) in card.chunks_exact(3).enumerate() {
                let (x, y) = (i % WIDTH, i / WIDTH);
                let rgb = software[4 * WIDTH * y + 2 * x].to_be_bytes();
                assert_eq!(pixel, &rgb[1..], "frame {limit} at {x}, {y}")
            }
        }
        assert!(maps > 0)
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn wide_cutscene_margins() {
        use crate::devices::video;
        use crate::state::Field;
        let mut game = crate::test_game(99999);
        let mut r = Renderer::new(None, "sharp").unwrap();
        r.set_wide(true).unwrap();
        // A bright backdrop makes even one leaking pixel visible. Enter
        // each cutscene from the street, then return to the same map.
        video::colors(&mut game.devices, 0, &0x7fffu16.to_le_bytes());
        video::set(&mut game.devices, Brightness, 15);
        for scene in [2, 0x141, 2, 0x0f0, 2, 0x15a, 2] {
            game.set(Field::Scene(0), scene);
            game.keep_map(None).unwrap();
            let h = &mut game.devices;
            h.change_map(|m| m.covered = false);
            for _ in 0..2 {
                h.elapse(360000);
                h.tick();
            }
            r.draw_scene(h.picture());
            let frame = r.read(&r.layers.scene).unwrap();
            for row in frame.chunks_exact(3 * width(MARGIN) as usize) {
                for (x, pixel) in row.chunks_exact(3).enumerate() {
                    let center = (MARGIN as usize..MARGIN as usize + WIDTH).contains(&x);
                    assert_eq!(
                        pixel != [0; 3],
                        center || scene == 2,
                        "scene {scene:03X}, x={x}"
                    );
                }
            }
        }
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn wide_camera_edges() {
        use crate::assets::levels;
        use crate::devices::video;
        use crate::state::Field;
        let mut game = crate::test_game(99999);
        let mut r = Renderer::new(None, "sharp").unwrap();
        r.set_wide(true).unwrap();
        let w = width(MARGIN) as usize;
        // EDGE_CAPTURES=1 stores the pictures of these maps. Name others as in
        // EDGE_CAPTURES=08:100,1E:150, with the row of the camera.
        let captures = std::env::var("EDGE_CAPTURES").ok();
        let checked = [(9, 120), (0x46, 96), (0x0c, 128), (0x38, 176)];
        let more = captures.iter().flat_map(|v| v.split(',')).filter_map(|v| {
            let (id, y) = v.split_once(':')?;
            let id = u16::from_str_radix(id, 16).expect("map number");
            Some((id, y.parse().expect("camera row")))
        });
        for (id, cy) in checked.into_iter().chain(more) {
            let cells = game
                .at_once(|g| {
                    g.load_map(id)?;
                    g.draw_tiles(None)?;
                    let bg = g.get(Field::Backdrop(0));
                    video::colors(&mut g.devices, 0, &bg.to_le_bytes());
                    for i in 1..=g.get(Field::ColorCount(0)) {
                        let index = g.get(Field::MapPalette(2 * i as u32));
                        video::colors(
                            &mut g.devices,
                            (i * 16 + 1) as u8,
                            &g.rom.at(crate::assets::Asset::MapPalettes + (index << 5))[..30],
                        );
                    }
                    Ok(levels::cells(g))
                })
                .unwrap();
            let expanded = levels::expand(id, &cells);
            game.keep_map(Some(expanded.clone())).unwrap();
            let h = &mut game.devices;
            for (setting, v) in [
                (Brightness, 15),
                (Mode, 9),
                (LayerMap(0), 0x70),
                (LayerMap(1), 0x74),
                (LayerTiles(0), 0x11),
                (MainLayers, 3),
            ] {
                video::set(h, setting, v)
            }
            for side in [0, 1] {
                let mut last = None::<Vec<u8>>;
                for cx in [side * 509, side * 509 + 3] {
                    h.change_map(|m| m.camera = [cx as i32, cy as i32]);
                    for layer in 0..2 {
                        let map: Vec<_> = (0..1024)
                            .map(|p| {
                                let x = cx / 8 + p % 32;
                                let y = cy / 8 + p / 32;
                                expanded[(layer * PADDED + x + levels::BORDER) * ROWS + y]
                            })
                            .collect();
                        video::tiles(h, 0x7000 + layer as u16 * 1024, bytemuck::cast_slice(&map));
                    }
                    for layer in 0..2 {
                        video::set(h, Scroll(layer, Axis::X), (cx % 8) as u16);
                        video::set(h, Scroll(layer, Axis::Y), (cy % 8) as u16)
                    }
                    for _ in 0..2 {
                        h.elapse(360000);
                        h.tick()
                    }
                    let p = h.picture();
                    r.draw_scene(p);
                    let frame = r.read(&r.layers.scene).unwrap();
                    if captures.is_some() {
                        let mut data = format!("P6\n{w} {HEIGHT}\n255\n").into_bytes();
                        data.extend_from_slice(&frame);
                        fs::create_dir_all("target/frames").unwrap();
                        fs::write(format!("target/frames/edge-{id:02X}-{cx}.ppm"), data).unwrap();
                    }
                    if id == 0x38 && cx == 0 {
                        // This water repeats horizontally every four tiles, including
                        // across the once unfinished leftmost four columns.
                        for y in 112..143 {
                            let at = y * w * 3;
                            assert!(
                                frame[at..at + 104 * 3] == frame[at + 32 * 3..at + 136 * 3],
                                "dock row {y}"
                            );
                        }
                    }
                    if let Some(prev) = last {
                        for y in 0..HEIGHT {
                            let a = y * w * 3;
                            let b = a + 3 * (w - 3);
                            assert!(
                                prev[a + 9..b + 9] == frame[a..b],
                                "pan on {id:02X} at {cx}, row {y}"
                            )
                        }
                    }
                    if (cx == 0 || cx == 512) && checked.contains(&(id, cy)) {
                        let x = if cx == 0 { 0 } else { w - 1 };
                        let lit = (0..HEIGHT)
                            .filter(|y| {
                                let at = (y * w + x) * 3;
                                frame[at..at + 3] != [0; 3]
                            })
                            .count();
                        assert!(lit > HEIGHT / 2, "blank edge {id:02X} at {cx}: {lit}");
                    }
                    last = Some(frame)
                }
            }
        }
    }
    #[test]
    fn sprite_materials_share_a_draw() {
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut picture = Picture::default();
        for row in &mut picture.rows {
            row.brightness = 15;
            row.main_layers = 16;
        }
        picture.colors[129] = 31;
        let mut atlas = vec![0; ATLAS];
        atlas[..64].fill(1);
        atlas[0] = 0;
        picture.atlas = atlas.into();
        for shader in 0..3 {
            picture.sprites.push(Sprite {
                x: shader as i32 * 8,
                y: 0,
                size: 8,
                look: 0,
                rank: shader,
                shader,
            });
        }
        r.draw_scene(&picture);
        let gpu = r.read(&r.layers.scene).unwrap();
        let cpu = crate::render::raster::pixels(&picture);
        for (x, rgb) in [
            (0, [0, 0, 0]),
            (1, [255, 0, 0]),
            (9, [255; 3]),
            (17, [74; 3]),
        ] {
            assert_eq!(gpu[3 * x..3 * x + 3], rgb);
            assert_eq!(cpu[2 * x].to_be_bytes()[1..], rgb)
        }
    }
    #[test]
    fn scene_pass_tracks_map_and_restores_display_shader() {
        use crate::{devices::picture::Map, scripts::effects::Snapshot};
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut picture = Picture::default();
        for row in &mut picture.rows {
            row.brightness = 15;
        }
        let mut effect = Snapshot {
            art: Rc::new(Art {
                name: "test".into(),
                source: "fn shade(p: vec2i, w: vec2f, c: vec3f) -> vec3f {
                    let tile = map_tile(w, 2u);
                    return vec3f(w.x / 255.0, game.params[PARAM_ROWS - 1u].x * f32(tile) / 42.0, textureLoad(art, vec2i(0), 0).b);
                }"
                .into(),
                size: (1, 1),
                rgba: vec![0, 0, 128, 255],
                meshes: false,
            }),
            frame: 60,
            params: [[0.; 4]; PARAM_ROWS],
            masks: Default::default(),
        };
        effect.params[PARAM_ROWS - 1][0] = 1.;
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[7].top = 42;
        let mut cells = vec![0; PADDED * ROWS * 2];
        // Pixel (32,0) lands on the second layer at map pixel (52,11).
        cells[crate::assets::levels::LAYER + (crate::assets::levels::BORDER + 6) * ROWS + 1] =
            0xc407;
        picture.map = Some(Map {
            scene_id: 3,
            map_id: 0x64,
            sources: Some(sources.into()),
            surfaces: None,
            camera: [20, 10],
            cells: cells.into(),
            covered: false,
            sprites: vec![],
            actors: vec![],
            effect: Some(effect),
        });
        for wide in [false, true] {
            r.set_wide(wide).unwrap();
            r.present(&picture, 60, (0, 0)).unwrap();
            let at = (r.margin as usize + 32) * 4 * 3;
            assert_eq!(r.capture(60).unwrap().2[at..at + 3], [52, 255, 128]);
        }
        picture.map.as_mut().unwrap().covered = true;
        r.present(&picture, 61, (0, 0)).unwrap();
        assert!(!r.mod_active);
        picture.map = None;
        r.present(&picture, 62, (0, 0)).unwrap();
        assert!(r.capture(62).unwrap().2.iter().all(|&v| v == 0));
        assert_eq!(r.effect(), "sharp");
        assert!(r.compile("bad", "broken", true).is_err());
        r.compile(
            "street",
            include_str!("../../tests/mods/nightfall/street.wgsl"),
            true,
        )
        .unwrap();
        r.compile("meshes", include_str!("meshes.wgsl"), true)
            .unwrap();
    }
    #[test]
    fn wet_ground_reflects_offscreen_actors_but_not_ui() {
        use crate::{devices::picture::Map, scripts::effects::Snapshot};
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut picture = Picture::default();
        for (y, row) in picture.rows.iter_mut().enumerate() {
            row.brightness = 15;
            row.mode = 9;
            row.main_layers = 0x15;
            row.tiles[0] = 1;
            row.maps = [4, 0, 8, 0];
            row.scroll[2][1] = y as u16;
        }
        let mut memory = vec![0; SHEET_BYTES];
        for cell in memory[2048..4096].chunks_exact_mut(2) {
            cell[0] = 1;
        }
        // A black road, a red actor, a green pointer and blue window tiles.
        let mut atlas = vec![0; ATLAS];
        atlas[257 * 64..258 * 64].fill(1);
        for id in [0, 1, 16, 17] {
            atlas[id * 64..(id + 1) * 64].fill(1);
        }
        atlas[2 * SHEET_BYTES + 128..2 * SHEET_BYTES + 192].fill(2);
        picture.atlas = atlas.into();
        picture.memory = memory.clone().into();
        picture.colors[129] = 31;
        picture.colors[145] = 31 << 5;
        picture.colors[2] = 31 << 10;
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[1] = TileSources {
            top: 0x171f,
            pixels: [0x171f; 64],
        };
        let mut cells = vec![0; 2 * PADDED * ROWS];
        cells[..PADDED * ROWS].fill(1);
        let mut params = [[0.; 4]; PARAM_ROWS];
        params[0] = [1., 0., 0., 1.];
        params[1] = [0., 1., 0., 1.];
        // It stands just below its picture, at 72, 80 on the map.
        params[2] = [844., 532., 0., 1.];
        let mut mask = vec![0; MASK_WORDS];
        mask[0] = -1i32 as u32;
        for i in 0..16 * 16 {
            let bit = (MASK_FOOT[1] - 16 + i / 16) * MASK + MASK_FOOT[0] - 8 + i % 16;
            mask[1 + bit / 32] |= 1 << (bit % 32)
        }
        let actor = Sprite {
            x: 64,
            y: -18,
            size: 16,
            look: 0x3000,
            rank: 0,
            shader: 0,
        };
        picture.map = Some(Map {
            scene_id: 0xab,
            map_id: 0x5d,
            camera: [0, 80],
            cells: cells.into(),
            sources: Some(sources.into()),
            surfaces: None,
            covered: false,
            sprites: vec![],
            actors: vec![actor],
            effect: Some(Snapshot {
                masks: mask.into(),
                art: Rc::new(Art {
                    name: "nightfall".into(),
                    source: include_str!("../../tests/mods/nightfall/street.wgsl").into(),
                    size: (1, 1),
                    rgba: vec![0; 4],
                    meshes: false,
                }),
                frame: 1,
                params,
            }),
        });
        let mut render = |p: &Picture| {
            r.present(p, 1, (0, 0)).unwrap();
            assert!(r.mod_active);
            r.capture(1).unwrap().2
        };
        let pixel = |x: usize, y: usize| 3 * 4 * (y * 4 * WIDTH + x);
        let above = render(&picture);
        let at = pixel(72, 4);
        assert!(above[at] > above[at + 1] + 30);
        // Pan up 32 rows so the same actor is back in view.
        let map = picture.map.as_mut().unwrap();
        map.camera[1] -= 32;
        map.actors[0].y += 32;
        let visible = render(&picture);
        assert_eq!(above[at], visible[pixel(72, 36)]);
        // Draw the cursor and layer 3 over the road. Only the UI itself changes.
        picture.sprites.push(Sprite {
            x: 112,
            y: 16,
            look: 0x3200,
            ..actor
        });
        let window = 4096 + 2 * (2 * 32 + 20);
        memory[window..window + 2].copy_from_slice(&0x2002u16.to_le_bytes());
        picture.memory = memory.into();
        let ui = render(&picture);
        assert_ne!(visible[pixel(115, 20) + 1], ui[pixel(115, 20) + 1]);
        assert_ne!(visible[pixel(162, 20) + 2], ui[pixel(162, 20) + 2]);
        assert!(visible[pixel(0, 32)..] == ui[pixel(0, 32)..]);
        picture
            .map
            .as_mut()
            .unwrap()
            .effect
            .as_mut()
            .unwrap()
            .params[1][1] = 0.;
        let disabled = render(&picture);
        assert!(disabled[pixel(72, 36)] + 30 < visible[pixel(72, 36)]);
        // On a gray road, a reflection is as large as the actor and not taller.
        picture.sprites.clear();
        picture.colors[1] = 12 | 12 << 5 | 12 << 10;
        let effect = |p: &mut Picture, strength| {
            let map = p.map.as_mut().unwrap();
            map.effect.as_mut().unwrap().params[1][1] = strength
        };
        let plain = render(&picture);
        effect(&mut picture, 1.);
        let mirrored = render(&picture);
        let changed = |x, y| plain[pixel(x, y)..][..3] != mirrored[pixel(x, y)..][..3];
        assert!(changed(72, 33) && changed(72, 40));
        for y in 31..HEIGHT {
            for x in 0..WIDTH {
                let near = (59..85).contains(&x) && y < 31 + 16 + 3;
                assert!(near || !changed(x, y), "{x},{y}");
            }
        }
    }
    #[test]
    fn reflections_follow_flipped_tiles() {
        use crate::assets::levels::BORDER;
        use crate::{devices::picture::Map, scripts::effects::Snapshot};
        const ROAD: u16 = 0x171f;
        const WALL: u16 = 0x4005;
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut picture = Picture::default();
        for row in picture.rows.iter_mut() {
            row.brightness = 15;
            row.mode = 9;
            row.main_layers = 1;
            row.tiles[0] = 1;
            row.maps = [4, 0, 8, 0];
        }
        let mut memory = vec![0; SHEET_BYTES];
        for cell in memory[2048..4096].chunks_exact_mut(2) {
            cell[0] = 1;
        }
        picture.memory = memory.into();
        // Tile 1 is road. Tile 2 has a corner of road, a wall and a hole.
        // Tile 3 is a wall with a different color on each of its last three rows.
        let corner = |x: usize, y: usize| x + 2 * y < 6;
        let mut atlas = vec![0; ATLAS];
        let mut sources = vec![TileSources::EMPTY; 1024];
        atlas[257 * 64..258 * 64].fill(1);
        sources[1] = TileSources {
            top: ROAD,
            pixels: [ROAD; 64],
        };
        // Scene $019B has a pavement corner and slivers of asphalt at the
        // kerb below the dumpster. None should start another reflection.
        for (i, tile) in [0x0fad, 0x1721, 0x1725].into_iter().enumerate() {
            atlas[(260 + i) * 64..(261 + i) * 64].fill(1);
            sources[4 + i] = TileSources {
                top: tile,
                pixels: [tile; 64],
            };
        }
        sources[2].top = WALL;
        sources[3] = TileSources {
            top: WALL,
            pixels: [WALL; 64],
        };
        for i in 0..63 {
            let road = corner(i % 8, i / 8);
            atlas[258 * 64 + i] = if road { 1 } else { 2 };
            sources[2].pixels[i] = if road { ROAD } else { WALL };
        }
        for (row, color) in [
            (0, 6),
            (1, 6),
            (2, 6),
            (3, 6),
            (4, 6),
            (5, 5),
            (6, 4),
            (7, 3),
        ] {
            let at = 259 * 64 + 8 * row;
            atlas[at..at + 8].fill(color);
        }
        picture.atlas = atlas.into();
        picture.colors[1] = 31;
        picture.colors[2] = 31 << 5;
        picture.colors[3] = 31;
        picture.colors[4] = 31 << 5;
        picture.colors[5] = 31 << 10;
        let mut cells = vec![0; 2 * PADDED * ROWS];
        cells[..PADDED * ROWS].fill(1);
        for flips in 0..4 {
            cells[(BORDER + 4 + flips) * ROWS + 12] = 2 | (flips as u16) << 14;
        }
        for column in 0..32 {
            cells[(BORDER + column) * ROWS + 20] = 3;
        }
        let effect = |source: &str| {
            let mut params = [[0.; 4]; PARAM_ROWS];
            params[0] = [1., 0., 0., 1.];
            params[1][1] = 1.;
            Some(Snapshot {
                masks: Default::default(),
                art: Rc::new(Art {
                    name: "flips".into(),
                    source: source.into(),
                    size: (1, 1),
                    rgba: vec![0; 4],
                    meshes: false,
                }),
                frame: 1,
                params,
            })
        };
        // Screen row 0 is the top of map row 10.
        picture.map = Some(Map {
            scene_id: 0xab,
            map_id: 0x5d,
            camera: [0, 79],
            cells: cells.into(),
            sources: Some(sources.into()),
            surfaces: None,
            covered: false,
            sprites: vec![],
            actors: vec![],
            effect: effect(
                "fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
                    let road = map_pixel_tile(world, 1u) == 0x171fu;
                    let flips = map_pixel_source(world, 1u) >> 14u;
                    return vec3f(f32(road), world_color(vec2f(p)).r, f32(flips) / 3.0);
                }",
            ),
        });
        let mut render = |p: &Picture| {
            r.present(p, 1, (0, 0)).unwrap();
            assert!(r.mod_active);
            r.capture(1).unwrap().2
        };
        // The center of each pixel, which the display scales by four.
        let pixel = |shot: &[u8], x: usize, y: usize| {
            let at = 3 * ((4 * y + 2) * 4 * WIDTH + 4 * x + 2);
            [shot[at], shot[at + 1], shot[at + 2]]
        };
        let shot = render(&picture);
        for flips in 0..4 {
            for (x, y) in (0..64).map(|i| (i % 8, i / 8)) {
                let from = |v: usize, flip: usize| if flip != 0 { 7 - v } else { v };
                let (sx, sy) = (from(x, flips & 1), from(y, flips & 2));
                let (road, turned) = match (sx, sy) {
                    (7, 7) => (false, 0),
                    _ if corner(sx, sy) => (true, flips),
                    // The wall graphic was itself mirrored in the combined tile.
                    _ => (false, flips ^ 1),
                };
                let on = if road { 255 } else { 0 };
                assert_eq!(
                    pixel(&shot, 32 + 8 * flips + x, 16 + y),
                    [on, on, 85 * turned as u8],
                    "flips {flips}, pixel {x},{y}"
                );
            }
        }
        // Rows of the wall appear on the road below it in reverse, none skipped.
        picture.colors[1] = 0;
        picture.map.as_mut().unwrap().effect =
            effect(include_str!("../../tests/mods/nightfall/street.wgsl"));
        let shot = render(&picture);
        for x in 16..240 {
            for channel in 0..3 {
                let color = pixel(&shot, x, 88 + channel);
                let others = (0..3).filter(|&c| c != channel);
                assert!(
                    others.into_iter().all(|c| color[channel] > color[c]),
                    "column {x}, row {channel}: {color:?}"
                );
            }
        }
        // Insert the kerb 16 pixels below the wall. A false mirror there
        // would repeat the colored rows 32 pixels below the first image.
        let cells = Rc::make_mut(&mut picture.map.as_mut().unwrap().cells);
        for column in 0..32 {
            cells[(BORDER + column) * ROWS + 22] = 4 + (column / 11) as u16;
        }
        let kerb = render(&picture);
        for x in 16..240 {
            for y in 120..123 {
                assert_eq!(pixel(&kerb, x, y), pixel(&shot, x, y), "kerb at {x},{y}");
            }
        }
    }
    #[test]
    fn shaders_read_the_meshes() {
        use crate::assets::{levels::BORDER, meshes, world::Entry};
        use crate::{devices::picture::Map, scripts::effects::Snapshot};
        let mut r = Renderer::new(None, "sharp").unwrap();
        let mut picture = Picture::default();
        for row in picture.rows.iter_mut() {
            row.brightness = 15;
        }
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[1].pixels = [5; 64];
        let entry = |value, bounds| Entry {
            bounds,
            value,
            extra: 1,
        };
        let entries = [
            entry(meshes::FLOOR, [0, 0, 64, 1023, 1023, 64]),
            entry(meshes::BOX, [440, 440, 64, 479, 479, 104]),
            entry(meshes::RAIL, [500, 420, 64, 531, 423, 98]),
            entry(meshes::RAIL, [420, 500, 64, 423, 531, 98]),
            entry(meshes::FENCE, [300, 296, 64, 300, 311, 100]),
            entry(meshes::PLANT, [336, 336, 64, 343, 343, 88]),
            entry(meshes::FENCE, [312, 320, 64, 327, 320, 100]),
            entry(meshes::KERB, [200, 200, 64, 239, 299, 69]),
            entry(meshes::KERB, [160, 260, 64, 239, 299, 69]),
        ];
        let mut cells = vec![1; 2 * PADDED * ROWS];
        // Adjacent pixels of a combined tile show the cutout and the art behind it.
        for (tile, row, source) in [(2, 384, 0x1574), (3, 344, 0xfc4), (4, 360, 0x1574)] {
            sources[tile].pixels = [5; 64];
            sources[tile].pixels[0] = source;
            cells[(BORDER + 48) * ROWS + row / 8] = tile as u16;
        }
        let graphics = meshes::Graphics {
            sources: sources.clone(),
            cutouts: [(0x1574, meshes::FENCE), (0xfc4, meshes::PLANT)].into(),
            ..Default::default()
        };
        let baked = meshes::bake(&cells, &graphics, &entries);
        // A light on the ground at the near left of the box. Red is the face,
        // green the height and blue what the light reaches.
        let source = "fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
            let s = map_surface(world);
            if !mesh_blocks(vec3f(280,300.5,83.5), vec3f(320,300.5,83.5))
                || mesh_blocks(vec3f(280,301.5,83), vec3f(320,301.5,83))
                || !mesh_blocks(vec3f(319.5,300,87.75), vec3f(319.5,340,87.75))
                || mesh_blocks(vec3f(318.5,300,88.25), vec3f(318.5,340,88.25))
                || !mesh_blocks(vec3f(330,330.5,83.5), vec3f(350,350.5,83.5))
                || mesh_blocks(vec3f(330,331.5,83.5), vec3f(350,351.5,83.5)) {
                return vec3f(1.0);
            }
            // A kerb shades the road behind it, but not its own top or the foot
            // of a wall on it.
            if !mesh_blocks(vec3f(220,250,109), vec3f(241,250,64))
                || mesh_blocks(vec3f(220,250,109), vec3f(260,250,64))
                || mesh_blocks(vec3f(220,250,109), vec3f(230,250,69))
                || mesh_blocks(vec3f(180,250,72), vec3f(230,250,66))
                // Only the corner that both kerbs share is round.
                || mesh_blocks(vec3f(238.5,298.5,109), vec3f(238.5,298.5,60))
                || !mesh_blocks(vec3f(234,294,109), vec3f(234,294,60))
                || !mesh_blocks(vec3f(238.5,201.5,109), vec3f(238.5,201.5,60)) {
                return vec3f(1.0);
            }
            // Horizontal rays at the same height pass above the low
            // end and strike the high end, on both orientations.
            if mesh_blocks(vec3f(504,400,84), vec3f(504,440,84))
                || !mesh_blocks(vec3f(524,400,84), vec3f(524,440,84))
                || mesh_blocks(vec3f(400,504,84), vec3f(440,504,84))
                || !mesh_blocks(vec3f(400,524,84), vec3f(440,524,84)) {
                return vec3f(1.0);
            }
            if s.face == 6u {
                let expected = select(vec3f(0,-1,1), vec3f(-1,0,1), s.position.x > 490.0);
                if distance(s.normal, normalize(expected)) > 0.01 { return vec3f(1.0); }
            }
            let error = distance(world_pixel(s.position), world + 0.5);
            if error > 0.1 { return vec3f(1.0); }
            let light = vec3f(400.0, 460.0, 74.0);
            let lit = !mesh_blocks(light, s.position)
                && !actor_blocks(light, s.position, vec3f(400.0, 380.0, 64.0), 2u);
            return vec3f(f32(s.face) * 40.0, s.position.z, f32(lit) * 255.0) / 255.0;
        }";
        // The second actor is a post five pixels wide and twenty high, with a
        // hole from three to five above the ground.
        let mut masks = vec![0; 2 * MASK_WORDS];
        for up in (1..=20).filter(|up| !(4..=5).contains(up)) {
            for x in MASK_FOOT[0] - 2..=MASK_FOOT[0] + 2 {
                let bit = (MASK_FOOT[1] - up) * MASK + x;
                masks[MASK_WORDS + 1 + bit / 32] |= 1 << (bit % 32)
            }
        }
        let [cx, cy] = [256, 160];
        picture.map = Some(Map {
            scene_id: 1,
            map_id: 9,
            camera: [cx as i32, cy as i32 - 1],
            cells: cells.into(),
            sources: Some(sources.into()),
            surfaces: Some(meshes::pack(&baked, &entries).into()),
            covered: false,
            sprites: vec![],
            actors: vec![],
            effect: Some(Snapshot {
                art: Rc::new(Art {
                    name: "meshes".into(),
                    source: source.into(),
                    size: (1, 1),
                    rgba: vec![0; 4],
                    meshes: true,
                }),
                frame: 1,
                params: [[0.; 4]; PARAM_ROWS],
                masks: masks.into(),
            }),
        });
        r.present(&picture, 1, (0, 0)).unwrap();
        assert!(r.mod_active);
        let shot = r.capture(1).unwrap().2;
        let pixel = |x: usize, y: usize| {
            let at = 3 * ((4 * y + 2) * 4 * WIDTH + 4 * x + 2);
            [shot[at], shot[at + 1], shot[at + 2]]
        };
        for y in (0..HEIGHT).step_by(3) {
            for x in (0..WIDTH).step_by(3) {
                let p = &baked[(cy + y) * meshes::WIDTH + cx + x + 8 * BORDER];
                let [face, z, _] = pixel(x, y);
                assert_eq!(face, 40 * p.face as u8, "pixel {x},{y}");
                assert!((z as f32 - p.at[2]).abs() <= 1., "pixel {x},{y}");
            }
        }
        let lit = |x: i32, y: i32, z: i32| {
            let column = 384 + y - x - cx as i32;
            pixel(column as usize, (768 - (x + y) / 2 - z) as usize - cy)[2] == 255
        };
        // The shadow begins at its foot, has its width and lets light through.
        for (x, y, expected) in [
            (400, 384, true),
            (400, 378, false),
            (400, 350, false),
            (400, 315, true),
            (420, 350, true),
        ] {
            assert_eq!(lit(x, y, 64), expected, "post at {x},{y}");
        }
        // The side toward the light, the ground before it, and beside it.
        assert!(lit(440, 460, 84) && lit(420, 460, 64) && lit(470, 380, 64));
        // The box shades its own side around the corner.
        assert!(!lit(470, 440, 84) && !lit(460, 440, 90));
        // Without meshes the shader finds none, also after a map that had some.
        picture.map.as_mut().unwrap().surfaces = None;
        r.present(&picture, 2, (0, 0)).unwrap();
        let shot = r.capture(2).unwrap().2;
        let at = 3 * ((4 * 100 + 2) * 4 * WIDTH + 4 * 100 + 2);
        assert_ne!(shot[at], 80);
    }
    #[test]
    fn effects_compile_and_draw() {
        let mut r = Renderer::new(None, "sharp").unwrap();
        for (wide, columns) in [(false, 1024), (true, 1600)] {
            r.set_wide(wide).unwrap();
            for (name, _) in EFFECTS {
                r.choose(name).unwrap();
                assert_eq!(r.effect(), name);
                r.draw_scene(&Picture::default());
                assert_eq!(r.capture(0).unwrap().2.len(), 3 * columns * 896)
            }
        }
        assert!(r.choose("missing").is_err());
        assert_eq!(r.effect(), "lights");
        assert!(r.load("missing").err().unwrap().contains("Try sharp"));
    }
    #[test]
    fn passes_keep_their_order() {
        let source = "// @fragment fn no(\n@fragment\nfn b(x) {}\nfn c() {}\n@fragment fn a() {}";
        assert_eq!(passes(source), ["b", "a"])
    }
}
