//! Single-dispatch Windows 11 Shell virtual desktop creation and read-only queries.
//!
//! Uses the read-only verified Windows 11 Build 26100-26300 `IVirtualDesktopManagerInternal`
//! COM IID (`53F5CA0B-158F-4124-900C-057158060B27`). Never calls `SwitchDesktop`, never falls
//! back to `Win+Ctrl+D` / `SendInput`, never retries a mutating `CreateDesktop` dispatch, and
//! fails closed on unsupported OS builds, unverified COM ABIs, unknown counts, or >=5 desktops.

use super::{
    DesktopCreateGate, DesktopInventory, Failure, MAX_VIRTUAL_DESKTOPS, refused, window_handle,
};
use serde::Serialize;
use std::{collections::HashSet, ffi::c_void, ptr};
use windows_sys::Win32::Foundation::HWND;

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const CLSCTX_LOCAL_SERVER: u32 = 0x4;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
const MAX_ENUMERATED_DESKTOPS: u32 = 256;

/// Verified Windows 11 24H2/25H2/26H2 OS build range for IID `53F5CA0B-158F-4124-900C-057158060B27`.
const MIN_VERIFIED_WIN11_BUILD: u32 = 26100;
const MAX_VERIFIED_WIN11_BUILD: u32 = 26300;

static CREATE_GATE: DesktopCreateGate = DesktopCreateGate::new();

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const ZERO: Self = Self {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };

    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    pub fn to_lowercase_hyphenated(&self) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            self.data1,
            self.data2,
            self.data3,
            self.data4[0],
            self.data4[1],
            self.data4[2],
            self.data4[3],
            self.data4[4],
            self.data4[5],
            self.data4[6],
            self.data4[7],
        )
    }
}

const CLSID_IMMERSIVE_SHELL: Guid = Guid::new(
    0xC2F0_3A33,
    0x21F5,
    0x47FA,
    [0xB4, 0xBB, 0x15, 0x63, 0x62, 0xA2, 0xF2, 0x39],
);
const IID_ISERVICE_PROVIDER: Guid = Guid::new(
    0x6D51_40C1,
    0x7436,
    0x11CE,
    [0x80, 0x34, 0x00, 0xAA, 0x00, 0x60, 0x09, 0xFA],
);
const CLSID_VIRTUAL_DESKTOP_MANAGER_INTERNAL: Guid = Guid::new(
    0xC5E0_CDCA,
    0x7B6E,
    0x41B2,
    [0x9F, 0xC4, 0xD9, 0x39, 0x75, 0xCC, 0x46, 0x7B],
);
const IID_IVIRTUAL_DESKTOP_MANAGER_INTERNAL: Guid = Guid::new(
    0x53F5_CA0B,
    0x158F,
    0x4124,
    [0x90, 0x0C, 0x05, 0x71, 0x58, 0x06, 0x0B, 0x27],
);
const IID_IVIRTUAL_DESKTOP: Guid = Guid::new(
    0x3F07_F4BE,
    0xB107,
    0x441A,
    [0xAF, 0x0F, 0x39, 0xD8, 0x25, 0x29, 0x07, 0x2C],
);
const CLSID_VIRTUAL_DESKTOP_MANAGER: Guid = Guid::new(
    0xAA50_9086,
    0x5CA9,
    0x4C25,
    [0x8F, 0x95, 0x58, 0x9D, 0x3C, 0x07, 0xB4, 0x8A],
);
const IID_IVIRTUAL_DESKTOP_MANAGER: Guid = Guid::new(
    0xA5CD_92FF,
    0x29BE,
    0x454C,
    [0x8D, 0x04, 0xD8, 0x28, 0x79, 0xFB, 0x3F, 0x1B],
);

