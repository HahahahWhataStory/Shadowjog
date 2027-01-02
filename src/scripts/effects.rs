//! Lua supplies a small snapshot with the map. A captured picture can be
//! drawn repeatedly without calling Lua or looking at a different scene.
use super::lua::sibling;
use crate::{
    Game, Result,
    assets::{Place, sprites},
    state::Field,
};
use mlua::{Function, HookTriggers, Lua, Table};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

pub struct Art {
    pub name: String,
    pub source: String,
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
    /// The shader reads the meshes of the map.
    pub meshes: bool,
}

/// Enough for every active actor plus the lights in a crowded scene.
pub const PARAM_ROWS: usize = 64;

#[derive(Clone)]
pub struct Snapshot {
    pub art: Rc<Art>,
    pub frame: u64,
    pub params: [[f32; 4]; PARAM_ROWS],
    /// Which pixels of the actors are drawn, `MASK_WORDS` for each.
    pub masks: Rc<[u32]>,
}

/// Width, height and RGBA.
pub type Picture = ((u32, u32), Vec<u8>);
/// The shader, the texture, the kind of actor and whether it reads meshes.
type Key = (PathBuf, Option<PathBuf>, Option<u16>, bool);

type Registry = HashMap<u16, (Rc<Art>, Option<Function>)>;

#[derive(Default)]
pub struct Effects {
    scenes: Registry,
    maps: Registry,
    nightfall: Option<Registry>,
    files: HashMap<Key, Weak<Art>>,
}

fn png(path: &Path) -> Result<Picture> {
    let decode = || -> Result<_> {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let size = reader.info().size();
        if size.0.max(size.1) > 2048 {
            return Err("maximum texture size is 2048 x 2048".into());
        }
        let mut pixels = vec![0; reader.output_buffer_size().ok_or("image too large")?];
        let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
        if info.color_type == png::ColorType::GrayscaleAlpha {
            pixels = pixels
                .chunks_exact(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect();
        }
        if pixels.len() != (size.0 * size.1 * 4) as usize {
            return Err("expected RGBA pixels".into());
        }
        Ok((size, pixels))
    };
    decode().map_err(|e| format!("{}: {e}", path.display()))
}

impl Effects {
    pub fn has(&self, scene: u16, map: u16) -> bool {
        self.find(scene, map).is_some()
    }

    fn find(&self, scene: u16, map: u16) -> Option<&(Rc<Art>, Option<Function>)> {
        self.scenes
            .get(&scene)
            .or_else(|| self.maps.get(&map))
            .or_else(|| self.nightfall.as_ref()?.get(&map))
    }

    /// Releases keep the editable example beside the program. Cargo runs from
    /// the source tree, while RecompLauncher changes the working directory.
    fn load_nightfall(lua: &Lua, sheet: impl Fn(u16) -> Result<Picture>) -> Result<Registry> {
        let example = Path::new("examples/nightfall/nightfall.lua");
        let path = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join(example)))
            .filter(|file| file.is_file())
            .unwrap_or_else(|| example.into());
        let mut bundled = Effects::default();
        lua.scope(|scope| {
            let register = scope.create_function_mut(|_, (id, options)| {
                bundled.register(&path, id, true, options, &sheet)
            })?;
            let env = lua.create_table()?;
            env.set("register_map_effect", register)?;
            let meta = lua.create_table()?;
            meta.set("__index", lua.globals())?;
            env.set_metatable(Some(meta))?;
            lua.load(path.as_path()).set_environment(env).exec()
        })
        .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(bundled.maps)
    }

    pub fn register(
        &mut self,
        script: &Path,
        id: u16,
        by_map: bool,
        options: Table,
        sheet: &impl Fn(u16) -> Result<Picture>,
    ) -> mlua::Result<()> {
        let file = |name: String, kind| sibling(script, &name, kind).map_err(mlua::Error::runtime);
        let path = file(options.get("shader")?, "shader")?;
        let texture = options
            .get::<Option<String>>("texture")?
            .map(|name| file(name, "texture"))
            .transpose()?;
        let meshes = options.get::<Option<bool>>("meshes")?.unwrap_or(false);
        let sprites = options.get::<Option<u16>>("sprites")?;
        if texture.is_some() && sprites.is_some() {
            return Err(mlua::Error::runtime("choose a texture or sprites"));
        }
        let key = (path, texture, sprites, meshes);
        let art = if let Some(art) = self.files.get(&key).and_then(Weak::upgrade) {
            art
        } else {
            let (path, texture, ..) = &key;
            let source = fs::read_to_string(path)
                .map_err(|e| mlua::Error::runtime(format!("{}: {e}", path.display())))?;
            let picture = match (texture, sprites) {
                (Some(path), _) => png(path),
                (_, Some(kind)) => sheet(kind),
                _ => Ok(((1, 1), vec![0; 4])),
            };
            let (size, rgba) = picture.map_err(mlua::Error::runtime)?;
            let art = Rc::new(Art {
                name: path.display().to_string(),
                source,
                size,
                rgba,
                meshes,
            });
            self.files.insert(key, Rc::downgrade(&art));
            art
        };
        let registry = if by_map {
            &mut self.maps
        } else {
            &mut self.scenes
        };
        registry.insert(id, (art, options.get("update")?));
        Ok(())
    }
}

