//! Loading the Lua scripts, also again while the game is played.
use crate::scripts::lua::Scripts;
use crate::state::Field;
use crate::{Game, Result};
use std::path::Path;

impl Game<'_> {
    /// The scripts as they are on disk now, with those of mods.
    pub(crate) fn load_scripts(&self) -> Result<Scripts> {
        let usual = Path::new("mods");
        let mods = self.mods.as_deref();
        let mods = mods.or_else(|| usual.is_dir().then_some(usual));
        Scripts::load(self.rom, &self.rom.0.script_dir, mods)
    }
    /// Load the scripts again and start the scene over, as those that run cannot
    /// change halfway. If there is a mistake in them, the game goes on with what
    /// it had. True if the scene is new.
    pub(crate) fn reload_scripts(&mut self) -> Result<bool> {
        // As with the debug menu, there has to be a player.
        if self.get(Field::Player(0)) >= 0x8000 || self.get(Field::PartyLast(0)) >= 0x8000 {
            self.mark("No reload without a player");
            return Ok(false);
        }
        let scene = self.get(Field::Scene(0));
        let old = match self.load_scripts() {
            Ok(new) => self.scripts.replace(new),
            Err(e) => return Ok(self.keep_scripts(&e)),
        };
        // A room can need a script that is gone.
        let world = std::mem::take(&mut self.world);
        let room = self.enter_world(scene);
        self.world = world;
        if let Err(e) = room {
            self.scripts = old;
            return Ok(self.keep_scripts(&e));
        }
        let count = self.scripts.as_ref().map_or(0, Scripts::len);
        self.mark(&format!("Reloaded {count} Lua scripts"));
        self.set(Field::AimingWeapon(0), 0);
        self.set(Field::AimingSpell(0), 0);
        // The scripts that opened them end here.
        loop {
            let top = self.get(Field::TopWindow(0));
            if top >= 0x8000 {
                break;
            }
            self.close_window(top)?
        }
        self.set(Field::SceneRequest(0), 0xffff);
        self.load_scene(scene)?;
        Ok(true)
    }
    fn keep_scripts(&mut self, problem: &str) -> bool {
        // The calls inside of Lua do not help anyone.
        let problem = problem.split("\nstack traceback").next().unwrap_or(problem);
        self.mark(&format!("Scripts not reloaded: {problem}"));
        self.host.report(problem);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::controls::tests::club;
    use std::fs;

    #[test]
    #[ignore = "needs ROM assets"]
    fn scripts_change_during_play() {
        let dir = std::env::temp_dir().join(format!("shadowjog-{}-reload", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut g = club();
        g.mods = Some(dir.clone());
        let write = |body: &str| fs::write(dir.join("extra_1000.lua"), body).unwrap();
        let takes = |g: &Game| g.scripts.as_ref().unwrap().arguments(0x1000);
        assert_eq!(takes(&g), None);

        write("return function(a) sleep(1) end");
        assert_eq!(g.reload_scripts(), Ok(true));
        assert_eq!(takes(&g), Some(1));
        assert_eq!(g.get(Field::Scene(0)), 5);
        let now = g.host.time();
        while g.host.time() < now + 200 {
            g.tick().unwrap();
        }
        assert!(g.get(Field::Player(0)) < 0x8000);

        // A mistake leaves the scripts and the scene alone.
        write("return function(a, b) sleep(1)");
        let head = g.get(Field::Head(0));
        assert_eq!(g.reload_scripts(), Ok(false));
        assert_eq!(takes(&g), Some(1));
        assert_eq!(g.get(Field::Head(0)), head);
        // The menu that tells about it closes again.
        let now = g.host.time();
        g.host.events = vec![(now + 5, 0x8000)];
        while g.host.time() < now + 20 {
            g.tick().unwrap();
        }
        assert_eq!(g.get(Field::Scene(0)), 5);
        fs::remove_dir_all(&dir).unwrap();
    }
}
