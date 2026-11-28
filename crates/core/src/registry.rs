//! Какие геймпады подключены: один геймпад по USB и BT не двоится.

use crate::{Bus, Mac, Model};

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub key: String,
    pub model: Model,
    pub bus: Bus,
    pub mac: Option<Mac>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PadId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub id: PadId,
    pub active: Connection,
    pub standby: Vec<Connection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Connected(PadId),
    Switched { id: PadId, bus: Bus },
    Disconnected(PadId),
}

#[derive(Default)]
pub struct Registry {
    /// Соединения каждого подключённого геймпада в порядке появления; пустых списков нет.
    pads: Vec<(PadId, Vec<Connection>)>,
    /// Id, выданные геймпадам с известным MAC.
    known: Vec<(Mac, PadId)>,
    last_id: u32,
}

impl Registry {
    pub fn add(&mut self, c: Connection) -> Option<Change> {
        if self.pads.iter().flat_map(|p| &p.1).any(|x| x.key == c.key) {
            return None;
        }
        let same_pad = c.mac.and_then(|mac| {
            self.pads
                .iter_mut()
                .find(|p| p.1.iter().any(|x| x.mac == Some(mac)))
        });
        if let Some((id, list)) = same_pad {
            let before = active(list);
            let bus = c.bus;
            list.push(c);
            return (active(list) != before).then_some(Change::Switched { id: *id, bus });
        }
        let id = self.id_for(c.mac);
        self.pads.push((id, vec![c]));
        self.pads.sort_by_key(|p| p.0 .0);
        Some(Change::Connected(id))
    }

    pub fn remove(&mut self, key: &str) -> Option<Change> {
        let (pad, index) = self.pads.iter().enumerate().find_map(|(pad, p)| {
            let index = p.1.iter().position(|c| c.key == key)?;
            Some((pad, index))
        })?;
        let (id, list) = &mut self.pads[pad];
        let id = *id;
        let was_active = active(list) == index;
        list.remove(index);
        if list.is_empty() {
            self.pads.remove(pad);
            return Some(Change::Disconnected(id));
        }
        let bus = list[active(list)].bus;
        was_active.then_some(Change::Switched { id, bus })
    }

    /// Только подключённые, по возрастанию id.
    pub fn pads(&self) -> Vec<Pad> {
        self.pads
            .iter()
            .map(|(id, list)| {
                let mut standby = list.clone();
                let active = standby.remove(active(list));
                Pad {
                    id: *id,
                    active,
                    standby,
                }
            })
            .collect()
    }

    fn id_for(&mut self, mac: Option<Mac>) -> PadId {
        if let Some(&(_, id)) = self.known.iter().find(|(m, _)| Some(*m) == mac) {
            return id;
        }
        self.last_id += 1;
        let id = PadId(self.last_id);
        if let Some(mac) = mac {
            self.known.push((mac, id));
        }
        id
    }
}

/// Номер активного соединения: первое по USB, иначе первое. Список не пуст.
fn active(list: &[Connection]) -> usize {
    list.iter().position(|c| c.bus == Bus::Usb).unwrap_or(0)
}
