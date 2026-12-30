//! Line of sight between two actors. Scenery that blocks shots is a
//! list of boxes. The map is divided into cells of 16 x 16 position units, and
//! slopes are compared as products of cell distances.
use crate::Game;
use crate::Result;
use crate::state::{Field, POSITION, Ref};

const BOX: u32 = 12;

/// The 8-bit multiplier takes its factors from both halves of one word. A
/// distance over 255 therefore also disturbs the other factor.
fn product(distance: u16, across: u16) -> u16 {
    let word = distance | across.swap_bytes();
    (word & 255) * (word >> 8)
}
struct Line {
    from: [u16; 2],
    across: [u16; 2],
    /// The target lies towards lower coordinates.
    back: [bool; 2],
}
impl Line {
    /// Distance in cells from the shooter towards the target. None behind.
    fn ahead(&self, axis: usize, edge: u16) -> Option<u16> {
        let cell = edge / 4;
        if self.back[axis] {
            self.from[axis].checked_sub(cell)
        } else {
            cell.checked_sub(self.from[axis])
        }
    }
    /// Near and far edge of a box along one axis, as seen by the shooter.
    fn edges(&self, axis: usize, low: u16, high: u16) -> (u16, u16) {
        if self.back[axis] {
            (high, low)
        } else {
            (low, high)
        }
    }
    /// Whether the line, seen from above, passes through the box.
    fn crosses(&self, x: (u16, u16), y: (u16, u16)) -> bool {
        let [dx, dy] = self.across;
        let Some(far_x) = self.ahead(0, x.1) else {
            return false;
        };
        let near_y = self.ahead(1, y.0);
        if near_y.is_some_and(|near| product(far_x, dy) < product(near, dx)) {
            return false;
        }
        let Some(far_y) = self.ahead(1, y.1) else {
            return near_y.is_some();
        };
        self.ahead(0, x.0)
            .is_none_or(|near| product(far_y, dx) >= product(near, dy))
    }
}

impl Game<'_> {
    /// None when something is in the way, otherwise whether the target has
    /// partial cover.
    pub(crate) fn sight(&mut self, from: u32, to: u32) -> Result<Option<bool>> {
        self.set(Field::Temp3(0), 0);
        let list = self.place(Ref::Sight);
        let count = if let Some(room) = &self.world.room {
            room.layers[crate::assets::world::SIGHT].len() as u32
        } else {
            self.data8(list) as u32
        };
        if count == 0 {
            self.drawing_time(140)?;
            return Ok(Some(false));
        }
        let mut line = Line {
            from: [0; 2],
            across: [0; 2],
            back: [false; 2],
        };
        let mut span = [(0, 0); 2];
        for (i, p) in POSITION[..2].iter().enumerate() {
            let [a, b] = [from, to].map(|actor| self.get(p(actor)) / 4);
            span[i] = (a.min(b), a.max(b));
            line.from[i] = a / 4;
            line.back[i] = b / 4 < a / 4;
            line.across[i] = (a / 4).abs_diff(b / 4)
        }
        let quadrant = 2 * u16::from(line.back[0]) + u16::from(line.back[1]);
        self.set(Field::Temp0(0), quadrant);
        let tall = self.get(Field::ActorHeight(to));
        self.set(Field::Temp2(0), tall);
        let bottom = self.get(Field::Z(to)) / 4;
        let top = bottom.wrapping_add(tall);
        // Shots leave at three quarters of the shooter's height.
        let height = self.get(Field::ActorHeight(from));
        let eye = (height / 2 + height / 4).wrapping_add(self.get(Field::Z(from)) / 4);

        self.drawing_time(1550)?;
        let mut cover = false;
        for i in 0..count {
            let p = list + 1 + BOX * i;
            let [left, near, right, far, ceiling] = if let Some(room) = &self.world.room {
                let [x, y, _, a, b, h] =
                    room.layers[crate::assets::world::SIGHT][i as usize].bounds;
                [x, y, a, b, h]
            } else {
                [0, 2, 6, 8, 10].map(|d| self.data16(p + d))
            };
            self.drawing_time(880)?;
            if span[0].1 < left || span[1].1 < near || right < span[0].0 || far < span[1].0 {
                continue;
            }
            let x = line.edges(0, left, right);
            let y = line.edges(1, near, far);
            self.drawing_time(560)?;
            if !line.crosses(x, y) {
                continue;
            }
            self.drawing_time(1000)?;
            // Follow the axis on which the line enters the box.
            let (enter_x, enter_y) = (line.ahead(0, x.0), line.ahead(1, y.0));
            let along_y = match (enter_x, enter_y) {
                (None, _) => true,
                (_, None) => false,
                // The original compares with the wrong number here: the
                // offset of the next box in place of the first product.
                (_, Some(d)) => 1 + BOX * (i + 1) >= product(d, line.across[0]) as u32,
            };
            let axis = usize::from(along_y);
            let edge = if along_y { y } else { x };
            let distance = |edge: u16| {
                let cell = edge / 4;
                let d = if line.back[axis] {
                    line.from[axis].wrapping_sub(cell)
                } else {
                    cell.wrapping_sub(line.from[axis])
                };
                d & 255
            };
            let across = line.across[axis] & 255;
            let (low, eye8) = (ceiling & 255, eye & 255);
            // Height at which the line of sight just clears the box, where
            // the target stands.
            let clear = if low >= eye8 {
                let rise = ((low - eye8) * across)
                    .checked_div(distance(edge.0))
                    .unwrap_or(0xffff);
                match eye.checked_add(rise) {
                    Some(h) => h,
                    None => {
                        self.set(Field::Temp1(0), (count - i) as u16);
                        return Ok(None);
                    }
                }
            } else {
                let fall = ((eye8 - low) * across)
                    .checked_div(distance(edge.1))
                    .unwrap_or(0xffff);
                match eye.checked_sub(fall).and_then(|h| h.checked_sub(1)) {
                    Some(h) => h,
                    None => continue,
                }
            };
            if clear < bottom {
                continue;
            }
            if clear >= top {
                self.set(Field::Temp1(0), (count - i) as u16);
                return Ok(None);
            }
            if (top - clear) << 1 < tall {
                cover = true;
                self.set(Field::Temp3(0), 0xffff)
            }
        }
        self.set(Field::Temp1(0), 0);
        Ok(Some(cover))
    }
}
