//! Compile the game's run-length encoded row effects once per frame.
//! The picture uses a sorted change list. Waits retain the cost of each row.
use crate::devices::Devices;
use crate::devices::picture::HEIGHT;
use crate::devices::settings::{Axis, Setting, Setting::*};
use crate::state::tables::Source;
#[derive(Clone, Copy)]
pub enum Effect {
    Edges,
    Layers,
    Landscape,
    MessageMap,
    MessageScroll,
}
impl Effect {
    fn settings(self) -> &'static [Setting] {
        match self {
            Self::Edges => &[WindowEdge(0), WindowEdge(1)],
            Self::Layers => &[MainLayers],
            Self::Landscape => &[Scroll(1, Axis::X)],
            Self::MessageMap => &[LayerMap(2)],
            Self::MessageScroll => &[Scroll(2, Axis::Y)],
        }
    }
}
/// A setting that changes at a row of the picture.
pub struct Change {
    pub row: usize,
    pub setting: Setting,
    pub value: u16,
}
#[derive(Default)]
pub(super) struct LineEffects {
    pub enabled: u8,
    pub tables: [Option<(Effect, Source)>; 8],
    changes: Vec<Change>,
    cost: Vec<u64>,
    row: usize,
    cursor: usize,
}
impl Devices {
    pub(super) fn tick_video(&mut self) {
        if self.frozen() {
            return;
        }
        while self.video.tick(&mut self.clock) {
            self.video.take(if self.effects.enabled == 0 {
                &[]
            } else {
                &self.effects.changes
            })
        }
    }
    fn compile_rows(&mut self) {
        let mut changes = std::mem::take(&mut self.effects.changes);
        changes.clear();
        let mut cost = std::mem::take(&mut self.effects.cost);
        cost.clear();
        cost.resize(HEIGHT + 1, 18);
        for (slot, table) in self.effects.tables.iter().enumerate() {
            let Some((effect, source)) = *table else {
                continue;
            };
            if self.effects.enabled >> slot & 1 == 0 {
                continue;
            }
            let mut at = 0;
            let mut next = || {
                let v = match source {
                    Source::Table(b) => self.memory.tables.byte(b, at),
                    Source::Asset(a) => self.asset(a + at),
                };
                at += 1;
                v
            };
            let mut row = 0;
            while row <= HEIGHT {
                let count = next();
                if count == 0 {
                    break;
                }
                let lines = if count == 128 {
                    128
                } else {
                    (count & 127) as usize
                };
                let updates = if count > 128 { lines } else { 1 };
                for y in row..(row + updates).min(HEIGHT + 1) {
                    for &setting in effect.settings() {
                        let mut value = next() as u16;
                        if setting.bytes() == 2 {
                            value |= (next() as u16) << 8
                        }
                        changes.push(Change {
                            row: y,
                            setting,
                            value,
                        });
                        cost[y] += 8 * setting.bytes();
                    }
                }
                row += lines;
                if row <= HEIGHT + 1 {
                    cost[row - 1] += 8
                }
            }
        }
        changes.sort_by_key(|c| c.row);
        self.effects.changes = changes;
        self.effects.cost = cost;
        self.effects.row = 0;
        self.effects.cursor = 0;
    }
    pub(super) fn scanline(&mut self) {
        if self.frozen() {
            return;
        }
        if self.clock.begin_lines() {
            if self.effects.enabled != 0 {
                self.clock.ticks += 18;
                self.compile_rows()
            } else {
                self.effects.changes.clear();
                self.effects.row = 0;
                self.effects.cost.clear()
            }
        }
        if !self.clock.next_line() || self.effects.enabled == 0 {
            return;
        }
        let e = &mut self.effects;
        let row = e.row;
        e.row += 1;
        // The skyline starts partway through a frame, before the first
        // table has been latched. Budget the initial 128-row window run
        // (first row held, then two values per row and one run boundary).
        let initial = if e.cost.is_empty()
            && e.enabled == 128
            && matches!(e.tables[7], Some((Effect::Edges, _)))
            && (1..128).contains(&row)
        {
            16 + 8 * u64::from(row == 127)
        } else {
            0
        };
        self.clock.ticks += e.cost.get(row).copied().unwrap_or(18 + initial);
        // The last value stays for what comes after the effect.
        while let Some(change) = e.changes.get(e.cursor) {
            if change.row > row {
                break;
            }
            self.video.settings().change(change.setting, change.value);
            e.cursor += 1
        }
    }
}
