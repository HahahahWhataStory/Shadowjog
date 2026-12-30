//! How long it takes to find room for a script's variables.
//!
//! Lua owns the variables. The original kept those of all scripts in one small
//! block of memory, and searched it from the start for each new script. That
//! search takes time, and the clock of the game drives the music, the pictures
//! and the random numbers. This model repeats the search with sizes alone.

/// Bytes the original has for all running scripts together.
const CAPACITY: u16 = 0x7cc;
/// Size and link in front of each block.
const HEADER: u16 = 4;
/// A remainder of up to this size stays with the block it was cut from.
const SMALLEST_REST: u16 = 5;
/// Clock ticks to read or write one word.
const WORD: u64 = 16;
/// Words written to describe a new script, besides its arguments.
const DESCRIPTION: u64 = 6;

struct Block {
    size: u16,
    /// The task that uses it.
    owner: Option<usize>,
}
/// Blocks in the order they lie in memory.
pub(crate) struct ScriptMemory(Vec<Block>);

impl Default for ScriptMemory {
    fn default() -> Self {
        Self(vec![Block {
            size: CAPACITY,
            owner: None,
        }])
    }
}
impl ScriptMemory {
    /// Forget all scripts. Returns the time this takes.
    pub(crate) fn clear(&mut self) -> u64 {
        *self = Self::default();
        2 * WORD
    }
    /// Take the first block that is large enough, joining free neighbors on the
    /// way. Returns the time, or None if there is no room.
    pub(crate) fn start(&mut self, task: usize, size: u16, arguments: u64) -> Option<u64> {
        let blocks = &mut self.0;
        let (mut i, mut words) = (0, 0);
        loop {
            let block = blocks.get(i)?;
            words += 2;
            if block.owner.is_some() {
                i += 1;
            } else if block.size >= size {
                let rest = block.size - size;
                let split = rest >= SMALLEST_REST;
                blocks[i].owner = Some(task / 2);
                if split {
                    blocks[i].size = size;
                    let rest = Block {
                        size: rest - HEADER,
                        owner: None,
                    };
                    blocks.insert(i + 1, rest);
                }
                words += if split { 4 } else { 1 };
                // The arguments go to the script's stack.
                return Some((words + DESCRIPTION + arguments) * WORD);
            } else if let Some(next) = blocks.get(i + 1) {
                words += 1;
                if next.owner.is_some() {
                    i += 1;
                } else {
                    blocks[i].size += HEADER + next.size;
                    blocks.remove(i + 1);
                    words += 3
                }
            } else {
                return None;
            }
        }
    }
    /// The time a script takes to fetch its arguments when it first runs.
    pub(crate) fn enter(arguments: u64) -> u64 {
        (2 + arguments) * WORD
    }
    /// Give a script's block back. It is joined with others only when needed.
    pub(crate) fn finish(&mut self, task: usize) -> u64 {
        for block in &mut self.0 {
            if block.owner == Some(task / 2) {
                block.owner = None
            }
        }
        3 * WORD
    }
    #[cfg(test)]
    fn sizes(&self) -> Vec<(u16, bool)> {
        self.0.iter().map(|b| (b.size, b.owner.is_some())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::tasks::TASKS;

    #[test]
    fn first_fit_splits_and_joins() {
        let mut memory = ScriptMemory::default();
        // Two reads, four writes for the split, six for the description.
        assert_eq!(memory.start(0, 100, 2), Some((2 + 4 + 6 + 2) * WORD));
        assert_eq!(memory.start(2, 50, 0), Some((4 + 4 + 6) * WORD));
        memory.finish(0);
        memory.finish(2);
        assert_eq!(memory.sizes()[..2], [(100, false), (50, false)]);
        // The first two free blocks are joined. A rest of four bytes stays.
        assert_eq!(memory.start(4, 150, 0), Some((2 + 4 + 2 + 1 + 6) * WORD));
        assert_eq!(memory.sizes()[0], (154, true));
        assert_eq!(memory.sizes().len(), 2);
    }
    #[test]
    fn a_full_memory_is_reported() {
        let mut memory = ScriptMemory::default();
        assert!(memory.start(0, CAPACITY + 1, 0).is_none());
        for task in 0..TASKS {
            if memory.start(2 * task, 400, 0).is_none() {
                assert_eq!(task, 4);
                memory.clear();
                return assert_eq!(memory.sizes(), [(CAPACITY, false)]);
            }
        }
        panic!("the memory never filled up")
    }
}
