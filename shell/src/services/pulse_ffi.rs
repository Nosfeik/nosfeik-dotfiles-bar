//! Minimal libpulse bindings loaded at runtime with dlopen.
//!
//! Linking libpulse directly pulls ~30 shared libraries into every
//! `bar-daemon` process, including the tiny `listen` relays eww spawns.
//! Loading it only inside the daemon keeps those relays at a few hundred KB.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::OnceLock;

pub const VOLUME_NORM: u32 = 0x10000;
pub const CONTEXT_NOFAIL: u32 = 0x2;
pub const SUBSCRIPTION_MASK_SINK: u32 = 0x1;
pub const SUBSCRIPTION_MASK_SOURCE: u32 = 0x2;
pub const SUBSCRIPTION_MASK_SERVER: u32 = 0x80;
pub const CONTEXT_READY: u32 = 4;
pub const CONTEXT_FAILED: u32 = 5;
pub const CONTEXT_TERMINATED: u32 = 6;

pub enum pa_threaded_mainloop {}
pub enum pa_mainloop_api {}
pub enum pa_context {}
pub enum pa_operation {}

#[repr(C)]
pub struct pa_sample_spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
pub struct pa_channel_map {
    channels: u8,
    map: [c_int; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct pa_cvolume {
    pub channels: u8,
    pub values: [u32; 32],
}

#[repr(C)]
pub struct pa_server_info {
    user_name: *const c_char,
    host_name: *const c_char,
    server_version: *const c_char,
    server_name: *const c_char,
    sample_spec: pa_sample_spec,
    pub default_sink_name: *const c_char,
    pub default_source_name: *const c_char,
}

/// Common prefix of pa_sink_info and pa_source_info (only the fields read).
#[repr(C)]
pub struct pa_device_info {
    pub name: *const c_char,
    index: u32,
    description: *const c_char,
    sample_spec: pa_sample_spec,
    channel_map: pa_channel_map,
    owner_module: u32,
    pub volume: pa_cvolume,
    pub mute: c_int,
}

pub type NotifyCb = extern "C" fn(*mut pa_context, *mut c_void);
pub type SubscribeCb = extern "C" fn(*mut pa_context, u32, u32, *mut c_void);
pub type ServerInfoCb = extern "C" fn(*mut pa_context, *const pa_server_info, *mut c_void);
pub type DeviceInfoCb = extern "C" fn(*mut pa_context, *const pa_device_info, c_int, *mut c_void);
pub type SuccessCb = Option<extern "C" fn(*mut pa_context, c_int, *mut c_void)>;

pub struct Lib {
    pub mainloop_new: unsafe extern "C" fn() -> *mut pa_threaded_mainloop,
    pub mainloop_start: unsafe extern "C" fn(*mut pa_threaded_mainloop) -> c_int,
    pub mainloop_lock: unsafe extern "C" fn(*mut pa_threaded_mainloop),
    pub mainloop_unlock: unsafe extern "C" fn(*mut pa_threaded_mainloop),
    pub mainloop_get_api: unsafe extern "C" fn(*mut pa_threaded_mainloop) -> *mut pa_mainloop_api,
    pub context_new: unsafe extern "C" fn(*mut pa_mainloop_api, *const c_char) -> *mut pa_context,
    pub context_unref: unsafe extern "C" fn(*mut pa_context),
    pub context_disconnect: unsafe extern "C" fn(*mut pa_context),
    pub context_connect:
        unsafe extern "C" fn(*mut pa_context, *const c_char, u32, *const c_void) -> c_int,
    pub context_get_state: unsafe extern "C" fn(*mut pa_context) -> u32,
    pub context_set_state_callback:
        unsafe extern "C" fn(*mut pa_context, Option<NotifyCb>, *mut c_void),
    pub context_set_subscribe_callback:
        unsafe extern "C" fn(*mut pa_context, Option<SubscribeCb>, *mut c_void),
    pub context_subscribe:
        unsafe extern "C" fn(*mut pa_context, u32, SuccessCb, *mut c_void) -> *mut pa_operation,
    pub context_get_server_info: unsafe extern "C" fn(
        *mut pa_context,
        Option<ServerInfoCb>,
        *mut c_void,
    ) -> *mut pa_operation,
    pub context_get_sink_info_by_name: unsafe extern "C" fn(
        *mut pa_context,
        *const c_char,
        Option<DeviceInfoCb>,
        *mut c_void,
    ) -> *mut pa_operation,
    pub context_get_source_info_by_name: unsafe extern "C" fn(
        *mut pa_context,
        *const c_char,
        Option<DeviceInfoCb>,
        *mut c_void,
    ) -> *mut pa_operation,
    pub context_set_sink_volume_by_name: unsafe extern "C" fn(
        *mut pa_context,
        *const c_char,
        *const pa_cvolume,
        SuccessCb,
        *mut c_void,
    ) -> *mut pa_operation,
    pub context_set_sink_mute_by_name: unsafe extern "C" fn(
        *mut pa_context,
        *const c_char,
        c_int,
        SuccessCb,
        *mut c_void,
    ) -> *mut pa_operation,
    pub context_set_source_mute_by_name: unsafe extern "C" fn(
        *mut pa_context,
        *const c_char,
        c_int,
        SuccessCb,
        *mut c_void,
    ) -> *mut pa_operation,
    pub operation_unref: unsafe extern "C" fn(*mut pa_operation),
    pub cvolume_avg: unsafe extern "C" fn(*const pa_cvolume) -> u32,
}

// The function pointers are plain C entry points; libpulse's own locking
// (threaded mainloop lock) is respected by the caller.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIB: OnceLock<Option<Lib>> = OnceLock::new();

pub fn lib() -> Option<&'static Lib> {
    LIB.get_or_init(|| unsafe { load() }).as_ref()
}

// Each symbol is transmuted to the type of the Lib field it is stored in.
#[allow(clippy::missing_transmute_annotations)]
unsafe fn load() -> Option<Lib> {
    let handle = ["libpulse.so.0", "libpulse.so"]
        .iter()
        .map(|n| {
            libc::dlopen(
                format!("{n}\0").as_ptr().cast(),
                libc::RTLD_NOW | libc::RTLD_LOCAL,
            )
        })
        .find(|h| !h.is_null())?;
    macro_rules! sym {
        ($name:literal) => {{
            let p = libc::dlsym(handle, concat!($name, "\0").as_ptr().cast());
            if p.is_null() {
                eprintln!("aylur-shell: pulse: missing symbol {}", $name);
                return None;
            }
            std::mem::transmute::<*mut c_void, _>(p)
        }};
    }
    Some(Lib {
        mainloop_new: sym!("pa_threaded_mainloop_new"),
        mainloop_start: sym!("pa_threaded_mainloop_start"),
        mainloop_lock: sym!("pa_threaded_mainloop_lock"),
        mainloop_unlock: sym!("pa_threaded_mainloop_unlock"),
        mainloop_get_api: sym!("pa_threaded_mainloop_get_api"),
        context_new: sym!("pa_context_new"),
        context_unref: sym!("pa_context_unref"),
        context_disconnect: sym!("pa_context_disconnect"),
        context_connect: sym!("pa_context_connect"),
        context_get_state: sym!("pa_context_get_state"),
        context_set_state_callback: sym!("pa_context_set_state_callback"),
        context_set_subscribe_callback: sym!("pa_context_set_subscribe_callback"),
        context_subscribe: sym!("pa_context_subscribe"),
        context_get_server_info: sym!("pa_context_get_server_info"),
        context_get_sink_info_by_name: sym!("pa_context_get_sink_info_by_name"),
        context_get_source_info_by_name: sym!("pa_context_get_source_info_by_name"),
        context_set_sink_volume_by_name: sym!("pa_context_set_sink_volume_by_name"),
        context_set_sink_mute_by_name: sym!("pa_context_set_sink_mute_by_name"),
        context_set_source_mute_by_name: sym!("pa_context_set_source_mute_by_name"),
        operation_unref: sym!("pa_operation_unref"),
        cvolume_avg: sym!("pa_cvolume_avg"),
    })
}

/// Copy a C string owned by libpulse (valid only during the callback).
///
/// # Safety
/// `p` must be null or a valid NUL-terminated string for the duration of this call.
pub unsafe fn cstr(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }
}
