//! Starting the engine: layers, sprites, windows and a new character.
//! init_engine runs after the title and again after every film and the Matrix.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::devices::picture::Target;
use crate::devices::settings::Setting::*;
use crate::state::tables::{MAP_SOURCE, SCREEN, Source};
use crate::state::{Attribute, Field, Ref};

const NONE: u16 = 0xffff;
impl Game<'_> {
    /// Give a value to the first elements of an array.
    fn fill(&mut self, array: fn(u32) -> Field, count: u32, v: u16) {
        for i in 0..count {
            self.set(array(2 * i), v)
        }
        self.devices.sync()
    }
    /// Everything that has to be there before the first scene.
    pub(crate) fn set_up(&mut self) -> Result {
        // Layers.
        self.settings(&[
            (Mode, 9),
            (SpriteTiles, 0),
            (LayerMap(0), 0x70),
            (LayerMap(1), 0x74),
            (LayerMap(2), 0x78),
            (LayerTiles(0), 0x11),
            (LayerTiles(1), 5),
        ]);
        for (p, v) in [
            (Field::MainLayers(0), 0),
            (Field::SubLayers(0), 0),
            (Field::Brightness(0), 0x80),
            (Field::FadeStep(0), 0),
            (Field::MaskedLayers(0), 0),
            (Field::LineChannels(0), 0),
            (Field::PortraitPending(0), NONE),
            // The cursor.
            (Field::PointerVelocity(0), 0),
            (Field::PointerVelocity(2), 0),
            (Field::PointerPosition(0), 0x8000),
            (Field::PointerPosition(2), 0x8000),
            (Field::PointerShape(0), 0),
            (Field::PointerUpload(0), 0),
            (Field::Focus(0), NONE),
            // The camera and the map.
            (Field::Player(0), NONE),
            (Field::ScrollX(0), 0),
            (Field::ScrollY(0), 0),
            (Field::ScrollSpeedX(0), 0),
            (Field::ScrollSpeedY(0), 0),
            (Field::ColumnsDirty(0), 0),
            (Field::RowsDirty(0), 0),
            (Field::MapBusy(0), 0),
        ] {
            self.set(p, v)
        }
        self.devices.graphics_cost(3);
        self.set(Field::ColorCount(0), 0);
        self.forget_palettes();
        self.devices.graphics_cost(2);
        self.clear_sprites()?;
        self.set_up_windows()
    }
    /// No actor has sprites or tiles.
    pub(crate) fn clear_sprites(&mut self) -> Result {
        self.set(Field::SpritesPending(0), 0);
        self.set(Field::PaletteCount(0), 0);
        self.fill(Field::PaletteSlot, 70, NONE);
        self.fill(Field::Kind, 44, NONE);
        self.devices.blit(
            Target::Sprites,
            Source::Asset(Asset::HiddenSprite.into()),
            544,
            true,
            12,
        );
        self.devices.sync();
        self.devices.graphics_cost(2);
        for (p, v) in [
            (Field::LastActor(0), 0xfffe),
            (Field::SpriteTail(0), 0xfffe),
            (Field::FreeSprites(0), 0x40),
            (Field::SpriteHead(0), 2),
        ] {
            self.set(p, v)
        }
        // The free sprite tiles as a list. Every second row belongs to the
        // lower halves.
        for i in (0..0xf0).step_by(2) {
            let next = i + 2;
            let next = if next & 16 != 0 { next + 16 } else { next };
            self.set(Field::SpriteLink(i as u32), next)
        }
        self.drawing_time(6000)
    }
    fn set_up_windows(&mut self) -> Result {
        self.devices
            .queue_tiles(0x5000, Source::Asset(Asset::WindowFrame.into()), 0x170);
        self.devices.sync();
        let layers = self.low(Field::MainLayers(0));
        self.devices.blit(
            Target::Palette(0),
            Source::Asset(Asset::CursorTiles.into()),
            0x30,
            false,
            9,
        );
        self.devices.sync();
        self.devices.graphics_cost(9);
        self.settings(&[(BlendSource, 2), (BlendMode, 0x37)]);
        self.set_low(Field::MainLayers(0), layers | 4);
        self.fill(Field::ActiveWindow, 16, 0);
        self.fill(Field::MessageWindow, 4, NONE);
        // For the only style there is: border, colors and backdrop.
        self.set(Field::WindowStyle(0), 0);
        self.set(Field::WindowSet(0), 0);
        let block = self.follow(Asset::WindowTilesLink);
        self.unpack(block, SCREEN, None)?;
        let size = self.data16(block);
        self.devices.blit(
            Target::Tiles(0x50b8, 1),
            Source::Table(SCREEN),
            size,
            false,
            8,
        );
        self.devices.sync();
        self.devices.graphics_cost(7);
        let colors = self.follow(Asset::WindowColorsLink);
        let palette: [u8; 6] = std::array::from_fn(|i| self.data8(colors + i as u32));
        crate::devices::video::colors(&mut self.devices, 13, &palette);
        self.set_place(Ref::Backdrop, colors + 6);
        self.devices.elapse(8);
        self.draw_backdrop()?;
        for (p, v) in [
            (Field::FreeTile(0), 0x2027),
            (Field::ClearTiles(0), 0),
            (Field::SendLine(0), 0),
            (Field::FetchTile(0), 0),
            (Field::FirstWindow(0), 0),
            (Field::ShakeTime(0), 0),
            (Field::TopWindow(0), 0xfffe),
            (Field::SendWindows(0), 1),
        ] {
            self.set(p, v)
        }
        self.window_tiles();
        Ok(())
    }
    /// The story, inventory and character of a new game.
    pub(crate) fn new_character(&mut self) -> Result {
        self.unpack(Asset::NewGameObjects, MAP_SOURCE, None)?;
        let state = self.devices.state();
        let bytes = (0..).map(|i| state.tables.byte(MAP_SOURCE, i));
        state.objects.load(bytes);
        self.fill(Field::StoryBits, 32, 0);
        self.reset_roster();
        // Attributes, skills and 30 points of health.
        for (a, v) in [
            (Attribute::Body, 3),
            (Attribute::Magic, 0),
            (Attribute::Strength, 3),
            // Attribute::Reserved keeps its value.
            (Attribute::Charisma, 3),
            (Attribute::MaxHealth, 30),
            (Attribute::Firearms, 1),
            (Attribute::Throwing, 0),
            (Attribute::Melee, 0),
            (Attribute::Computer, 1),
            (Attribute::Leadership, 0),
            (Attribute::Negotiation, 0),
            (Attribute::Powerball, 0),
            (Attribute::Heal, 0),
            (Attribute::Invisibility, 0),
            (Attribute::Armor, 0),
            (Attribute::SummonSpirit, 0),
            (Attribute::Freeze, 0),
        ] {
            self.set_attribute(a, v)
        }
        for (p, v) in [
            (Field::MoneyLow(0), 0),
            (Field::MoneyHigh(0), 0),
            (Field::Karma(0), 0),
            (Field::SpellScript(0), 0),
            // "None".
            (Field::SpellName(0), 0x716c),
        ] {
            self.set(p, v)
        }
        for a in [
            Attribute::Sunglasses,
            Attribute::DermalArmor,
            Attribute::WiredReflexes,
        ] {
            self.set_attribute(a, 0)
        }
        self.set(Field::PhoneNumber(0), 0);
        Ok(())
    }
}
