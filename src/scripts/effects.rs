//! Lua supplies a small snapshot with the map. A captured picture can be
//! drawn repeatedly without calling Lua or looking at a different scene.
use super::lua::sibling;
use crate::{Game, Result, state::Field};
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
}

#[derive(Clone)]
pub struct Snapshot {
    pub art: Rc<Art>,
    pub frame: u64,
    pub params: [[f32; 4]; 32],
}

#[derive(Default)]
pub struct Effects {
    scenes: HashMap<u16, (Rc<Art>, Option<Function>)>,
    files: HashMap<(PathBuf, Option<PathBuf>), Weak<Art>>,
}

fn png(path: &Path) -> Result<((u32, u32), Vec<u8>)> {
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
    pub fn register(&mut self, script: &Path, id: u16, options: Table) -> mlua::Result<()> {
        let file = |name: String, kind| sibling(script, &name, kind).map_err(mlua::Error::runtime);
        let path = file(options.get("shader")?, "shader")?;
        let texture = options
            .get::<Option<String>>("texture")?
            .map(|name| file(name, "texture"))
            .transpose()?;
        let key = (path, texture);
        let art = if let Some(art) = self.files.get(&key).and_then(Weak::upgrade) {
            art
        } else {
            let (path, texture) = &key;
            let source = fs::read_to_string(path)
                .map_err(|e| mlua::Error::runtime(format!("{}: {e}", path.display())))?;
            let (size, rgba) = match texture {
                Some(path) => png(path).map_err(mlua::Error::runtime)?,
                None => ((1, 1), vec![0; 4]),
            };
            let art = Rc::new(Art {
                name: path.display().to_string(),
                source,
                size,
                rgba,
            });
            self.files.insert(key, Rc::downgrade(&art));
            art
        };
        self.scenes.insert(id, (art, options.get("update")?));
        Ok(())
    }
}

fn update(
    lua: &Lua,
    callback: Function,
    game: &mut Game<'_>,
    scene: u16,
    camera: [i32; 2],
    snapshot: &mut Snapshot,
) -> mlua::Result<()> {
    let ctx = lua.create_table()?;
    ctx.set("scene", scene)?;
    ctx.set("frame", snapshot.frame)?;
    ctx.set("seconds", snapshot.frame as f64 / 60.0988)?;
    ctx.set("camera_x", camera[0])?;
    ctx.set("camera_y", camera[1])?;
    let actors = lua.create_table()?;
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
            if a == u32::from(player) {
                ctx.set("player", actor.clone())?;
            }
            actors.raw_push(actor)?;
        }
    }
    ctx.set("actors", actors)?;
    evaluate(lua, callback, ctx, &mut snapshot.params)
}

fn evaluate(
    lua: &Lua,
    callback: Function,
    ctx: Table,
    params: &mut [[f32; 4]; 32],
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
        return Err(mlua::Error::runtime(
            "return up to 32 vectors without yielding",
        ));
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
    pub(crate) fn update_scene_effect(&mut self) -> Result {
        let Some(scripts) = &self.scripts else {
            return Ok(());
        };
        if scripts.effects.scenes.is_empty() {
            return Ok(());
        }
        let mut view = None;
        self.devices
            .change_map(|m| view = Some((m.scene_id, m.camera)));
        let Some((id, camera)) = view else {
            return Ok(());
        };
        let Some((art, callback)) = scripts.effects.scenes.get(&id).cloned() else {
            return Ok(());
        };
        let mut snapshot = Snapshot {
            art,
            frame: self.devices.frame_number(),
            params: [[0.; 4]; 32],
        };
        if let Some(callback) = callback {
            let lua = scripts.lua.clone();
            // The outgoing map can still be fading as the next scene loads.
            self.at_once(|g| {
                if g.get(Field::Scene(0)) == id {
                    if let Err(e) = update(&lua, callback, g, id, camera, &mut snapshot) {
                        eprintln!("Scene {id:03X} effect disabled: {e}");
                        g.scripts.as_mut().unwrap().effects.scenes.remove(&id);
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

    #[test]
    fn weather_follows_game_time() {
        let lua = Lua::new();
        let script = Path::new("tests/mods/nightfall/nightfall.lua");
        let mut effects = Effects::default();
        lua.scope(|scope| {
            let register = scope
                .create_function_mut(|_, (id, options)| effects.register(script, id, options))?;
            lua.globals().set("register_scene_effect", register)?;
            lua.load("SCENE = {kitsune_0ab=171, leather_jacket_002=2}")
                .exec()?;
            lua.load(script).exec()
        })
        .unwrap();
        let (art, callback) = &effects.scenes[&171];
        assert!(Rc::ptr_eq(art, &effects.scenes[&2].0));
        assert_eq!(art.size, (64, 64));
        let sample = |seconds: f64| {
            let ctx = lua.create_table().unwrap();
            ctx.set("seconds", seconds).unwrap();
            let mut params = [[0.; 4]; 32];
            evaluate(&lua, callback.clone().unwrap(), ctx, &mut params).unwrap();
            params[0]
        };
        assert_eq!(sample(12.)[2], 0.);
        assert_eq!(sample(24.)[0], 1.);
        assert_eq!(sample(48.)[1], 1.);
        assert_eq!(sample(74.), [0., 0., 1., 1.]);
        assert_eq!(sample(74.), sample(74.));
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn demo_records_the_weather_with_the_picture() {
        let mut game = crate::test_game(4568);
        game.mods = Some("tests/mods/nightfall".into());
        game.scripts = Some(game.load_scripts().unwrap());
        assert_eq!(game.run(), Err(String::new()));
        let map = game.devices.picture().map.as_ref().unwrap();
        assert_eq!(map.scene_id, 0xab);
        let effect = map.effect.as_ref().unwrap();
        assert_eq!(effect.params[0], [0., 0., 1., 1.]);
        assert_eq!(effect.params[3], [455., 267., 448., 324.]);
    }

    #[test]
    fn rejects_bad_effects() {
        let lua = Lua::new();
        let mut effects = Effects::default();
        for name in ["../street.wgsl", "missing.wgsl"] {
            let opts = lua.create_table().unwrap();
            opts.set("shader", name).unwrap();
            assert!(effects.register(Path::new("mod.lua"), 1, opts).is_err());
        }
        for body in [
            "return {{1,2}}",
            "return {{1,2,3,0/0}}",
            "coroutine.yield({})",
            "while true do end",
            "local t={} for i=1,33 do t[i]={0,0,0,0} end return t",
        ] {
            let f = lua.load(body).into_function().unwrap();
            assert!(
                evaluate(&lua, f, lua.create_table().unwrap(), &mut [[0.; 4]; 32]).is_err(),
                "{body}"
            );
        }
    }
}
