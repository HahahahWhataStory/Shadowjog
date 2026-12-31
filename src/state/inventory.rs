//! Persistent object data. The same record can represent health for an
//! actor or quantity for an item. The ID of an object is its place in the list of objects.
use crate::Game;
use crate::assets::Asset;
use crate::assets::Assets;
use crate::host::Fix;
use crate::scripts::dispatch::Service;
use crate::state::save::Slot;
use crate::state::{Field, State};

const COUNT: usize = 703;
const DISCARDED: u16 = 0x1538;
const UNOWNED: u16 = 0xffff;
/// The vest that the Dark Blade sells.
const SHOP_VEST: u16 = 0x18a3;
const OUT_OF_STOCK: u16 = 1;

#[derive(Default, Clone, Copy)]
struct ObjectState {
    data: u8,
    flags: u8,
    quantity: u8,
    owner: u16,
}
pub(crate) struct Objects([ObjectState; COUNT]);
impl Default for Objects {
    fn default() -> Self {
        Self([ObjectState::default(); COUNT])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Property {
    Data = 0,
    Flags = 1,
    Quantity = 2,
    Owner = 3,
}

impl Objects {
    pub(crate) fn exchange(&mut self, slot: &mut Slot) {
        for item in &mut self.0 {
            slot.byte(&mut item.data);
            slot.byte(&mut item.flags);
            slot.byte(&mut item.quantity);
            slot.word(&mut item.owner)
        }
    }
    /// The objects of a new game, in the format of a saved one.
    pub(crate) fn load(&mut self, bytes: impl Iterator<Item = u8>) {
        let bytes: Vec<u8> = bytes.take(COUNT * 5).collect();
        for (item, b) in self.0.iter_mut().zip(bytes.chunks_exact(5)) {
            *item = ObjectState {
                data: b[0],
                flags: b[1],
                quantity: b[2],
                owner: u16::from_le_bytes([b[3], b[4]]),
            }
        }
    }
}

/// The number of an object's record from 1 up, or 0 for an object without one.
#[derive(Clone, Copy)]
pub(crate) struct Record(pub u16);

impl Assets<'_> {
    pub(crate) fn object_record(self, id: u16) -> Record {
        Record::from_asset(self.u16(Asset::Objects + 1 + id as usize))
    }
}

impl State {
    /// Without a record, the original reads the arguments of the service.
    fn nobody(&self, byte: u32) -> u8 {
        self.fields.arguments[byte as usize / 2].value.to_le_bytes()[byte as usize % 2]
    }
}
impl Record {
    /// Object descriptions count the bytes of the saved records before theirs.
    pub(crate) fn from_asset(place: u16) -> Self {
        Self(place.checked_sub(0x2e00).map_or(0, |i| i / 5 + 1))
    }
    pub(crate) fn present(self) -> bool {
        self.0 != 0
    }
    fn access(self, game: &mut Game, field: Property, write: Option<u16>) -> u16 {
        let index = (self.0 as usize).wrapping_sub(1);
        if field == Property::Owner {
            return game.devices.word_time(|s| {
                let Some(item) = s.objects.0.get_mut(index) else {
                    return s.nobody(3) as u16 | (s.nobody(4) as u16) << 8;
                };
                if let Some(v) = write {
                    item.owner = v
                }
                item.owner
            });
        }
        let value = game.devices.byte_time(|s| {
            let Some(item) = s.objects.0.get_mut(index) else {
                return s.nobody(field as u32);
            };
            let byte = match field {
                Property::Data => &mut item.data,
                Property::Flags => &mut item.flags,
                _ => &mut item.quantity,
            };
            if let Some(v) = write {
                *byte = v as u8
            }
            *byte
        });
        value as u16
    }
    pub(crate) fn owner(self, game: &mut Game) -> u16 {
        self.access(game, Property::Owner, None)
    }
    fn set_owner(self, game: &mut Game, owner: u16) {
        self.access(game, Property::Owner, Some(owner));
    }
    pub(crate) fn quantity(self, game: &mut Game) -> u8 {
        self.access(game, Property::Quantity, None) as u8
    }
    pub(crate) fn set_quantity(self, game: &mut Game, v: u8) {
        self.access(game, Property::Quantity, Some(v as u16));
    }
    pub(crate) fn belongs_to(self, game: &mut Game, owner: u16) -> bool {
        self.present() && self.owner(game) == owner
    }
    pub(crate) fn transfer(self, game: &mut Game, object: u16, owner: u16) {
        if self.present() {
            self.set_owner(game, owner);
            game.unequip(object)
        }
    }
    fn use_up(self, game: &mut Game) -> bool {
        if !self.present() {
            return true;
        }
        let left = self.quantity(game).wrapping_sub(1);
        self.set_quantity(game, left);
        left == 0
    }
}
pub(crate) struct InventoryItem {
    pub id: u16,
    pub label: u16,
    pub quantity: u8,
}

impl Game<'_> {
    /// Preserve descending object order and the order of timed reads.
    pub(crate) fn inventory_items(
        &mut self,
        owner: u16,
        mask: u16,
        kind: u16,
    ) -> Vec<InventoryItem> {
        let mut items = Vec::new();
        for n in (0..1191).rev() {
            let id = n * 7;
            let p = Asset::Objects + id as usize;
            if self.rom.at(p)[0] as u16 & mask == 0 {
                continue;
            }
            let record = self.rom.object_record(id);
            if !record.belongs_to(self, owner) {
                continue;
            }
            let descriptor = crate::assets::text::TYPES.0
                + crate::assets::text::TYPES.1 * self.rom.u16(p + 3) as usize;
            if self.rom.u16(descriptor + 4) & 3 == kind {
                items.push(InventoryItem {
                    id,
                    label: self.rom.u16(descriptor),
                    quantity: record.quantity(self),
                });
            }
        }
        items
    }