fn update(
    lua: &Lua,
    callback: Function,
    game: &mut Game<'_>,
    (scene, map): (u16, u16),
    camera: [i32; 2],
    snapshot: &mut Snapshot,
) -> mlua::Result<()> {
    let ctx = lua.create_table()?;
    ctx.set("scene", scene)?;
    ctx.set("map", map)?;
    ctx.set("frame", snapshot.frame)?;
    ctx.set("seconds", snapshot.frame as f64 / 60.0988)?;
    ctx.set("camera_x", camera[0])?;
    ctx.set("camera_y", camera[1])?;
    let actors = lua.create_table()?;
    let mut masks = vec![];
    let player = game.get(Field::Player(0));
    let last = game.get(Field::LastActor(0));
    if last < 88 {
        for i in (0..=u32::from(last)).step_by(2) {
            let a = u32::from(game.get(Field::Active(i)));
            if a >= 88
                || game.get(Field::Flags(a)) & 128 != 0
                || game.get(Field::AnimationFrame(a)) == 0
            {
                continue;
            }
            let [x, y, d, z] = [Field::X(a), Field::Y(a), Field::Depth(a), Field::Z(a)]
                .map(|f| i32::from(game.get(f)));
            let actor = lua.create_table()?;
            actor.set("id", a)?;
            actor.set("object", game.get(Field::Item(a)))?;
            actor.set("kind", game.get(Field::Kind(a)))?;
            actor.set("facing", game.get(Field::Facing(a)) & 255)?;
            actor.set("x", (0x600 + y - x) as i16 >> 2)?;
            actor.set("y", (0xc00 - d - z) as i16 >> 2)?;
            for (name, v) in [("world_x", x), ("world_y", y), ("world_z", z)] {
                actor.set(name, f64::from(v as i16) / 4.)?
            }
            // Counted from one. It stays the same if Lua leaves out some actors.
            let at = [0x600 + y - x, 0xc00 - d - z];
            let picture = game.get(Field::AnimationFrame(a));
            let mask = sprites::mask(game.rom, picture, at);
            actor.set("lowest", mask[0] as i32)?;
            masks.extend(mask);
            actor.set("mask", masks.len() / sprites::MASK_WORDS)?;
            if a == u32::from(player) {
                ctx.set("player", actor.clone())?;
            }
            actors.raw_push(actor)?;
        }
    }
    ctx.set("actors", actors)?;
    snapshot.masks = masks.into();
    evaluate(lua, callback, ctx, &mut snapshot.params)
}

