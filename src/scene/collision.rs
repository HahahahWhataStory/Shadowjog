//! Boxes that stop actors, and the lists of them in each of 16 x 16 cells.
//! Scenery is entered once per scene, actors again on every tick.
use crate::Game;
use crate::state::Field;

const BOXES: usize = 268;
const BOX: usize = 12;
/// Actors take the boxes from here on.
pub(crate) const FIRST_ACTOR_BOX: BoxId = BoxId(0xa74);
/// The end of a cell's list, or any other negative link.
pub(crate) const END: u16 = 0xffff;

/// A box is known by its byte offset, as in the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BoxId(pub u16);

/// Near corner, then far corner, in the order of the original.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Bound {
    Left,
    Top,
    Floor,
    Right,
    Bottom,
    Ceiling,
}
use Bound::*;
pub(crate) const BOUNDS: [Bound; 6] = [Left, Top, Floor, Right, Bottom, Ceiling];

pub(crate) struct Boxes {
    bounds: [[u16; 6]; BOXES],
    owners: [u16; BOXES],
}
impl Default for Boxes {
    fn default() -> Self {
        Self {
            bounds: [[0; 6]; BOXES],
            owners: [0; BOXES],
        }
    }
}
impl BoxId {
    pub(crate) fn next(self) -> Self {
        Self(self.0 + BOX as u16)
    }
    fn index(self) -> Option<usize> {
        let i = self.0 as usize;
        (i.is_multiple_of(BOX) && i / BOX < BOXES).then_some(i / BOX)
    }
    fn word(
        self,
        g: &mut Game,
        write: Option<u16>,
        find: impl FnOnce(&mut Boxes, usize) -> &mut u16,
    ) -> u16 {
        g.devices.word_time(|s| {
            let Some(index) = self.index() else {
                return write.unwrap_or(0);
            };
            let word = find(&mut s.boxes, index);
            if let Some(v) = write {
                *word = v
            }
            *word
        })
    }
    fn bound(self, g: &mut Game, bound: Bound, write: Option<u16>) -> u16 {
        self.word(g, write, |b, i| &mut b.bounds[i][bound as usize])
    }
    pub(crate) fn get(self, g: &mut Game, bound: Bound) -> u16 {
        self.bound(g, bound, None)
    }
    pub(crate) fn set(self, g: &mut Game, bound: Bound, v: u16) {
        self.bound(g, bound, Some(v));
    }
    /// An actor, or zero or `NONE` for scenery.
    pub(crate) fn owner(self, g: &mut Game) -> u16 {
        self.word(g, None, |b, i| &mut b.owners[i])
    }
    pub(crate) fn set_owner(self, g: &mut Game, v: u16) {
        self.word(g, Some(v), |b, i| &mut b.owners[i]);
    }
}

/// Handle of the cell at a position in pixels. Cells are 64 pixels wide.
pub(crate) fn cell(x: u16, y: u16) -> u32 {
    (((y & 0x3c0) >> 1) | ((x & 0x3c0) >> 5)) as u32
}
impl Game<'_> {
    /// The box at a link, and the link after it.
    pub(crate) fn linked_box(&mut self, link: u16) -> BoxId {
        BoxId(self.get(Field::LinkBox(link as u32)))
    }
    pub(crate) fn next_link(&mut self, link: u16) -> u16 {
        self.get(Field::LinkNext(link as u32))
    }
}