    pub(crate) fn actor_record(&mut self, actor: u32) -> Record {
        Record(self.get(Field::Record(actor)))
    }
    pub(crate) fn record_service(&mut self, entry: Service, a: u32, arg: u16) -> Option<u16> {
        let record = match entry {
            Service::IsOwner => self.rom.object_record(arg),
            Service::UseUp => {
                let item = self.get(Field::Item(a));
                self.rom.object_record(item)
            }
            Service::AddObjectCount
            | Service::GetObjectRecordByte
            | Service::GetObjectState
            | Service::ObjectCount
            | Service::ObjectOwner
            | Service::SetObjectRecordByte
            | Service::SetObjectState
            | Service::AddObjectState
            | Service::KeepObjectState
            | Service::SetObjectCount
            | Service::SetObjectOwner => self.rom.object_record(a as u16),
            _ => self.actor_record(a),
        };
        let truth = |b: bool| if b { u16::MAX } else { 0 };
        match entry {
            // The US version never puts the vest on sale. The saved record stays
            // as it is, so that the fix can be turned off again.
            Service::GetObjectState
                if a as u16 == SHOP_VEST && self.host.settings.fixes(Fix::Vest) =>
            {
                Some(record.access(self, Property::Flags, None) & !OUT_OF_STOCK)
            }
            Service::GetRecordByte | Service::GetObjectRecordByte => {
                Some(record.access(self, Property::Data, None))
            }
            Service::GetState | Service::GetObjectState => {
                Some(record.access(self, Property::Flags, None))
            }
            Service::GetHealth | Service::ObjectCount => Some(record.quantity(self) as u16),
            Service::GetOwner | Service::ObjectOwner => Some(record.owner(self)),
            Service::IsOwned => Some(truth(record.present() && record.owner(self) < 0x8000)),
            Service::IsOwner => Some(truth(record.belongs_to(self, a as u16))),
            Service::UseUp => Some(truth(record.use_up(self))),
            _ if !record.present() => None,
            _ => {
                let v = arg as u8;
                match entry {
                    Service::SetRecordByte | Service::SetObjectRecordByte => {
                        record.access(self, Property::Data, Some(arg));
                    }
                    Service::SetState
                    | Service::AddState
                    | Service::KeepState
                    | Service::SetObjectState
                    | Service::AddObjectState
                    | Service::KeepObjectState => {
                        let old = record.access(self, Property::Flags, None) as u8;
                        let new = match entry {
                            Service::AddState | Service::AddObjectState => old | v,
                            Service::KeepState | Service::KeepObjectState => old & v,
                            _ => v,
                        };
                        record.access(self, Property::Flags, Some(new as u16));
                    }
                    Service::SetHealth | Service::SetObjectCount => record.set_quantity(self, v),
                    Service::AddObjectCount => {
                        let count = record.quantity(self);
                        record.set_quantity(self, count.wrapping_add(v).min(6))
                    }
                    Service::GiveToPlayer => {
                        let player = self.get(Field::MemberObject(0));
                        record.set_owner(self, player)
                    }
                    Service::Discard => record.set_owner(self, DISCARDED),
                    Service::ClearOwner => record.set_owner(self, UNOWNED),
                    Service::SetObjectOwner => record.set_owner(self, arg),
                    _ => unreachable!(),
                }
                None
            }
        }
    }
}