fn evaluate(
    lua: &Lua,
    callback: Function,
    ctx: Table,
    params: &mut [[f32; 4]; PARAM_ROWS],
) -> mlua::Result<()> {
    let thread = lua.create_thread(callback)?;
    thread.set_hook(
        HookTriggers::new().every_nth_instruction(200_000),
        |_, _| {
            Err(mlua::Error::runtime(
                "scene effect exceeded instruction budget",
            ))
        },
    )?;
    let rows: Table = thread.resume(ctx)?;
    if thread.status() != mlua::ThreadStatus::Finished || rows.raw_len() > params.len() {
        return Err(mlua::Error::runtime(format!(
            "return up to {PARAM_ROWS} vectors without yielding"
        )));
    }
    for i in 1..=rows.raw_len() {
        let row: [f32; 4] = rows.raw_get(i)?;
        if !row.iter().all(|n| n.is_finite()) {
            return Err(mlua::Error::runtime("expected finite effect parameters"));
        }
        params[i - 1] = row;
    }
    Ok(())
}

impl Game<'_> {
    /// Show the meshes of the map and a card for every actor, in place of the
    /// scene's own effect.
    fn update_mesh_overlay(&mut self) -> Result {
        let mut view = None;
        self.devices
            .change_map(|m| view = Some((m.scene_id, m.effect.as_ref().map(|e| e.art.clone()))));
        let Some((scene, art)) = view else {
            return Ok(());
        };
        let art = match art {
            Some(art) => art,
            None => {
                let id = self.world.room.as_ref().map_or(scene, |r| r.id);
                match crate::editor::studio::mesh_overlay(self, id) {
                    Ok(art) => Rc::new(art),
                    Err(e) => {
                        eprintln!("Mesh overlay: {e}");
                        self.debug.meshes = false;
                        return Ok(());
                    }
                }
            }
        };
        let frame = self.devices.frame_number();
        self.at_once(|g| {
            let mut params = [[0.; 4]; PARAM_ROWS];
            // The outgoing map can still be fading as the next scene loads.
            if g.get(Field::Scene(0)) == scene {
                // Each actor uses two rows after the count.
                let cards = g.actor_cards();
                for (i, [card, foot]) in cards.into_iter().take((PARAM_ROWS - 1) / 2).enumerate() {
                    params[1 + 2 * i] = card;
                    params[2 + 2 * i] = foot;
                    params[0][0] = (i + 1) as f32;
                }
            }
            let effect = Snapshot {
                art,
                frame,
                params,
                masks: Default::default(),
            };
            g.devices.change_map(|m| m.effect = Some(effect));
            Ok(())
        })
    }
    /// An upright rectangle around the picture of each actor in view, and the
    /// point it stands on. All in pixels of the map.
    fn actor_cards(&mut self) -> Vec<[[f32; 4]; 2]> {
        let last = self.get(Field::LastActor(0));
        if last >= 88 {
            return vec![];
        }
        let scroll = [Field::ScrollX(0), Field::ScrollY(0)].map(|p| self.get(p) as i32 / 4);
        let mut cards = vec![];
        for i in (0..=u32::from(last)).step_by(2) {
            let a = u32::from(self.get(Field::Active(i)));
            if a >= 88 || self.get(Field::Flags(a)) & 128 != 0 {
                continue;
            }
            let frame = self.get(Field::AnimationFrame(a));
            if frame == 0 {
                continue;
            }
            let layout = self.rom.at(Place::frame(frame));
            let [x, y, d, z] = [Field::X(a), Field::Y(a), Field::Depth(a), Field::Z(a)]
                .map(|f| i32::from(self.get(f)));
            // The same sums as for the picture itself, which wrap at 16 bits.
            let sum = |v: i32| (v as i16 >> 2) as i32;
            let left = sum(0x600 + y - x - 2 * layout[0] as i32);
            let top = sum(0xc00 - d - z - 2 * layout[1] as i32);
            let right = left + 16 * (layout[2] & 15) as i32;
            let bottom = top + 16 * (layout[2] >> 4) as i32;
            let margin = crate::devices::picture::MARGIN;
            if right < scroll[0] - margin
                || left > scroll[0] + 256 + margin
                || bottom < scroll[1]
                || top > scroll[1] + 224
            {
                continue;
            }
            let foot = [sum(0x600 + y - x), sum(0xc00 - d - z), 0, 0];
            cards.push([[left, top, right, bottom], foot].map(|v| v.map(|n| n as f32)))
        }
        cards
    }
    /// Give the map just drawn its meshes, if its effect asks for them.
    pub(crate) fn load_surfaces(&mut self) {
        let mut view = None;
        self.devices
            .change_map(|m| view = Some((m.scene_id, m.map_id)));
        let Some((scene, map)) = view else { return };
        let wanted = self
            .scripts
            .as_ref()
            .and_then(|s| s.effects.find(scene, map))
            .is_some_and(|(art, _)| art.meshes);
        let id = self.world.room.as_ref().map_or(scene, |r| r.id);
        let surfaces = wanted
            .then(|| crate::editor::studio::packed_meshes(self, id))
            .and_then(|r| r.inspect_err(|e| eprintln!("Meshes: {e}")).ok());
        self.devices
            .change_map(|m| m.surfaces = surfaces.map(Into::into))
    }
    pub(crate) fn update_scene_effect(&mut self) -> Result {
        if self.debug.meshes {
            return self.update_mesh_overlay();
        }
        let enabled = self.host.settings.nightfall && self.host.has_gpu();
        if let Some(scripts) = &mut self.scripts
            && scripts.effects.nightfall.is_some() != enabled
        {
            scripts.effects.nightfall = if enabled {
                match Effects::load_nightfall(&scripts.lua, |kind| sprites::sheet(self.rom, kind)) {
                    Ok(maps) => Some(maps),
                    Err(e) => {
                        eprintln!("Nightfall: {e}");
                        self.host.settings.nightfall = false;
                        self.host.report(&e);
                        return Ok(());
                    }
                }
            } else {
                None
            };
            self.devices.change_map(|m| m.effect = None);
            self.load_surfaces();
        }
        let Some(scripts) = &self.scripts else {
            return Ok(());
        };
        if !enabled && scripts.effects.scenes.is_empty() && scripts.effects.maps.is_empty() {
            return Ok(());
        }
        let mut view = None;
        self.devices
            .change_map(|m| view = Some((m.scene_id, m.map_id, m.camera)));
        let Some((id, map, camera)) = view else {
            return Ok(());
        };
        let Some((art, callback)) = scripts.effects.find(id, map).cloned() else {
            return Ok(());
        };
        let mut snapshot = Snapshot {
            art,
            frame: self.devices.frame_number(),
            params: [[0.; 4]; PARAM_ROWS],
            masks: Default::default(),
        };
        if let Some(callback) = callback {
            let lua = scripts.lua.clone();
            // The outgoing map can still be fading as the next scene loads.
            self.at_once(|g| {
                if g.get(Field::Scene(0)) == id {
                    if let Err(e) = update(&lua, callback, g, (id, map), camera, &mut snapshot) {
                        eprintln!("Scene {id:03X} effect disabled: {e}");
                        let effects = &mut g.scripts.as_mut().unwrap().effects;
                        if effects.scenes.remove(&id).is_none()
                            && effects.maps.remove(&map).is_none()
                            && let Some(maps) = &mut effects.nightfall
                        {
                            maps.remove(&map);
                        }
                        g.devices.change_map(|m| m.effect = None);
                    } else {
                        g.devices.change_map(|m| m.effect = Some(snapshot));
                    }
                }
                Ok(())
            })?;
        } else {
            self.devices.change_map(|m| m.effect = Some(snapshot));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nightfall() -> (Lua, Effects) {
        let lua = Lua::new();
        let maps = Effects::load_nightfall(&lua, |kind| {
            assert_eq!(kind, 126);
            Ok(((1024, 128), vec![0; 4 * 1024 * 128]))
        })
        .unwrap();
        (
            lua,
            Effects {
                maps,
                ..Default::default()
            },
        )
    }

    #[test]
    fn installed_effects_take_priority_over_nightfall() {
        let (_lua, bundled) = nightfall();
        let mut effects = Effects::default();
        assert!(!effects.has(1, 0x5d));
        let custom = bundled.maps[&0x2a].clone();
        effects.nightfall = Some(bundled.maps);
        assert!(effects.has(1, 0x5d));
        effects.maps.insert(0x5d, custom.clone());
        assert!(Rc::ptr_eq(&effects.find(1, 0x5d).unwrap().0, &custom.0));
        effects.nightfall = None;
        assert!(Rc::ptr_eq(&effects.find(1, 0x5d).unwrap().0, &custom.0));
    }

    #[test]
    #[ignore = "needs ROM assets and a GPU"]
    fn switch_nightfall_in_the_current_scene() {
        let mut game = crate::test_game(4568);
        game.levels = Some("assets/levels".into());
        game.host.use_card("sharp").unwrap();
        game.scripts = Some(game.load_scripts().unwrap());
        assert_eq!(game.run(), Err(String::new()));
        let mut checked = 0;
        for enabled in [false, true, false, true] {
            game.host.settings.nightfall = enabled;
            game.update_scene_effect().unwrap();
            game.devices.change_map(|map| {
                assert_eq!(map.map_id, 0x5d);
                assert!(map.sources.is_some());
                assert_eq!(map.surfaces.is_some(), enabled);
                assert_eq!(map.effect.is_some(), enabled);
                checked += 1;
            });
        }
        assert_eq!(checked, 4);
    }

    #[test]
    fn nightfall_lights_interiors_and_stage_flashes() {
        let (lua, effects) = nightfall();
        // Rooms stay dry through the storm, regardless of the entrance.
        for map in (0x56..=0x5b)
            .chain(0x5e..=0x62)
            .chain(0x68..=0x6e)
            .chain([0x2b, 0x64, 0x71])
        {
            let (art, update) = &effects.maps[&map];
            assert!(art.meshes);
            let ctx = lua.create_table().unwrap();
            ctx.set("map", map).unwrap();
            ctx.set("seconds", 74.).unwrap();
            let mut params = [[0.; 4]; PARAM_ROWS];
            evaluate(&lua, update.clone().unwrap(), ctx, &mut params).unwrap();
            assert_eq!(params[0], [0.; 4]);
            assert_eq!(params[1][2], -f32::from(map));
            assert!(params[1][0] > 0.);
            for row in &params[2..2 + params[1][0] as usize] {
                assert!(row[2] > 64. && row[3] < 0.);
            }
        }
        // The Cage can have a full band, crowd and several stage flashes.
        let crowd = lua.create_table().unwrap();
        crowd.set("map", 0x56).unwrap();
        crowd.set("seconds", 74.).unwrap();
        let actors = lua
            .load(
                r#"
            local actors = {}
            for i = 1, 44 do
                actors[i] = {kind = i <= 10 and 0x55 or 1, world_x = 500,
                             world_y = 500, world_z = 71, mask = i}
            end
            return actors
        "#,
            )
            .eval::<Table>()
            .unwrap();
        crowd.set("actors", actors).unwrap();
        let mut stage = [[0.; 4]; PARAM_ROWS];
        evaluate(
            &lua,
            effects.maps[&0x56].1.clone().unwrap(),
            crowd,
            &mut stage,
        )
        .unwrap();
        assert_eq!(stage[1][0], 25.);
        assert_eq!(stage[26], [500., 500., 80., -11.]);
        assert_eq!(stage[1][3], 34.);
        assert_eq!(stage[60][3], 44.);
    }

    #[test]
    fn morgue_door_overlays_share_the_backing_mesh() {
        let (lua, effects) = nightfall();
        let ctx = lua.create_table().unwrap();
        ctx.set("map", 0x64).unwrap();
        ctx.set("seconds", 30.).unwrap();
        let actors = lua
            .load(
                r#"
            return {
                {kind=0x13, world_x=402, world_y=494, world_z=64, mask=1, lowest=4},
                {kind=0x13, world_x=402, world_y=494, world_z=64, mask=2, lowest=-2},
                {kind=0x13, world_x=393, world_y=512, world_z=64, mask=3, lowest=3},
                {kind=0x1b, world_x=455, world_y=409, world_z=64, mask=4, lowest=4},
                {kind=0x24, world_x=351, world_y=500, world_z=64, mask=5, lowest=-24},
                {kind=0x24, world_x=351, world_y=500, world_z=64, mask=6, lowest=-18},
            }
        "#,
            )
            .eval::<Table>()
            .unwrap();
        ctx.set("actors", actors).unwrap();
        let mut rows = [[0.; 4]; PARAM_ROWS];
        evaluate(&lua, effects.maps[&0x64].1.clone().unwrap(), ctx, &mut rows).unwrap();
        let first = 2 + rows[1][0] as usize;
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|i| rows[first + i][3]),
            [1., -2., -3., -4., -5., 6.]
        );
    }

    #[test]
    fn weather_follows_game_time() {
        let (lua, effects) = nightfall();
        let (art, callback) = &effects.maps[&0x5D];
        assert!(Rc::ptr_eq(art, &effects.maps[&0x63].0));
        // Streetlights need the meshes. Other maps do not load them.
        assert!(art.meshes && !effects.maps[&0x2a].0.meshes);
        assert_eq!(art.size, (1, 1));
        assert_eq!(effects.maps.len(), 36 + 21);
        for map in [0x08, 0x2a, 0x3a, 0x46, 0x66] {
            assert!(effects.has(0, map));
        }
        assert!(!effects.has(0, 0x92));
        let sample = |seconds: f64| {
            let ctx = lua.create_table().unwrap();
            ctx.set("seconds", seconds).unwrap();
            let mut params = [[0.; 4]; PARAM_ROWS];
            evaluate(&lua, callback.clone().unwrap(), ctx, &mut params).unwrap();
            params[0]
        };
        // The lamps of the alley stand on the ground, which has no kerbs.
        let ctx = lua.create_table().unwrap();
        ctx.set("map", 0x63).unwrap();
        ctx.set("seconds", 74.).unwrap();
        let mut alley = [[0.; 4]; PARAM_ROWS];
        let update = effects.maps[&0x63].1.clone().unwrap();
        evaluate(&lua, update, ctx, &mut alley).unwrap();
        assert_eq!(alley[1][0], 6.);
        assert!(alley[2..8].iter().all(|lamp| lamp[3] == 64.));
        // The car keeps to the road, at an even speed and in the direction it faces.
        let (art, callback9) = &effects.maps[&0x09];
        assert!(art.meshes && art.size == (1024, 128));
        // A visible kind-32 sprite masks the original bulb. Switching it
        // on and off must leave the other lamps and the car in sync.
        let flicker = |covers: &[(i32, i32)]| {
            let ctx = lua.create_table().unwrap();
            ctx.set("seconds", 74.).unwrap();
            ctx.set("map", 9).unwrap();
            let actors = lua.create_table().unwrap();
            for &(x, y) in covers {
                let actor = lua.create_table().unwrap();
                actor.set("kind", 32).unwrap();
                actor.set("x", x).unwrap();
                actor.set("y", y).unwrap();
                actors.raw_push(actor).unwrap();
            }
            ctx.set("actors", actors).unwrap();
            let mut params = [[0.; 4]; PARAM_ROWS];
            evaluate(&lua, callback9.clone().unwrap(), ctx, &mut params).unwrap();
            params
        };
        let on = flicker(&[]);
        let off = flicker(&[(246, 108), (569, 141), (577, 317)]);
        assert_eq!(off[1], [3., on[1][1], 5., 0.]);
        assert_eq!(off[2..6], [on[2], on[3], on[5], on[8]]);
        assert_eq!(on, flicker(&[]));
        let car = |seconds: f64| {
            let ctx = lua.create_table().unwrap();
            ctx.set("seconds", seconds).unwrap();
            ctx.set("map", 9).unwrap();
            let actor = lua.create_table().unwrap();
            for (key, v) in [
                ("world_x", 1.),
                ("world_y", 2.),
                ("world_z", 64.),
                ("mask", 1.),
            ] {
                actor.set(key, v).unwrap()
            }
            ctx.set("actors", vec![actor]).unwrap();
            let mut params = [[0.; 4]; PARAM_ROWS];
            evaluate(&lua, callback9.clone().unwrap(), ctx, &mut params).unwrap();
            let row = params[1][2] as usize;
            // Six lamps with their bulbs above the sidewalk.
            assert_eq!((params[1][0], params[1][3], row), (6., 1., 8));
            assert_eq!(params[3], [495., 287., 125., 69.]);
            assert_eq!(params[row + 1], [1., 2., 64., 1.]);
            params[row]
        };
        for i in 0..400 {
            let t = i as f64 / 20.;
            let ([x, y, dx, dy], [u, v, ..]) = (car(t), car(t + 0.05));
            assert!((308.0..=563.).contains(&x) && (222.0..=548.).contains(&y));
            // Not over the pavement of the square.
            assert!(!((353.0..530.).contains(&x) && (267.0..503.).contains(&y)));
            assert!((dx.hypot(dy) - 1.).abs() < 1e-3);
            assert!(((u - x) * dx + (v - y) * dy - 3.5).abs() < 0.05, "at {t}");
        }
        assert_eq!(sample(12.)[2], 0.);
        assert_eq!(sample(24.)[0], 1.);
        assert_eq!(sample(48.)[1], 1.);
        assert_eq!(sample(74.), [0., 0., 1., 1.]);
        assert_eq!(sample(64.)[3], 0.);
        assert!(sample(67.)[3] < sample(70.)[3]);
        assert!(sample(70.)[3] < sample(74.)[3]);
        assert_eq!(sample(84.)[2], 0.);
        assert!(sample(84.)[3] > sample(91.)[3]);
        assert!(sample(91.)[3] > sample(99.)[3]);
        assert_eq!(sample(100.)[3], 0.);
        assert_eq!(sample(74.)[2..], sample(115.)[2..]);
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn mesh_overlay_replaces_the_weather() {
        let mut game = crate::test_game(4568);
        game.levels = Some("assets/levels".into());
        game.mods = Some("examples/nightfall".into());
        game.scripts = Some(game.load_scripts().unwrap());
        game.debug.meshes = true;
        assert_eq!(game.run(), Err(String::new()));
        let map = game.devices.picture().map.as_ref().unwrap();
        let effect = map.effect.as_ref().unwrap();
        assert_eq!(effect.art.name, "meshes");
        assert!(effect.params[0][0] >= 1.);
        // Every actor stands within the width of its card.
        for i in 0..effect.params[0][0] as usize {
            let [card, foot] = [effect.params[1 + 2 * i], effect.params[2 + 2 * i]];
            assert!((card[0]..=card[2]).contains(&foot[0]), "{card:?} {foot:?}");
        }
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn demo_records_the_weather_with_the_picture() {
        let mut game = crate::test_game(4568);
        game.mods = Some("examples/nightfall".into());
        game.scripts = Some(game.load_scripts().unwrap());
        assert_eq!(game.run(), Err(String::new()));
        let map = game.devices.picture().map.as_ref().unwrap();
        assert_eq!(map.scene_id, 0xab);
        let effect = map.effect.as_ref().unwrap();
        assert_eq!(effect.params[0], [0., 0., 1., 1.]);
        assert_eq!(map.map_id, 0x5D);
        assert!(!map.actors.is_empty());
        // The strength is a matter of taste, but the sample has reflections on.
        assert!(effect.params[1][1] > 0.);
        // The bulb of the third lamp, and the height of the sidewalk.
        assert_eq!(effect.params[4], [339., 411., 125., 69.]);
        let tile = map.cells
            [crate::assets::levels::LAYER + (crate::assets::levels::BORDER + 50) * 64 + 31];
        assert_eq!(
            map.sources.as_ref().unwrap()[usize::from(tile & 1023)].top & 0x3fff,
            0x171f
        );
    }

    #[test]
    fn rejects_bad_effects() {
        let lua = Lua::new();
        let mut effects = Effects::default();
        for name in ["../street.wgsl", "missing.wgsl"] {
            let opts = lua.create_table().unwrap();
            opts.set("shader", name).unwrap();
            assert!(
                effects
                    .register(Path::new("mod.lua"), 1, false, opts, &|_| unreachable!())
                    .is_err()
            );
        }
        for body in [
            "return {{1,2}}",
            "return {{1,2,3,0/0}}",
            "coroutine.yield({})",
            "while true do end",
            "local t={} for i=1,65 do t[i]={0,0,0,0} end return t",
        ] {
            let f = lua.load(body).into_function().unwrap();
            assert!(
                evaluate(
                    &lua,
                    f,
                    lua.create_table().unwrap(),
                    &mut [[0.; 4]; PARAM_ROWS]
                )
                .is_err(),
                "{body}"
            );
        }
    }
}
