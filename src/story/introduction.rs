//! The opening after the logos: the story crawl, then the flight over the city.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::assets::word;
use crate::devices::settings::{Axis, Setting::*};
use crate::devices::video::*;
impl Game<'_> {
    pub fn movie(&mut self) -> Result<bool> {
        self.mark("Crawl");
        self.command(2, 0x7f7f)?;
        let begin = self.host.frame;
        self.prepare(Asset::IntroductionStage);
        let text = self.rom.unpack(Asset::IntroductionText);
        let font = self.rom.unpack(Asset::IntroductionFont);
        self.movie_sound()?;
        self.until(begin + 23)?;
        self.fade(true)?;
        let mut map = [0; 2048];
        let mut lines = text.split(|&v| v == 0);
        let mut y = 0;
        let mut paused = false;
        for tick in 0..980 {
            if !paused && tick % 3 == 0 {
                y += 1;
                if y % 8 == 0 {
                    let line = lines.next().unwrap_or(&[]);
                    if line.is_empty() {
                        paused = true;
                    }
                    let start = (y as usize * 8 + 0x780) & 2047;
                    map[start..start + 64].fill(0);
                    let pos = start + 2 * ((32 - line.len()) / 2);
                    for (i, c) in line.iter().enumerate() {
                        let tile = word(&font, (*c as usize - 32) * 2) & 0xc0ff;
                        map[pos + 2 * i..pos + 2 * i + 2].copy_from_slice(&tile.to_le_bytes())
                    }
                }
            }
            tiles(&mut self.devices, 0x1000, &map);
            set(&mut self.devices, Scroll(2, Axis::Y), y);
            self.frame()?;
            if self.host.held != 0 {
                self.command(2, 0)?;
                self.fade(false)?;
                return Ok(false);
            }
            if tick == 120 {
                self.command(8, 0)?;
                self.command(2, 0x7f7f)?;
                self.request(1, 0)?
            }
        }
        self.until(begin + 1019)?;
        self.fade(false)?;
        self.city()
    }
}