#[allow(dead_code)]
#[repr(C)]
struct RtlOsVersionInfoW {
    os_version_info_size: u32,
    major_version: u32,
    minor_version: u32,
    build_number: u32,
    platform_id: u32,
    csd_version: [u16; 128],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(version_info: *mut RtlOsVersionInfoW) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        outer: *mut c_void,
        clsctx: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

#[allow(dead_code)]
#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IServiceProviderVtbl {
    base: IUnknownVtbl,
    query_service:
        unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IObjectArrayVtbl {
    base: IUnknownVtbl,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32,
}

#[allow(dead_code)]
#[repr(C)]
struct IVirtualDesktopVtbl {
    base: IUnknownVtbl,
    is_view_visible: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> i32,
    get_id: unsafe extern "system" fn(*mut c_void, *mut Guid) -> i32,
}

#[allow(dead_code)]
#[repr(C)]
struct IVirtualDesktopManagerInternalVtbl {
    base: IUnknownVtbl,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    move_view_to_desktop: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
    can_move_view_between_desktops:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> i32,
    get_current_desktop: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    get_desktops: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    get_adjacent_desktop:
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut *mut c_void) -> i32,
    switch_desktop: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    switch_desktop_and_move_foreground_view:
        unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    create_desktop: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
}

#[allow(dead_code)]
#[repr(C)]
struct IVirtualDesktopManagerVtbl {
    base: IUnknownVtbl,
    is_window_on_current_virtual_desktop:
        unsafe extern "system" fn(*mut c_void, HWND, *mut i32) -> i32,
    get_window_desktop_id: unsafe extern "system" fn(*mut c_void, HWND, *mut Guid) -> i32,
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Result<Self, Failure> {
        let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        match hr {
            S_OK | S_FALSE => Ok(Self {
                should_uninit: true,
            }),
            RPC_E_CHANGED_MODE => Ok(Self {
                should_uninit: false,
            }),
            _ => Err(refused(
                "COM_INIT_FAILED",
                "Windows COM initialization failed.",
            )),
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

struct ComPtr(*mut c_void);

impl ComPtr {
    fn from_raw(ptr: *mut c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }

    unsafe fn vtbl<T>(&self) -> &T {
        unsafe { &*(*(self.0 as *const *const T)) }
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        unsafe {
            let vtbl = self.vtbl::<IUnknownVtbl>();
            (vtbl.release)(self.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreatedVirtualDesktop {
    pub desktop_id: String,
    pub active_desktop_id: String,
    pub active_desktop_unchanged: bool,
    pub desktop_count: u32,
    pub desktop_limit: u32,
    pub desktop_ids: Vec<String>,
    pub external_race_detected: bool,
    pub delivery: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VirtualDesktopSnapshot {
    inventory: DesktopInventory,
    active_id: Guid,
    desktop_ids: Vec<Guid>,
}

pub fn is_supported_virtual_desktop_build(major: u32, build: u32) -> bool {
    major == 10 && (MIN_VERIFIED_WIN11_BUILD..=MAX_VERIFIED_WIN11_BUILD).contains(&build)
}

fn verified_os_build() -> Result<u32, Failure> {
    let mut info = RtlOsVersionInfoW {
        os_version_info_size: size_of::<RtlOsVersionInfoW>() as u32,
        major_version: 0,
        minor_version: 0,
        build_number: 0,
        platform_id: 0,
        csd_version: [0; 128],
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    if status != 0 || !is_supported_virtual_desktop_build(info.major_version, info.build_number) {
        return Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Shell virtual desktop creation is only verified on Windows 11 builds 26100-26300.",
        ));
    }
    Ok(info.build_number)
}

fn validate_inventory_snapshot(
    reported_count: u32,
    active_id: Guid,
    desktop_ids: Vec<Guid>,
) -> Result<VirtualDesktopSnapshot, Failure> {
    let unverified = || {
        refused(
            "COM_ABI_UNVERIFIED",
            "Windows Shell virtual desktop inventory failed consistency verification.",
        )
    };
    if reported_count == 0
        || reported_count > MAX_ENUMERATED_DESKTOPS
        || desktop_ids.len() != reported_count as usize
        || active_id.is_zero()
    {
        return Err(unverified());
    }
    let mut seen = HashSet::with_capacity(desktop_ids.len());
    for id in &desktop_ids {
        if id.is_zero() || !seen.insert(*id) {
            return Err(unverified());
        }
    }
    if !seen.contains(&active_id) {
        return Err(unverified());
    }
    Ok(VirtualDesktopSnapshot {
        inventory: DesktopInventory {
            count: Some(reported_count),
            active_desktop_known: true,
        },
        active_id,
        desktop_ids,
    })
}

fn reconcile_create_outcome(
    before: &VirtualDesktopSnapshot,
    new_id: Guid,
    after: &VirtualDesktopSnapshot,
) -> CreatedVirtualDesktop {
    let present = after.desktop_ids.contains(&new_id);
    let active_desktop_unchanged = after.active_id == before.active_id;
    let desktop_count = after.desktop_ids.len() as u32;
    let external_race_detected = desktop_count > MAX_VIRTUAL_DESKTOPS
        || after.desktop_ids.len() > before.desktop_ids.len() + 1;
    let delivery = if present && active_desktop_unchanged && !external_race_detected {
        "verified"
    } else {
        "delivered_unverified"
    };
    CreatedVirtualDesktop {
        desktop_id: new_id.to_lowercase_hyphenated(),
        active_desktop_id: after.active_id.to_lowercase_hyphenated(),
        active_desktop_unchanged,
        desktop_count,
        desktop_limit: MAX_VIRTUAL_DESKTOPS,
        desktop_ids: after
            .desktop_ids
            .iter()
            .map(Guid::to_lowercase_hyphenated)
            .collect(),
        external_race_detected,
        delivery,
    }
}

fn acquire_manager_internal() -> Result<ComPtr, Failure> {
    let unavailable = || {
        refused(
            "COM_ABI_UNVERIFIED",
            "Verified Windows Shell IVirtualDesktopManagerInternal COM interface is unavailable.",
        )
    };
    let mut sp_raw = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_IMMERSIVE_SHELL,
            ptr::null_mut(),
            CLSCTX_LOCAL_SERVER,
            &IID_ISERVICE_PROVIDER,
            &mut sp_raw,
        )
    };
    if hr < 0 {
        return Err(unavailable());
    }
    let sp = ComPtr::from_raw(sp_raw).ok_or_else(unavailable)?;
    let mut mgr_raw = ptr::null_mut();
    let hr = unsafe {
        let vtbl = sp.vtbl::<IServiceProviderVtbl>();
        (vtbl.query_service)(
            sp.0,
            &CLSID_VIRTUAL_DESKTOP_MANAGER_INTERNAL,
            &IID_IVIRTUAL_DESKTOP_MANAGER_INTERNAL,
            &mut mgr_raw,
        )
    };
    if hr < 0 {
        return Err(unavailable());
    }
    ComPtr::from_raw(mgr_raw).ok_or_else(unavailable)
}

fn read_desktop_id(desktop: &ComPtr) -> Result<Guid, Failure> {
    let mut id = Guid::ZERO;
    let hr = unsafe {
        let vtbl = desktop.vtbl::<IVirtualDesktopVtbl>();
        (vtbl.get_id)(desktop.0, &mut id)
    };
    if hr < 0 || id.is_zero() {
        return Err(refused(
            "COM_ABI_UNVERIFIED",
            "Failed to read a valid Windows Shell virtual desktop GUID.",
        ));
    }
    Ok(id)
}

fn read_inventory(mgr: &ComPtr) -> Result<VirtualDesktopSnapshot, Failure> {
    let unverified = || {
        refused(
            "COM_ABI_UNVERIFIED",
            "Failed to enumerate Windows Shell virtual desktops.",
        )
    };
    let mut count = 0u32;
    let hr = unsafe {
        let vtbl = mgr.vtbl::<IVirtualDesktopManagerInternalVtbl>();
        (vtbl.get_count)(mgr.0, &mut count)
    };
    if hr < 0 || count == 0 || count > MAX_ENUMERATED_DESKTOPS {
        return Err(unverified());
    }
    let mut cur_raw = ptr::null_mut();
    let hr = unsafe {
        let vtbl = mgr.vtbl::<IVirtualDesktopManagerInternalVtbl>();
        (vtbl.get_current_desktop)(mgr.0, &mut cur_raw)
    };
    if hr < 0 {
        return Err(unverified());
    }
    let cur = ComPtr::from_raw(cur_raw).ok_or_else(unverified)?;
    let active_id = read_desktop_id(&cur)?;

    let mut arr_raw = ptr::null_mut();
    let hr = unsafe {
        let vtbl = mgr.vtbl::<IVirtualDesktopManagerInternalVtbl>();
        (vtbl.get_desktops)(mgr.0, &mut arr_raw)
    };
    if hr < 0 {
        return Err(unverified());
    }
    let arr = ComPtr::from_raw(arr_raw).ok_or_else(unverified)?;
    let mut arr_count = 0u32;
    let hr = unsafe {
        let vtbl = arr.vtbl::<IObjectArrayVtbl>();
        (vtbl.get_count)(arr.0, &mut arr_count)
    };
    if hr < 0 || arr_count != count {
        return Err(unverified());
    }
    let mut desktop_ids = Vec::with_capacity(arr_count as usize);
    for idx in 0..arr_count {
        let mut vd_raw = ptr::null_mut();
        let hr = unsafe {
            let vtbl = arr.vtbl::<IObjectArrayVtbl>();
            (vtbl.get_at)(arr.0, idx, &IID_IVIRTUAL_DESKTOP, &mut vd_raw)
        };
        if hr < 0 {
            return Err(unverified());
        }
        let vd = ComPtr::from_raw(vd_raw).ok_or_else(unverified)?;
        desktop_ids.push(read_desktop_id(&vd)?);
    }
    validate_inventory_snapshot(count, active_id, desktop_ids)
}

/// Create one Windows Shell virtual desktop without switching the active desktop.
///
/// Callers must hold the cross-process `Local\ReverieDesktopOperations.v1` mutex (`occupy`)
/// before invoking this function. This function additionally enforces the process-local
/// `DesktopCreateGate`, re-enumerates all session virtual desktops, and enforces the hard
/// 5-desktop cap before issuing a single non-retried COM `CreateDesktop` call.
pub fn create_virtual_desktop() -> Result<CreatedVirtualDesktop, Failure> {
    let _build = verified_os_build()?;
    let _com = ComGuard::init()?;
    let mgr = acquire_manager_internal()?;
    let before = read_inventory(&mgr)?;
    if !before.inventory.may_create() {
        return Err(refused(
            "DESKTOP_LIMIT_REACHED",
            "Maximum of 5 virtual desktops already reached in this session.",
        ));
    }
    let _permit = CREATE_GATE.try_acquire(before.inventory).ok_or_else(|| {
        refused(
            "DESKTOP_BUSY",
            "Another virtual desktop creation is already in progress.",
        )
    })?;

    // Single-dispatch mutation only: never retried, never calls SwitchDesktop, never uses SendInput.
    let mut new_raw = ptr::null_mut();
    let hr = unsafe {
        let vtbl = mgr.vtbl::<IVirtualDesktopManagerInternalVtbl>();
        (vtbl.create_desktop)(mgr.0, &mut new_raw)
    };
    if hr < 0 {
        return Err(Failure {
            code: "DESKTOP_CREATE_FAILED",
            message: "Windows Shell virtual desktop creation failed after dispatch. Observe before retrying.",
            uncertain: true,
        });
    }
    let new_desktop = ComPtr::from_raw(new_raw).ok_or(Failure {
        code: "DESKTOP_CREATE_UNVERIFIED",
        message: "Windows Shell returned a null virtual desktop after dispatch. Observe before retrying.",
        uncertain: true,
    })?;
    let new_id = read_desktop_id(&new_desktop).map_err(|_| Failure {
        code: "DESKTOP_CREATE_UNVERIFIED",
        message: "Created virtual desktop GUID could not be read after dispatch. Observe before retrying.",
        uncertain: true,
    })?;
    let after = read_inventory(&mgr).map_err(|_| Failure {
        code: "DESKTOP_CREATE_UNVERIFIED",
        message: "Virtual desktop creation was dispatched, but post-create inventory verification failed. Observe before retrying.",
        uncertain: true,
    })?;
    Ok(reconcile_create_outcome(&before, new_id, &after))
}

/// Read-only public `IVirtualDesktopManager::IsWindowOnCurrentVirtualDesktop` query.
///
/// Returns `Some(true)` if the window is on the active desktop, `Some(false)` if it is on an
/// inactive virtual desktop, or `None` if the handle is invalid or COM query fails.
pub fn is_window_on_current_desktop(id: &str) -> Option<bool> {
    let hwnd = window_handle(id)? as HWND;
    let _com = ComGuard::init().ok()?;
    let mut raw = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_VIRTUAL_DESKTOP_MANAGER,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
            &IID_IVIRTUAL_DESKTOP_MANAGER,
            &mut raw,
        )
    };
    if hr < 0 {
        return None;
    }
    let manager = ComPtr::from_raw(raw)?;
    let mut on_current: i32 = 0;
    let hr = unsafe {
        let vtbl = manager.vtbl::<IVirtualDesktopManagerVtbl>();
        (vtbl.is_window_on_current_virtual_desktop)(manager.0, hwnd, &mut on_current)
    };
    (hr >= 0).then_some(on_current != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_guid(seed: u32) -> Guid {
        Guid::new(
            0x1000_0000 + seed,
            0x1234,
            0x5678,
            [0x9A, 0xBC, 0xDE, 0xF0, 0x11, 0x22, 0x33, seed as u8],
        )
    }

    #[test]
    fn guid_formats_as_lowercase_hyphenated_uuid() {
        let guid = IID_IVIRTUAL_DESKTOP_MANAGER_INTERNAL;
        assert_eq!(
            guid.to_lowercase_hyphenated(),
            "53f5ca0b-158f-4124-900c-057158060b27"
        );
        assert!(Guid::ZERO.is_zero());
        assert!(!guid.is_zero());
    }

    #[test]
    fn os_build_gate_accepts_only_verified_win11_builds() {
        assert!(!is_supported_virtual_desktop_build(10, 22631));
        assert!(!is_supported_virtual_desktop_build(10, 26099));
        assert!(is_supported_virtual_desktop_build(10, 26100));
        assert!(is_supported_virtual_desktop_build(10, 26200));
        assert!(is_supported_virtual_desktop_build(10, 26300));
        assert!(!is_supported_virtual_desktop_build(10, 26301));
        assert!(!is_supported_virtual_desktop_build(11, 26300));
    }

    #[test]
    fn inventory_validation_fails_closed_on_inconsistent_or_corrupt_snapshots() {
        let g1 = sample_guid(1);
        let g2 = sample_guid(2);
        assert!(validate_inventory_snapshot(0, g1, vec![]).is_err());
        assert!(validate_inventory_snapshot(2, g1, vec![g1]).is_err());
        assert!(validate_inventory_snapshot(1, Guid::ZERO, vec![g1]).is_err());
        assert!(validate_inventory_snapshot(2, g1, vec![g1, Guid::ZERO]).is_err());
        assert!(validate_inventory_snapshot(2, g1, vec![g1, g1]).is_err());
        assert!(validate_inventory_snapshot(1, g2, vec![g1]).is_err());

        let ok = validate_inventory_snapshot(2, g1, vec![g1, g2]).unwrap();
        assert!(ok.inventory.may_create());
        assert_eq!(ok.inventory.count, Some(2));
    }

    #[test]
    fn inventory_cap_rejects_five_desktops_and_reconcile_reports_external_races_honestly() {
        let ids: Vec<_> = (1..=5).map(sample_guid).collect();
        let full = validate_inventory_snapshot(5, ids[0], ids.clone()).unwrap();
        assert!(!full.inventory.may_create());

        let before = validate_inventory_snapshot(4, ids[0], ids[..4].to_vec()).unwrap();
        assert!(before.inventory.may_create());
        let after_ok = validate_inventory_snapshot(5, ids[0], ids.clone()).unwrap();
        let created = reconcile_create_outcome(&before, ids[4], &after_ok);
        assert_eq!(created.desktop_count, 5);
        assert_eq!(created.desktop_limit, 5);
        assert!(created.active_desktop_unchanged);
        assert!(!created.external_race_detected);
        assert_eq!(created.delivery, "verified");

        let mut raced_ids = ids.clone();
        raced_ids.push(sample_guid(6));
        let after_raced = validate_inventory_snapshot(6, ids[0], raced_ids).unwrap();
        let raced = reconcile_create_outcome(&before, ids[4], &after_raced);
        assert_eq!(raced.desktop_count, 6);
        assert!(raced.external_race_detected);
        assert_eq!(raced.delivery, "delivered_unverified");
    }
}
