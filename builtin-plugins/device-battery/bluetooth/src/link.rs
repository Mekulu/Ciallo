use crate::inventory::{Key, Radio};
use std::time::{Duration, Instant};
use windows::{
    core::{Result, HSTRING},
    Devices::Bluetooth::{
        BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass,
        BluetoothMinorClass,
    },
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};
use windows_future::{AsyncStatus, IAsyncOperation};

const RETRY_DELAY: Duration = Duration::from_secs(5);

pub struct Apartment;

impl Apartment {
    pub fn initialize() -> Result<Self> {
        // SAFETY: This thread owns the WinRT links until they have been closed.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This is the thread that initialized the apartment successfully.
        unsafe { RoUninitialize() };
    }
}

enum Device {
    Classic(BluetoothDevice),
    Le(BluetoothLEDevice),
}

impl Device {
    fn status(&self) -> Result<BluetoothConnectionStatus> {
        match self {
            Self::Classic(device) => device.ConnectionStatus(),
            Self::Le(device) => device.ConnectionStatus(),
        }
    }

    fn details(&self, fallback_name: &str) -> (String, &'static str) {
        let (name, kind) = match self {
            Self::Classic(device) => (device.Name(), classic_kind(device)),
            Self::Le(device) => {
                let kind = device.Appearance().ok().and_then(|appearance| {
                    appearance_kind(appearance.Category().ok()?, appearance.SubCategory().ok()?)
                });
                (device.Name(), kind)
            }
        };
        let name = name.map(|name: HSTRING| name.to_string()).unwrap_or_default();
        let name = if name.is_empty() { fallback_name.to_owned() } else { name };
        let kind = kind.or_else(|| name_kind(&name)).unwrap_or_else(|| match self {
            Self::Classic(device) if device.ClassOfDevice().and_then(|class| class.MajorClass()).ok()
                == Some(BluetoothMajorClass::AudioVideo) => "headphones",
            _ => "battery",
        });
        (name, kind)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = match self {
            Self::Classic(device) => device.Close(),
            Self::Le(device) => device.Close(),
        };
    }
}

fn appearance_kind(category: u16, subcategory: u16) -> Option<&'static str> {
    if category != 15 {
        return None;
    }
    match subcategory {
        1 => Some("keyboard"),
        2 => Some("mouse"),
        3 | 4 => Some("gamepad"),
        _ => None,
    }
}

fn classic_kind(device: &BluetoothDevice) -> Option<&'static str> {
    let class = device.ClassOfDevice().ok()?;
    if class.MajorClass().ok()? != BluetoothMajorClass::Peripheral {
        return None;
    }
    peripheral_kind(class.RawValue().ok()?, class.MinorClass().ok()?)
}

fn peripheral_kind(raw: u32, minor: BluetoothMinorClass) -> Option<&'static str> {
    match (raw >> 6) & 3 {
        1 => Some("keyboard"),
        2 => Some("mouse"),
        _ if matches!(minor, BluetoothMinorClass::PeripheralJoystick | BluetoothMinorClass::PeripheralGamepad)
            => Some("gamepad"),
        _ => None,
    }
}

// Classification follows the existing BatteryTray adaptation. See THIRD_PARTY_NOTICES.txt.
fn name_kind(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    [
        ("mouse", &["mouse", "鼠标"][..]),
        ("gamepad", &["controller", "gamepad", "xbox", "dualsense", "dualshock", "joystick", "手柄"][..]),
        ("keyboard", &["keyboard", "keychron", "键盘"][..]),
        ("earbuds", &["buds", "airpods", "enco"][..]),
        ("headphones", &["headset", "headphone", "barracuda", "kraken", "arctis", "耳机"][..]),
    ]
    .into_iter()
    .find_map(|(kind, needles)| needles.iter().any(|needle| name.contains(needle)).then_some(kind))
}

enum Open {
    Classic(IAsyncOperation<BluetoothDevice>),
    Le(IAsyncOperation<BluetoothLEDevice>),
}

impl Open {
    fn start((address, radio): Key) -> Result<Self> {
        match radio {
            Radio::Classic => BluetoothDevice::FromBluetoothAddressAsync(address).map(Self::Classic),
            Radio::Le => BluetoothLEDevice::FromBluetoothAddressAsync(address).map(Self::Le),
        }
    }

    fn status(&self) -> Result<AsyncStatus> {
        match self {
            Self::Classic(operation) => operation.Status(),
            Self::Le(operation) => operation.Status(),
        }
    }

    fn results(&self) -> Result<Device> {
        match self {
            Self::Classic(operation) => operation.GetResults().map(Device::Classic),
            Self::Le(operation) => operation.GetResults().map(Device::Le),
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let pending = matches!(self.status(), Ok(AsyncStatus::Started));
        match self {
            Self::Classic(operation) => {
                if pending { let _ = operation.Cancel(); }
                let _ = operation.Close();
            }
            Self::Le(operation) => {
                if pending { let _ = operation.Cancel(); }
                let _ = operation.Close();
            }
        }
    }
}

pub struct Link {
    device: Option<Device>,
    pending: Option<Open>,
    retry_at: Instant,
    pub name: String,
    pub kind: &'static str,
}

impl Link {
    pub fn new() -> Self {
        Self {
            device: None,
            pending: None,
            retry_at: Instant::now(),
            name: String::new(),
            kind: "battery",
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn read(&mut self, key: Key, fallback_name: &str, now: Instant) -> Option<bool> {
        if let Some(open) = self.pending.as_ref() {
            match open.status() {
                Ok(AsyncStatus::Started) if now < self.retry_at => return None,
                status => {
                    if matches!(status, Ok(AsyncStatus::Completed)) {
                        self.device = open.results().ok();
                        if let Some(device) = self.device.as_ref() {
                            (self.name, self.kind) = device.details(fallback_name);
                        }
                    }
                    self.pending = None;
                }
            }
        }
        if let Some(device) = self.device.as_ref() {
            match device.status() {
                Ok(BluetoothConnectionStatus::Connected) => return Some(true),
                Ok(BluetoothConnectionStatus::Disconnected) => return Some(false),
                _ => {
                    self.device = None;
                    self.retry_at = now + RETRY_DELAY;
                }
            }
        }
        if now >= self.retry_at {
            self.retry_at = now + RETRY_DELAY;
            self.pending = Open::start(key).ok();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_unknown_names_from_system_device_types() {
        assert_eq!(appearance_kind(15, 2), Some("mouse"));
        assert_eq!(appearance_kind(15, 4), Some("gamepad"));
        assert_eq!(peripheral_kind(64, BluetoothMinorClass::Uncategorized), Some("keyboard"));
        assert_eq!(peripheral_kind(0, BluetoothMinorClass::PeripheralJoystick), Some("gamepad"));
        assert_eq!(name_kind("Unlisted Peripheral"), None);
    }
}
