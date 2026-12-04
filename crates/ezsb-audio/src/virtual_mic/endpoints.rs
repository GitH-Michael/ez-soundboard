//! Windows' audio devices ("endpoints"), as the cable's tidy (#63) and the default mic
//! change them: listing them, renaming one, hiding one, making one the default.
//!
//! Renaming and hiding need admin (the elevated step in `cable_setup`). Hiding and the
//! default go through IPolicyConfig, the undocumented interface Windows' own Sound control
//! panel uses (stable since Windows 7); the rest is the documented MMDevice API.
//! What to change is decided by plain code in `cable` and `cable_default`. Here (not in
//! the app) because the cable thread makes the default; the app re-exports it.

// IPolicyConfig keeps the COM method names, as Windows declares them.
#![allow(non_snake_case)]

use std::ffi::c_void;

use super::cable::{Endpoint, TidyStep};
use super::cable_default::{Devices, Role, ROLES};
use widestring::U16CString;
use windows::core::{IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    DEVICE_STATE_DISABLED,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0,
    PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Variant::VT_LPWSTR;

/// The name Windows gives a device's own part ("CABLE Output"); what a rename sets.
const DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 2,
};
/// The full name Windows shows ("CABLE Output (VB-Audio Virtual Cable)").
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
/// CPolicyConfigClient, the class behind [`IPolicyConfig`].
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// The Sound control panel's interface (Windows 7 and later), in its vtable's order. Only
/// the last four methods are called; the others hold their places.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, id: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    fn GetDeviceFormat(&self, id: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, id: PCWSTR, format: *mut c_void, mix: *mut c_void) -> HRESULT;
    fn GetProcessingPeriod(
        &self,
        id: PCWSTR,
        default: i32,
        period: *mut i64,
        least: *mut i64,
    ) -> HRESULT;
    fn SetProcessingPeriod(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    fn GetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn SetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn GetPropertyValue(
        &self,
        id: PCWSTR,
        fx: i32,
        key: *const PROPERTYKEY,
        value: *mut PROPVARIANT,
    ) -> HRESULT;
    fn SetPropertyValue(
        &self,
        id: PCWSTR,
        fx: i32,
        key: *const PROPERTYKEY,
        value: *const PROPVARIANT,
    ) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

/// COM on this thread while it lives (undone only if this init took).
pub(super) struct Com(bool);

impl Com {
    pub(super) fn init() -> Com {
        // SAFETY: plain call; a success (S_OK, S_FALSE) is balanced in Drop. A thread
        // already in another COM mode fails here and keeps working in that mode.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Com(hr.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Windows' audio devices, open for listing and changing. Use on one thread.
pub struct Endpoints {
    devices: IMMDeviceEnumerator,
    policy: IPolicyConfig,
    // Dropped last: the interfaces above are released while COM is still up.
    _com: Com,
}

fn wide(s: &str) -> Result<U16CString, String> {
    U16CString::from_str(s).map_err(|e| e.to_string())
}

impl Endpoints {
    pub fn open() -> Result<Endpoints, String> {
        let com = Com::init();
        // SAFETY: COM is up on this thread; both classes are in-process system classes.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("can't list the audio devices: {e}"))?;
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)
                .map_err(|e| format!("can't reach Windows' sound settings: {e}"))?;
            Ok(Endpoints {
                devices,
                policy,
                _com: com,
            })
        }
    }

    /// Every playback and recording device, active or hidden.
    pub fn list(&self) -> Result<Vec<Endpoint>, String> {
        let mut out = Vec::new();
        for flow in [eRender, eCapture] {
            out.extend(self.list_flow(flow)?);
        }
        Ok(out)
    }

    fn list_flow(&self, flow: EDataFlow) -> Result<Vec<Endpoint>, String> {
        let err = |e: windows::core::Error| format!("can't list the audio devices: {e}");
        // SAFETY: plain COM calls on live interfaces; strings Windows hands out are copied
        // and freed with CoTaskMemFree.
        unsafe {
            let all = self
                .devices
                .EnumAudioEndpoints(
                    flow,
                    DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0),
                )
                .map_err(err)?;
            let mut out = Vec::new();
            for i in 0..all.GetCount().map_err(err)? {
                let device = all.Item(i).map_err(err)?;
                let Ok(name) = read_string(&device, &FRIENDLY_NAME) else {
                    continue;
                };
                let id = device.GetId().map_err(err)?;
                let id_text = id.to_string().map_err(|e| e.to_string());
                CoTaskMemFree(Some(id.0 as *const c_void));
                let hidden = device.GetState().map_err(err)? == DEVICE_STATE_DISABLED;
                out.push(Endpoint {
                    id: id_text?,
                    name,
                    hidden,
                });
            }
            Ok(out)
        }
    }

    /// Gives the device `id` the name `name` (its own part; Windows adds the driver's).
    /// Needs admin.
    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let id_w = wide(id)?;
        let name_w = wide(name)?;
        let value = std::mem::ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_LPWSTR,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        pwszVal: PWSTR(name_w.as_ptr() as *mut u16),
                    },
                }),
            },
        });
        // SAFETY: `value` points into `name_w`, which outlives both calls; Windows copies
        // it and never frees it (the value is never cleared here).
        unsafe {
            let device = self
                .devices
                .GetDevice(PCWSTR(id_w.as_ptr()))
                .map_err(|e| format!("no audio device {id}: {e}"))?;
            let store = device
                .OpenPropertyStore(STGM_READWRITE)
                .and_then(|s| s.SetValue(&DEVICE_DESC, &*value).map(|()| s))
                .and_then(|s| s.Commit());
            if store.is_ok() {
                return Ok(());
            }
            // The control panel's own way, where the property store refuses.
            self.policy
                .SetPropertyValue(PCWSTR(id_w.as_ptr()), 0, &DEVICE_DESC, &*value)
                .ok()
                .map_err(|e| format!("can't rename the audio device: {e}"))
        }
    }

    /// Shows or hides the device `id` (Sound settings' Enable/Disable). Needs admin.
    pub fn set_visible(&self, id: &str, visible: bool) -> Result<(), String> {
        let id_w = wide(id)?;
        // SAFETY: the id string outlives the call.
        unsafe {
            self.policy
                .SetEndpointVisibility(PCWSTR(id_w.as_ptr()), visible as i32)
                .ok()
                .map_err(|e| format!("can't hide the audio device: {e}"))
        }
    }

    /// Makes the device `id` Windows' default for every role (console, multimedia,
    /// communications) of its direction.
    pub fn set_default(&self, id: &str) -> Result<(), String> {
        for role in ROLES {
            self.set_default_for(id, role)?;
        }
        Ok(())
    }

    /// Makes the device `id` Windows' default for `role` of its direction. No admin needed.
    pub fn set_default_for(&self, id: &str, role: Role) -> Result<(), String> {
        let id_w = wide(id)?;
        // SAFETY: the id string outlives the call.
        unsafe {
            self.policy
                .SetDefaultEndpoint(PCWSTR(id_w.as_ptr()), e_role(role))
                .ok()
                .map_err(|e| format!("can't change the default audio device: {e}"))
        }
    }

    /// The id of Windows' default recording device for `role`, if there is one.
    pub fn default_recording(&self, role: Role) -> Option<String> {
        // SAFETY: plain COM calls on a live interface; the id Windows hands out is copied
        // and freed with CoTaskMemFree.
        unsafe {
            let device = self
                .devices
                .GetDefaultAudioEndpoint(eCapture, e_role(role))
                .ok()?;
            let id = device.GetId().ok()?;
            let text = id.to_string().ok();
            CoTaskMemFree(Some(id.0 as *const c_void));
            text
        }
    }

    /// Makes the tidy's changes, all of them even when one fails; the first error, if any.
    pub fn apply(&self, steps: &[TidyStep]) -> Result<(), String> {
        let mut first = Ok(());
        for step in steps {
            let done = match step {
                TidyStep::Rename { id, to } => self.rename(id, to),
                TidyStep::Hide { id } => self.set_visible(id, false),
            };
            if first.is_ok() {
                first = done;
            }
        }
        first
    }
}

fn e_role(role: Role) -> ERole {
    match role {
        Role::Console => eConsole,
        Role::Multimedia => eMultimedia,
        Role::Communications => eCommunications,
    }
}

impl Devices for Endpoints {
    fn default_mic(&self, role: Role) -> Option<String> {
        self.default_recording(role)
    }

    fn set_default_mic(&mut self, id: &str, role: Role) -> bool {
        match self.set_default_for(id, role) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("ez-soundboard: {e}");
                false
            }
        }
    }
}

/// A text property of `device`.
///
/// # Safety
/// COM must be up on this thread.
unsafe fn read_string(device: &IMMDevice, key: &PROPERTYKEY) -> windows::core::Result<String> {
    // SAFETY: (caller) COM is up; the value is cleared and the copied string freed here.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(key)?;
        let text = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let out = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const c_void));
        Ok(out)
    }
}
