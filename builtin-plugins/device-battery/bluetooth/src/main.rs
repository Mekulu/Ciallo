mod inventory;
mod link;

use inventory::{Inventory, Key, Record};
use link::{Apartment, Link};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    sync::mpsc::{self, RecvTimeoutError, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const SCAN_INTERVAL: Duration = Duration::from_secs(5);
const INITIAL_LINK_WAIT: Duration = Duration::from_secs(3);

struct Entry {
    record: Record,
    link: Option<Link>,
    kind: &'static str,
}

#[derive(Default)]
struct Devices {
    entries: BTreeMap<Key, Entry>,
    names: BTreeMap<u64, String>,
    inventory_error: Option<String>,
}

struct Reading<'a> {
    name: &'a str,
    kind: &'static str,
    connected: Option<bool>,
    battery: Option<u8>,
}

impl Reading<'_> {
    fn preference(&self) -> (u8, bool) {
        // A still-unresolved transport can be online. Prefer it to a confirmed
        // offline transport until both have reported.
        let connection = match self.connected {
            Some(true) => 2,
            None => 1,
            Some(false) => 0,
        };
        (connection, self.battery.is_some())
    }
}

impl Devices {
    fn apply(&mut self, result: Result<Inventory, String>) {
        let inventory = match result {
            Ok(inventory) => inventory,
            Err(error) => {
                self.inventory_error = Some(error);
                return;
            }
        };
        self.inventory_error = None;
        for (key, entry) in &mut self.entries {
            if !inventory.contains_key(key) {
                entry.link = None;
                entry.record.battery = None;
            }
        }
        for (key, mut record) in inventory {
            // Roots are useful even if Windows exposes no battery property.
            // Retain known profile-only devices if just their property goes missing.
            if !record.root && record.battery.is_none() && !self.entries.contains_key(&key) {
                continue;
            }
            let entry = self.entries.entry(key).or_insert_with(|| Entry {
                record: Record::default(),
                link: None,
                kind: "battery",
            });
            if record.name.is_empty() {
                record.name = std::mem::take(&mut entry.record.name);
            }
            entry.record = record;
            entry.link.get_or_insert_with(Link::new);
        }
    }

