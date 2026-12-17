use std::collections::BTreeMap;
use windows::{
    core::{Result, GUID, PCWSTR},
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Foundation::{DEVPROPKEY, ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_FOUND, ERROR_NO_MORE_ITEMS},
    },
};

const BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Radio {
    Classic,
    Le,
}

pub type Key = (u64, Radio);
pub type Inventory = BTreeMap<Key, Record>;

#[derive(Default)]
pub struct Record {
    pub root: bool,
    pub name: String,
    pub battery: Option<u8>,
}

struct DeviceList(HDEVINFO);

impl Drop for DeviceList {
    fn drop(&mut self) {
        // SAFETY: The list was opened by SetupDiGetClassDevsW and is owned here.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

// Discovery and address parsing are adapted from BatteryTray. See THIRD_PARTY_NOTICES.txt.
fn bluetooth_node(instance_id: &str) -> Option<(Key, bool)> {
    let instance_id = instance_id.to_ascii_uppercase();
    let (enumerator, node) = instance_id.split_once('\\')?;
    let radio = match enumerator {
        "BTHENUM" => Radio::Classic,
        "BTHLE" | "BTHLEDEVICE" => Radio::Le,
        _ => return None,
    };
    let address = node.rsplit(|c: char| !c.is_ascii_hexdigit()).find(|part| part.len() == 12)?;
    let root = enumerator != "BTHLEDEVICE" && node.starts_with("DEV_");
    Some(((u64::from_str_radix(address, 16).ok()?, radio), root))
}

impl DeviceList {
    fn property(
        &self,
        node: &SP_DEVINFO_DATA,
        key: &DEVPROPKEY,
        mut bytes: Vec<u8>,
    ) -> Result<Option<(DEVPROPTYPE, Vec<u8>)>> {
        let mut kind = DEVPROPTYPE::default();
        let mut size = 0;
        // SAFETY: The node belongs to this open list and the buffers remain valid for each call.
        let mut read = |bytes: &mut [u8]| unsafe {
            SetupDiGetDevicePropertyW(self.0, node, key, &mut kind, Some(bytes), Some(&mut size), 0)
        };
        match read(&mut bytes) {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
            Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                // Query again so the size is available before borrowing the output fields again.
                let needed = size as usize;
                bytes.resize(needed, 0);
                unsafe {
                    SetupDiGetDevicePropertyW(self.0, node, key, &mut kind, Some(&mut bytes), Some(&mut size), 0)?;
                }
            }
            Err(error) => return Err(error),
        }
        bytes.truncate(size as usize);
        Ok(Some((kind, bytes)))
    }

    fn name(&self, node: &SP_DEVINFO_DATA) -> String {
        [DEVPKEY_Device_FriendlyName, DEVPKEY_Device_DeviceDesc]
            .iter()
            .filter_map(|key| self.property(node, key, vec![0; 256]).ok().flatten())
            .filter(|(kind, _)| *kind == DEVPROP_TYPE_STRING)
            .map(|(_, bytes)| {
                let text: Vec<_> = bytes.chunks_exact(2)
                    .map(|part| u16::from_le_bytes([part[0], part[1]]))
                    .take_while(|unit| *unit != 0)
                    .collect();
                String::from_utf16_lossy(&text)
            })
            .find(|name| !name.is_empty())
            .unwrap_or_default()
    }
}

fn battery_value(kind: DEVPROPTYPE, bytes: &[u8]) -> Option<u8> {
    // The same byte representation gives the same result for valid positive
    // signed and unsigned values. All negative values are outside 0..=100.
    let value = match (kind, bytes) {
        (DEVPROP_TYPE_BYTE | DEVPROP_TYPE_SBYTE, [value]) => u64::from(*value),
        (DEVPROP_TYPE_UINT16 | DEVPROP_TYPE_INT16, [a, b]) => u64::from(u16::from_le_bytes([*a, *b])),
        (DEVPROP_TYPE_UINT32 | DEVPROP_TYPE_INT32, [a, b, c, d]) => {
            u64::from(u32::from_le_bytes([*a, *b, *c, *d]))
        }
        (DEVPROP_TYPE_UINT64 | DEVPROP_TYPE_INT64, [a, b, c, d, e, f, g, h]) => {
            u64::from_le_bytes([*a, *b, *c, *d, *e, *f, *g, *h])
        }
        _ => return None,
    };
    (value <= 100).then_some(value as u8)
}

pub fn scan() -> Result<Inventory> {
    // SAFETY: There is no class, enumerator or parent filter. A successful list is
    // released by DeviceList when the scan finishes or any step fails.
    let list = DeviceList(unsafe {
        SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES | DIGCF_PRESENT)?
    });
    let mut inventory = Inventory::new();
    let mut index = 0;
    loop {
        let mut node = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: node has the required size and the list is open.
        match unsafe { SetupDiEnumDeviceInfo(list.0, index, &mut node) } {
            Ok(()) => index += 1,
            Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => return Ok(inventory),
            Err(error) => return Err(error),
        }

        // MAX_DEVICE_ID_LEN includes the terminator. A failed instance-ID read
        // leaves the inventory incomplete, even if previous nodes succeeded.
        let mut id = [0; 200];
        let mut length = 0;
        // SAFETY: node was returned by this list and id is a writable UTF-16 buffer.
        unsafe { SetupDiGetDeviceInstanceIdW(list.0, &node, Some(&mut id), Some(&mut length))? };
        let id = String::from_utf16_lossy(&id[..length.saturating_sub(1) as usize]);
        let Some((key, root)) = bluetooth_node(&id) else { continue };
        let record = inventory.entry(key).or_default();
        if root || record.name.is_empty() {
            let name = list.name(&node);
            if !name.is_empty() {
                record.name = name;
            }
        }
        record.root |= root;
        record.battery = record.battery.or(list.property(&node, &BATTERY, vec![0; 8])?
            .and_then(|(kind, bytes)| battery_value(kind, &bytes)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classic_root_service_and_le_nodes() {
        let address = 0x112233445566;
        let classic = (address, Radio::Classic);
        let le = (address, Radio::Le);
        assert_eq!(bluetooth_node(r"BTHENUM\DEV_112233445566\7&0&112233445566"), Some((classic, true)));
        assert_eq!(bluetooth_node(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}\7&0&112233445566_C00000000"), Some((classic, false)));
        assert_eq!(bluetooth_node(r"bthle\dev_112233445566\7&0&112233445566"), Some((le, true)));
        assert_eq!(bluetooth_node(r"BTHLEDEVICE\{0000180F-0000-1000-8000-00805F9B34FB}\7&0&112233445566"), Some((le, false)));
        assert_eq!(bluetooth_node(r"USB\DEV_112233445566\7&0&112233445566"), None);
    }

    #[test]
    fn treats_zero_as_real_and_rejects_invalid_percentages() {
        assert_eq!(battery_value(DEVPROP_TYPE_BYTE, &[0]), Some(0));
        assert_eq!(battery_value(DEVPROP_TYPE_UINT32, &[100, 0, 0, 0]), Some(100));
        assert_eq!(battery_value(DEVPROP_TYPE_SBYTE, &[255]), None);
        assert_eq!(battery_value(DEVPROP_TYPE_BYTE, &[101]), None);
        assert_eq!(battery_value(DEVPROP_TYPE_STRING, &[9]), None);
    }
}
