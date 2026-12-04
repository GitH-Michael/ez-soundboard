//! Windows: telling the cable thread when an audio device is added, removed or changes
//! state, so a VB-CABLE listed after the start-up wait (a slow driver after an install, the
//! cable or its recording end enabled in Sound settings), or one that goes and comes back,
//! is followed while the app runs. Windows calls back on a thread of its own
//! (IMMNotificationClient); nothing runs while no device changes.

// The callback keeps the COM method names, as Windows declares them.
#![allow(non_snake_case)]

use windows::core::{implement, Result, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

use super::endpoints::Com;

/// Calls `changed` on Windows' thread for each added or removed device or changed state.
#[implement(IMMNotificationClient)]
struct Notify {
    changed: Box<dyn Fn() + Send + Sync>,
}

impl IMMNotificationClient_Impl for Notify_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        (self.changed)();
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        (self.changed)();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        (self.changed)();
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// The registered callback; dropping it unregisters it. Use on the thread that made it.
pub(super) struct DeviceWatch {
    devices: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    // Dropped last: the interfaces above are released while COM is still up.
    _com: Com,
}

impl DeviceWatch {
    /// Starts watching; `changed` must be quick (it runs on Windows' audio thread).
    pub(super) fn start(
        changed: impl Fn() + Send + Sync + 'static,
    ) -> std::result::Result<DeviceWatch, String> {
        let com = Com::init();
        let client: IMMNotificationClient = Notify {
            changed: Box::new(changed),
        }
        .into();
        // SAFETY: COM is up on this thread; MMDeviceEnumerator is an in-process system
        // class, and the client lives in the watch until it is unregistered.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("can't watch the audio devices: {e}"))?;
            devices
                .RegisterEndpointNotificationCallback(&client)
                .map_err(|e| format!("can't watch the audio devices: {e}"))?;
            Ok(DeviceWatch {
                devices,
                client,
                _com: com,
            })
        }
    }
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        // SAFETY: the client was registered on this enumerator in `start`.
        if let Err(e) = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.client)
        } {
            eprintln!("ez-soundboard: can't stop watching the audio devices: {e}");
        }
    }
}