    fn warm_up(&mut self) {
        let deadline = Instant::now() + INITIAL_LINK_WAIT;
        loop {
            let now = Instant::now();
            let mut pending = false;
            for (key, entry) in &mut self.entries {
                if let Some(link) = entry.link.as_mut() {
                    link.read(*key, &entry.record.name, now);
                    pending |= link.pending();
                }
            }
            if !pending || now >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn snapshot(&mut self) -> Value {
        let now = Instant::now();
        let mut readings = BTreeMap::new();
        for (key, entry) in &mut self.entries {
            let (connected, name) = match entry.link.as_mut() {
                Some(link) => {
                    let connected = link.read(*key, &entry.record.name, now);
                    let name = if link.name.is_empty() { &entry.record.name } else { &link.name };
                    if !link.name.is_empty() || link.kind != "battery" {
                        entry.kind = link.kind;
                    }
                    (connected, name.as_str())
                }
                None => (Some(false), entry.record.name.as_str()),
            };
            let battery = entry.record.battery.filter(|_| connected == Some(true));
            let reading = Reading { name, kind: entry.kind, connected, battery };
            let best = readings.entry(key.0).or_insert(None);
            if best.as_ref().is_none_or(|current: &Reading| reading.preference() > current.preference()) {
                *best = Some(reading);
            }
        }
        let devices: Vec<_> = readings.into_iter().filter_map(|(address, best)| {
            let best = best?;
            // Python associates Bluetooth readings by name. Keep one name
            // per address even as Classic and LE take turns being active.
            let name = self.names.entry(address).or_default();
            if name.is_empty() {
                *name = best.name.to_owned();
            }
            if name.is_empty() {
                return None;
            }
            Some(json!({
                "name": name.as_str(),
                "kind": best.kind,
                "connected": best.connected,
                "battery": best.battery,
                "source": "windows-bluetooth",
                "transport": "蓝牙"
            }))
        }).collect();
        match &self.inventory_error {
            Some(error) => json!({ "devices": devices, "errors": [error] }),
            None => json!({ "devices": devices }),
        }
    }
}

fn send(output: &mut impl Write, snapshot: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *output, snapshot)?;
    output.write_all(b"\n")?;
    output.flush()
}

fn run(watch: bool) -> io::Result<()> {
    let mut output = io::BufWriter::new(io::stdout().lock());
    let _apartment = match Apartment::initialize() {
        Ok(apartment) => apartment,
        Err(error) => return send(&mut output, &json!({
            "devices": [],
            "errors": [format!("Bluetooth WinRT: {error}")]
        })),
    };
    // PnP may block on drivers. Keep it off the thread that reports status
    // for already-discovered devices. Only complete scans cross this channel.
    let (scanned, scans) = mpsc::sync_channel(1);
    thread::Builder::new().name("bluetooth-pnp".into()).spawn(move || {
        loop {
            let result = inventory::scan().map_err(|error| format!("Bluetooth PnP: {error}"));
            if scanned.send(result).is_err() || !watch {
                break;
            }
            thread::sleep(SCAN_INTERVAL);
        }
    })?;
    let mut devices = Devices::default();
    let initial = scans.recv_timeout(SCAN_INTERVAL).unwrap_or_else(|error| Err(match error {
        RecvTimeoutError::Timeout => "Bluetooth PnP: initial scan timed out".into(),
        RecvTimeoutError::Disconnected => "Bluetooth PnP: scanner stopped".into(),
    }));
    devices.apply(initial);
    devices.warm_up();
    send(&mut output, &devices.snapshot())?;

    if watch {
        let mut input = io::stdin().lock();
        let mut request = String::new();
        let mut last_scan = Instant::now();
        while input.read_line(&mut request)? != 0 {
            match scans.try_recv() {
                Ok(result) => {
                    last_scan = Instant::now();
                    devices.apply(result);
                }
                Err(TryRecvError::Empty)
                    if last_scan.elapsed() >= SCAN_INTERVAL * 2 && devices.inventory_error.is_none() =>
                {
                    devices.apply(Err("Bluetooth PnP: inventory refresh timed out".into()));
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    devices.apply(Err("Bluetooth PnP: scanner stopped".into()));
                }
            }
            send(&mut output, &devices.snapshot())?;
            request.clear();
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let watch = std::env::args_os().skip(1).any(|arg| arg == "--watch");
    run(watch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::Radio;

    const MOUSE: Key = (1, Radio::Le);

    fn mouse(battery: Option<u8>) -> Inventory {
        [(MOUSE, Record { root: true, name: "Test mouse".into(), battery })].into()
    }

    #[test]
    fn failed_inventory_cannot_explicitly_disconnect_a_known_device() {
        let mut devices = Devices::default();
        devices.apply(Err("initial inventory failed".into()));
        assert_eq!(
            devices.snapshot(),
            json!({ "devices": [], "errors": ["initial inventory failed"] })
        );
        devices.apply(Ok(mouse(Some(50))));
        devices.apply(Err("incomplete inventory".into()));
        assert!(devices.entries[&MOUSE].link.is_some());
        assert_eq!(devices.inventory_error.as_deref(), Some("incomplete inventory"));
        devices.apply(Ok(Inventory::new()));
        let snapshot = devices.snapshot();
        assert_eq!(snapshot["devices"][0]["connected"], false);
        assert_eq!(snapshot["devices"][0]["battery"], Value::Null);
        assert!(snapshot.get("errors").is_none());
        devices.apply(Ok(mouse(Some(49))));
        assert!(devices.entries[&MOUSE].link.is_some());
    }

    #[test]
    fn disappearing_battery_property_does_not_remove_a_known_profile() {
        let mut devices = Devices::default();
        devices.apply(Ok(mouse(Some(0))));
        devices.apply(Ok([(MOUSE, Record::default())].into()));
        assert!(devices.entries[&MOUSE].link.is_some());
        assert_eq!(devices.entries[&MOUSE].record.battery, None);
    }

    #[test]
    fn dual_mode_prefers_connected_then_unresolved_then_disconnected() {
        let reading = |connected, battery| Reading {
            name: "Dual mode", kind: "headphones", connected, battery,
        };
        assert!(reading(Some(true), Some(0)).preference() > reading(Some(true), None).preference());
        assert!(reading(Some(true), None).preference() > reading(None, None).preference());
        assert!(reading(None, None).preference() > reading(Some(false), None).preference());
    }
}
