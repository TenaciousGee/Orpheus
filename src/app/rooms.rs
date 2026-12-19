// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Sonos rooms: choose which rooms play together, and set each room's volume.

use super::copy;

/// Sonos room volumes run from 0 to 100.
const SONOS_VOLUME_MAX: f32 = 100.0;
/// Sonos takes a moment to regroup; re-read the rooms after this.
const ROOMS_SETTLE_MS: u64 = 900;
/// While a room's slider is dragged, only a value that has held this long
/// is sent, so the player isn't flooded with requests.
const VOLUME_DEBOUNCE_MS: u64 = 80;
use super::*;
use crate::online::upnp::{self, SonosRoom};
use crate::RoomRow;

impl App {
    fn sonos_coordinator(&self) -> Option<(String, std::net::IpAddr)> {
        let r = self.remote_renderer.as_ref().filter(|r| r.is_sonos)?;
        Some((upnp::sonos_uuid(r), r.ip))
    }

    pub(super) fn open_rooms(&mut self) {
        if self.sonos_coordinator().is_none() {
            self.toast(copy::ROOMS_NEED_SONOS);
            return;
        }
        self.ui.set_show_rooms(true);
        self.ui.set_rooms_note(ss(copy::LOOKING_FOR_ROOMS));
        self.refresh_rooms(0);
    }

    /// Read the household's rooms in the background (after `delay_ms`, giving
    /// the players time to regroup).
    fn refresh_rooms(&self, delay_ms: u64) {
        let Some((_, ip)) = self.sonos_coordinator() else { return };
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(delay_ms));
            crate::util::send_or_drop(&tx, Bg::SonosRooms(upnp::sonos_topology(ip).map_err(|e| format!("{e:#}"))));
        });
    }

    pub(super) fn on_sonos_rooms(&mut self, r: Result<Vec<SonosRoom>, String>) {
        let rooms = match r {
            Ok(r) => r,
            Err(e) => {
                self.ui.set_rooms_note(ss(copy::rooms_unreadable(e)));
                return;
            }
        };
        self.rooms = rooms;
        let Some((coord, _)) = self.sonos_coordinator() else { return };
        // Our group's name follows its members ("Living Room + Kitchen").
        let mut members: Vec<&SonosRoom> = self.rooms.iter().filter(|r| r.coordinator == coord).collect();
        members.sort_by_key(|r| (r.uuid != coord, r.name.to_lowercase()));
        if !members.is_empty() {
            let name = members.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(" + ");
            self.remote_name = Some(format!("Sonos: {name}"));
            if let Some(rr) = self.remote_renderer.as_mut() {
                rr.name = name;
            }
            self.push_output_target();
        }
        self.push_rooms_ui();
    }

    fn push_rooms_ui(&self) {
        let Some((coord, _)) = self.sonos_coordinator() else { return };
        let name_of = |uuid: &str| self.rooms.iter().find(|r| r.uuid == uuid).map(|r| r.name.clone()).unwrap_or_default();
        let rows: Vec<RoomRow> = self
            .rooms
            .iter()
            .map(|r| {
                let in_group = r.coordinator == coord;
                RoomRow {
                    name: ss(&r.name),
                    in_group,
                    main: r.uuid == coord,
                    volume: r.volume.map(|v| v as f32 / SONOS_VOLUME_MAX).unwrap_or(0.0),
                    has_volume: r.volume.is_some(),
                    note: ss(if r.uuid == coord {
                        "Leads the group".to_string()
                    } else if in_group {
                        "Playing with this group".to_string()
                    } else if r.coordinator == r.uuid {
                        "On its own".to_string()
                    } else {
                        format!("Grouped with {}", name_of(&r.coordinator))
                    }),
                }
            })
            .collect();
        let n = rows.iter().filter(|r| r.in_group).count();
        let model = Rc::new(VecModel::from(rows));
        self.ui.set_rooms(ModelRc::from(model.clone()));
        *self.rooms_model.borrow_mut() = Some(model);
        self.ui.set_rooms_note(ss(if self.rooms.is_empty() {
            copy::NO_ROOMS_FOUND.to_string()
        } else {
            copy::rooms_note(n, self.rooms.len())
        }));
    }

    pub(super) fn room_toggle(&mut self, i: i32) {
        let Some((coord, _)) = self.sonos_coordinator() else { return };
        let Some(room) = self.rooms.get(i.max(0) as usize).cloned() else { return };
        if room.uuid == coord {
            self.toast(copy::ROOM_LEADS_GROUP);
            return;
        }
        let joining = room.coordinator != coord;
        // Show the change straight away; the refresh confirms it.
        if let Some(r) = self.rooms.get_mut(i as usize) {
            r.coordinator = if joining { coord.clone() } else { r.uuid.clone() };
        }
        self.push_rooms_ui();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = if joining { upnp::sonos_join(&room, &coord) } else { upnp::sonos_leave(&room) };
            if let Err(e) = res {
                crate::util::send_or_drop(&tx, Bg::Toast(copy::room_error(&room.name, e)));
            }
        });
        self.refresh_rooms(ROOMS_SETTLE_MS);
    }

    pub(super) fn room_volume(&mut self, i: i32, v: f32) {
        let Some(room) = self.rooms.get_mut(i.max(0) as usize) else { return };
        let vol = (v.clamp(0.0, 1.0) * SONOS_VOLUME_MAX).round() as u8;
        if room.volume == Some(vol) {
            return;
        }
        room.volume = Some(vol);
        let room = room.clone();
        // Update just this row, so a slider being dragged isn't rebuilt.
        if let Some(m) = self.rooms_model.borrow().as_ref() {
            let i = i.max(0) as usize;
            if let Some(mut row) = m.row_data(i) {
                row.volume = vol as f32 / SONOS_VOLUME_MAX;
                m.set_row_data(i, row);
            }
        }
        // Only the latest position matters while dragging.
        self.room_volume_gen += 1;
        let gen = self.room_volume_gen;
        let latest = self.room_volume_latest.clone();
        latest.store(gen, std::sync::atomic::Ordering::Relaxed);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(VOLUME_DEBOUNCE_MS));
            if latest.load(std::sync::atomic::Ordering::Relaxed) == gen {
                if let Err(e) = upnp::sonos_set_room_volume(&room, vol) {
                    log::warn!("room volume: {e:#}");
                }
            }
        });
        // The group volume is the average of its rooms: pick it up again shortly.
        self.last_volume_poll = Instant::now() - Duration::from_secs(2);
    }
}
