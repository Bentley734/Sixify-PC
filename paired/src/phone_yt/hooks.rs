//! Shared phone adapter for Digamma, Sixify and Netsix on VODKA.
//! The managed list is the only source of custom rows. The separate
//! DataBinding observer tracks the focused label, never a second tile.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use crate::phone_screen::{self, PhoneApp};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_GUARD,
    PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, VirtualQuery,
};

use super::detour;

/// Verified build SHA-256 of `game_scarlett_master.exe` (Series 1.0.2.1).
#[allow(dead_code)] // (the mod matches the build by larp's image name)
pub(super) const SUPPORTED_BUILD: &str =
    "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

// Verified RVAs (base 0x140000000):
const RVA_INSERT_CHILD_NODE: usize = 0x1cf_4ad0; // FUN_141cf4ad0
const RVA_POST_UI_EVENT: usize = 0x1b9_6760; // FUN_141b96760
const RVA_COLLECTION_ADD_ITEM: usize = 0x1b1_9dd0; // FUN_141b19dd0 (fwuiDataCollection::AddItem)
const RVA_ENUM_MANAGED_COLL: usize = 0x154_2330; // FUN_141542330 (EnumerateManagedCollection)
const RVA_MANAGED_GET_COUNT: usize = 0x100_c980; // FUN_14100c980 (ManagedUI::GetCount)
const RVA_MANAGED_LIST_GET_ITEM: usize = 0x572_8d80; // FUN_145728d80 (ManagedIList::GetItemAt)
const RVA_RESOLVE_MANAGED_PATH: usize = 0x154_15b0; // FUN_1415415b0 (ResolveManagedPath)
const RVA_RESOLVE_UI_TEXT: usize = 0x0b8_53b0; // FUN_140b853b0 (UIText::ResolveLocalizedText)
const RVA_COPY_MANAGED_PROP: usize = 0x22e_80f0; // FUN_1422e80f0 (ManagedUI::CopyPropToUi)
const RVA_UI_IMAGE_GET_STATE: usize = 0x13b_8880; // FUN_1413b8880 (UIImage::GetLoadState)
const RVA_UI_IMAGE_APPLY_TEX: usize = 0x22c_abb0; // FUN_1422cabb0 (UIImage::ApplyTexture)
const RVA_UI_SYNC_TRANSFORM: usize = 0x059_3c00; // FUN_140593c00 (UIObject::SyncTransform)
const RVA_UI_GET_PARENT_ORIGIN: usize = 0x059_3e40; // FUN_140593e40 (UIObject::GetParentOrigin)
const RVA_APPLY_SF_TILED_TEX: usize = 0x231_7320; // FUN_142317320 (Scaleform::SetTiledTexture)
const RVA_UI_IMAGE_CLEAR_PENDING: usize = 0x10d_a5f0; // FUN_1410da5f0 (UIImage::ClearPending)
const RVA_LOAD_TILED_TEXTURE: usize = 0x403_7a10; // FUN_144037a10 (Scaleform::LoadTiledTexture)
const RVA_CREATE_GFX_IMAGE: usize = 0x403_6f20; // FUN_144036f20 (Scaleform::CreateGfxImage)
const RVA_INIT_TEXTURE_DESC: usize = 0x501_f4a0; // vic_InitTextureDesc
const RVA_CREATE_TEXTURE_RESOURCE: usize = 0x520_4e60; // vic_CreateTextureResource thunk
const RVA_GET_MANAGED_OBJ: usize = 0x100_b6d0; // FUN_14100b6d0(wrapper*) -> *mut ManagedObject
const RVA_ADD_DATA_CONTAINER: usize = 0x238_f5a0; // FUN_14238f5a0(parent_handle, name_hash) -> handle
const RVA_ADD_DATA_HASH: usize = 0x44f_90d0; // FUN_1444f90d0(parent_handle, name_hash, val_hash) -> handle
const RVA_ADD_DATA_INT: usize = 0x58a_b9d0; // FUN_1458ab9d0(parent_handle, name_hash, val_i32) -> handle
const RVA_ADD_DATA_BOOL: usize = 0x58f_0f70; // FUN_1458f0f70(parent_handle, name_hash, val_bool) -> handle
const RVA_GET_HANDLE_FROM_NODE: usize = 0x238_f560; // FUN_14238f560(DataNode*) -> handle
const RVA_WRITE_PROPERTY: usize = 0x580_8f90; // FUN_145808f90(mgr, handle, data, size, type, flags)
const RVA_GET_UI_APP_STATE: usize = 0x06a_ffb0; // FUN_1406affb0(entries, count, out_state, hash)
const RVA_GLOBAL_UI_APP_MGR: usize = 0x9e2_4e10; // DAT_149e24e10 (*mut fwuiAppManager)
const RVA_GLOBAL_DATABINDING_MGR: usize = 0x9e2_4970; // DAT_149e24970 (*mut fwuiDataBindingMgr)
const RVA_GLOBAL_PROVIDER_REGISTRY: usize = 0x999_ab90; // DAT_14999ab90 (*mut DataProviderRegistry)
const RVA_GLOBAL_DATAMODEL_MGR: usize = 0x9e2_4da8; // DAT_149e24da8 (*mut fwuiDataModelManager)

// Verified exact prologues (zero RIP-relative instructions):
const PROLOGUE_INSERT_CHILD_NODE: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58,
];
const PROLOGUE_POST_UI_EVENT: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x78,
    0x01, 0x00, 0x00,
];
const PROLOGUE_COLLECTION_ADD_ITEM: [u8; 18] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x48, 0x8B, 0x41, 0x1C, 0x48, 0x89, 0xD7, 0x48,
    0x89, 0xCE,
];
const PROLOGUE_ENUM_MANAGED_COLL: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28,
    0x01, 0x00, 0x00,
];
const PROLOGUE_MANAGED_GET_COUNT: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x99, 0x18, 0xFF, 0xFF, 0xFF, 0x48, 0x89,
    0xCE,
];
const PROLOGUE_MANAGED_LIST_GET_ITEM: [u8; 18] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00, 0x4C,
    0x8B, 0x32,
];
const PROLOGUE_RESOLVE_MANAGED_PATH: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC8,
    0x02, 0x00, 0x00,
];
const PROLOGUE_RESOLVE_UI_TEXT: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0xB9, 0x90, 0x01, 0x00, 0x00, 0x41, 0x89, 0xD0,
];
const PROLOGUE_COPY_MANAGED_PROP: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x88,
    0x00, 0x00, 0x00,
];
const PROLOGUE_UI_IMAGE_GET_STATE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCE, 0x48, 0x8D, 0xB9, 0x70, 0x01, 0x00,
    0x00,
];
const PROLOGUE_UI_IMAGE_APPLY_TEX: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];
const PROLOGUE_LOAD_TILED_TEXTURE: [u8; 15] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xC1,
];

/// Standard RAGE JOAAT hash (lowercase).
pub(super) const fn joaat_lower(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// Case-sensitive JOAAT hash (used by some RAGE parStructure / DataBinding names).
pub(super) const fn joaat_case(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

const CHANNEL_CELLPHONE: u32 = joaat_lower(b"CELLPHONE"); // 0xc44a10d7
const APP_STATE_CLOSED: u32 = 0x4aa6_7983; // Verified in FUN_1423bf890
const HASH_LAUNCH_LOWER: u32 = joaat_lower(b"LaunchFocusedApp");
const HASH_LAUNCH_CASE: u32 = joaat_case(b"LaunchFocusedApp");
const HASH_EXIT_LOWER: u32 = joaat_lower(b"EXIT");
const HASH_EXIT_CASE: u32 = joaat_case(b"EXIT");
const HASH_TEMP_EXIT_LOWER: u32 = joaat_lower(b"TEMP_EXIT_SCREEN");
const HASH_TEMP_EXIT_CASE: u32 = joaat_case(b"TEMP_EXIT_SCREEN");
// The phone manager may stay active while the handset is hidden. Its status
// can revoke a selection, but cannot provide one or launch the app.
pub(super) fn update_phone_open(open: bool) {
    if !open {
        FOCUSED_CUSTOM_APP.store(PhoneApp::None as u8, Ordering::Release);
    }
    // Allow the next list to populate before the phone reports open.
    if phone_screen::set_phone_open(open) { clear_focus_rows(); }
}

// B also posts TEMP_EXIT_SCREEN. The player owns Back at every menu level.
pub(super) fn handle_app_event(hash: u32) {
    if is_hash(hash, HASH_EXIT_LOWER, HASH_EXIT_CASE) && !super::player::pad_locked() {
        phone_screen::open_app(PhoneApp::None);
    }
}

const H_HOME_APP_L: u32 = joaat_lower(b"UiHomeScreenApp");
const H_HOME_APP_C: u32 = joaat_case(b"UiHomeScreenApp");
const H_APP_LIST_L: u32 = joaat_lower(b"_homeScreenDynamicAppList");
const H_APP_LIST_C: u32 = joaat_case(b"_homeScreenDynamicAppList");
const H_APP_ID_L: u32 = joaat_lower(b"_cellphoneAppId");
const H_APP_ID_C: u32 = joaat_case(b"_cellphoneAppId");
const H_APP_ICON_L: u32 = joaat_lower(b"_appTiledTextureId");
const H_APP_ICON_C: u32 = joaat_case(b"_appTiledTextureId");
const H_APP_ENABLED_L: u32 = joaat_lower(b"_isAppEnabled");
const H_APP_ENABLED_C: u32 = joaat_case(b"_isAppEnabled");
const H_NOTIF_L: u32 = joaat_lower(b"_notificationVisible");
const H_NOTIF_C: u32 = joaat_case(b"_notificationVisible");
const H_FOCUSED_LABEL_L: u32 = joaat_lower(b"_appHomeScreenFocusedAppLabel");
const H_FOCUSED_LABEL_C: u32 = joaat_case(b"_appHomeScreenFocusedAppLabel");

#[inline]
fn is_hash(h: u32, lower: u32, case: u32) -> bool {
    h == lower || h == case
}

type InsertChildNodeFn =
    unsafe extern "system" fn(*mut c_void, *mut u32, *mut c_void, *mut *mut c_void);
type PostUiEventFn = unsafe extern "system" fn(*mut c_void, u32, *const UiScriptEvent) -> u64;
type CollectionAddItemFn = unsafe extern "system" fn(*mut c_void, *mut c_void);
type EnumManagedCollFn = unsafe extern "system" fn(u32, *mut c_void, *const ManagedDelegate) -> u64;
type ManagedGetCountFn = unsafe extern "system" fn(*mut c_void) -> u32;
type ManagedListGetItemFn = unsafe extern "system" fn(u32, *mut c_void, u32, *const ManagedDelegate);
type ResolveManagedPathFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *const c_void,
    isize,
    *const c_void,
    *mut c_void,
) -> u8;
type ResolveUiTextFn = unsafe extern "system" fn(*mut c_void, u32) -> *const i8;
type CopyManagedPropFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, u32) -> u64;
type UiImageGetStateFn = unsafe extern "system" fn(*mut c_void) -> u64;
type UiImageApplyTexFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u64, u32, u64, u8);
type UiSyncTransformFn = unsafe extern "system" fn(*mut c_void, *mut c_void, u8);
type UiGetParentOriginFn = unsafe extern "system" fn(*mut c_void, *mut [f32; 2]);
type ApplySfTiledTexFn =
    unsafe extern "system" fn(*mut c_void, u64, *const [f32; 2], *const c_void, u8);
type UiImageClearPendingFn = unsafe extern "system" fn(*mut c_void);
type LoadTiledTextureFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u64, *const [f32; 4]) -> *mut c_void;
type CreateGfxImageFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    u32,
    u32,
    u32,
    *mut c_void,
    *const [f32; 4],
) -> *mut c_void;
type InitTextureDescFn =
    unsafe extern "system" fn(*mut [u8; 16], u8, u16, u16, u8, u8, u8, u16, u8);
#[repr(C, align(16))]
struct TexInitData {
    src_linear_pixels: *const u8,
    _reserved: u64,
    gpu_mem: *mut c_void,
    gpu_mem_size: u64,
    pad0: u32,
    pad1: u8,
    pad2: [u8; 3],
}
type CreateTextureResourceFn = unsafe extern "system" fn(
    u64,
    *const [u8; 16],
    u32,
    u32,
    *const TexInitData,
    u32,
    u8,
    *const [u8; 16],
    *const u32,
    *mut c_void,
) -> *mut c_void;
type GetManagedObjFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct ManagedDelegate {
    ctx: *mut c_void,
    invoke: *const c_void,
    copy: *const c_void,
    dtor: *const c_void,
}
type AddDataContainerFn = unsafe extern "system" fn(u32, u32) -> u32;
type AddDataHashFn = unsafe extern "system" fn(u32, u32, u32) -> u32;
type AddDataIntFn = unsafe extern "system" fn(u32, u32, i32) -> u32;
type AddDataBoolFn = unsafe extern "system" fn(u32, u32, u32) -> u32;
type GetHandleFromNodeFn = unsafe extern "system" fn(*mut c_void) -> u32;
type WritePropertyFn =
    unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32, u32, *const u64);
type GetUiAppStateFn = unsafe extern "system" fn(*const c_void, u16, *mut u32, u32);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct UiScriptEvent {
    event_type: u32,
    int_param: i32,
    hash_param: u32,
    _pad0: u32,
    container_handle: u32,
    _pad1: u32,
}

struct TitleFns {
    base: usize,
    orig_insert_child: InsertChildNodeFn,
    orig_post_event: PostUiEventFn,
    orig_collection_add: CollectionAddItemFn,
    orig_enum_managed: EnumManagedCollFn,
    orig_managed_get_count: ManagedGetCountFn,
    orig_managed_list_get_item: ManagedListGetItemFn,
    orig_resolve_path: ResolveManagedPathFn,
    orig_resolve_ui_text: ResolveUiTextFn,
    orig_copy_managed_prop: CopyManagedPropFn,
    orig_ui_image_get_state: UiImageGetStateFn,
    orig_ui_image_apply_tex: UiImageApplyTexFn,
    ui_sync_transform: UiSyncTransformFn,
    ui_get_parent_origin: UiGetParentOriginFn,
    apply_sf_tiled_tex: ApplySfTiledTexFn,
    ui_image_clear_pending: UiImageClearPendingFn,
    orig_load_tiled_texture: LoadTiledTextureFn,
    create_gfx_image: CreateGfxImageFn,
    init_texture_desc: InitTextureDescFn,
    create_texture_resource: CreateTextureResourceFn,
    get_managed_obj: GetManagedObjFn,
    add_container: AddDataContainerFn,
    add_hash: AddDataHashFn,
    add_int: AddDataIntFn,
    add_bool: AddDataBoolFn,
    get_handle_from_node: GetHandleFromNodeFn,
    write_property: WritePropertyFn,
    get_ui_app_state: GetUiAppStateFn,
}

static FNS: OnceLock<TitleFns> = OnceLock::new();

// State tracked across DataBinding & UIEvent callbacks.
/// Which custom phone app tile is currently focused (`PhoneApp as u8`).
static FOCUSED_CUSTOM_APP: AtomicU8 = AtomicU8::new(0);
static INJECTED_LIST_NODE: AtomicUsize = AtomicUsize::new(0);
static APPLIST_NODE: AtomicUsize = AtomicUsize::new(0);
static APPLIST_HANDLE: AtomicU32 = AtomicU32::new(0);
static FOCUSED_LABEL_HANDLE: AtomicU32 = AtomicU32::new(0);
static FOCUSED_LABEL_MGR: AtomicUsize = AtomicUsize::new(0);

static LOGGED_EVENTS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());
static LOGGED_NODES: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
static LOGGED_COLL_ITEMS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static INSERT_CALL_COUNT: AtomicU32 = AtomicU32::new(0);
static EVENT_CALL_COUNT: AtomicU32 = AtomicU32::new(0);
static COLL_ADD_COUNT: AtomicU32 = AtomicU32::new(0);

/// Installs the DataBinding and UIEvents hooks on the mapped title image
/// starting at `base` before execution begins.
///
/// # Safety
/// `base` must be the mapped `game_scarlett_master.exe` matching `SUPPORTED_BUILD`
/// and must not have started executing yet.
/// Whether every hooked function still starts with the bytes the hooks were
/// written for (checked before any is patched, so none is patched alone).
///
/// # Safety
/// `base` must be the mapped title image.
pub(super) unsafe fn prologues_intact(base: usize, size: usize) -> Result<()> {
    let all: [(usize, &[u8]); 12] = [
        (RVA_INSERT_CHILD_NODE, &PROLOGUE_INSERT_CHILD_NODE[..]),
        (RVA_POST_UI_EVENT, &PROLOGUE_POST_UI_EVENT[..]),
        (RVA_COLLECTION_ADD_ITEM, &PROLOGUE_COLLECTION_ADD_ITEM[..]),
        (RVA_ENUM_MANAGED_COLL, &PROLOGUE_ENUM_MANAGED_COLL[..]),
        (RVA_MANAGED_GET_COUNT, &PROLOGUE_MANAGED_GET_COUNT[..]),
        (RVA_MANAGED_LIST_GET_ITEM, &PROLOGUE_MANAGED_LIST_GET_ITEM[..]),
        (RVA_RESOLVE_MANAGED_PATH, &PROLOGUE_RESOLVE_MANAGED_PATH[..]),
        (RVA_RESOLVE_UI_TEXT, &PROLOGUE_RESOLVE_UI_TEXT[..]),
        (RVA_COPY_MANAGED_PROP, &PROLOGUE_COPY_MANAGED_PROP[..]),
        (RVA_UI_IMAGE_GET_STATE, &PROLOGUE_UI_IMAGE_GET_STATE[..]),
        (RVA_UI_IMAGE_APPLY_TEX, &PROLOGUE_UI_IMAGE_APPLY_TEX[..]),
        (RVA_LOAD_TILED_TEXTURE, &PROLOGUE_LOAD_TILED_TEXTURE[..]),
    ];
    for (rva, expected) in all {
        if rva + expected.len() > size {
            anyhow::bail!("title+{rva:#x} is outside the image ({size:#x} bytes): not the supported build");
        }
        // SAFETY: inside the mapped title image's code.
        let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            anyhow::bail!("title+{rva:#x} is not the expected function start (patched by someone else?)");
        }
    }
    Ok(())
}

pub(super) unsafe fn install(base: usize) -> Result<()> {
    // SAFETY: verified prologue bytes & ABI for this exact title build.
    let tramp_insert = unsafe {
        detour::install(
            "DataBinding::InsertChildNode",
            (base + RVA_INSERT_CHILD_NODE) as *mut u8,
            &PROLOGUE_INSERT_CHILD_NODE,
            hook_insert_child_node as *const () as usize,
        )?
    };
    let tramp_post = unsafe {
        detour::install(
            "UIEventsManager::PostEvent",
            (base + RVA_POST_UI_EVENT) as *mut u8,
            &PROLOGUE_POST_UI_EVENT,
            hook_post_ui_event as *const () as usize,
        )?
    };
    let tramp_coll = unsafe {
        detour::install(
            "fwuiDataCollection::AddItem",
            (base + RVA_COLLECTION_ADD_ITEM) as *mut u8,
            &PROLOGUE_COLLECTION_ADD_ITEM,
            hook_collection_add_item as *const () as usize,
        )?
    };
    let tramp_enum = unsafe {
        detour::install(
            "ManagedUI::EnumerateCollection",
            (base + RVA_ENUM_MANAGED_COLL) as *mut u8,
            &PROLOGUE_ENUM_MANAGED_COLL,
            hook_enum_managed_coll as *const () as usize,
        )?
    };
    let tramp_get_count = unsafe {
        detour::install(
            "ManagedUI::GetCount",
            (base + RVA_MANAGED_GET_COUNT) as *mut u8,
            &PROLOGUE_MANAGED_GET_COUNT,
            hook_managed_get_count as *const () as usize,
        )?
    };
    let tramp_list_get = unsafe {
        detour::install(
            "ManagedIList::GetItemAt",
            (base + RVA_MANAGED_LIST_GET_ITEM) as *mut u8,
            &PROLOGUE_MANAGED_LIST_GET_ITEM,
            hook_managed_list_get_item as *const () as usize,
        )?
    };
    let tramp_resolve = unsafe {
        detour::install(
            "ManagedUI::ResolvePath",
            (base + RVA_RESOLVE_MANAGED_PATH) as *mut u8,
            &PROLOGUE_RESOLVE_MANAGED_PATH,
            hook_resolve_managed_path as *const () as usize,
        )?
    };
    let tramp_resolve_text = unsafe {
        detour::install(
            "UIText::ResolveLocalizedText",
            (base + RVA_RESOLVE_UI_TEXT) as *mut u8,
            &PROLOGUE_RESOLVE_UI_TEXT,
            hook_resolve_ui_text as *const () as usize,
        )?
    };
    let tramp_copy_prop = unsafe {
        detour::install(
            "ManagedUI::CopyPropToUi",
            (base + RVA_COPY_MANAGED_PROP) as *mut u8,
            &PROLOGUE_COPY_MANAGED_PROP,
            hook_copy_managed_prop as *const () as usize,
        )?
    };
    let tramp_img_state = unsafe {
        detour::install(
            "UIImage::GetLoadState",
            (base + RVA_UI_IMAGE_GET_STATE) as *mut u8,
            &PROLOGUE_UI_IMAGE_GET_STATE,
            hook_ui_image_get_state as *const () as usize,
        )?
    };
    let tramp_img_apply = unsafe {
        detour::install(
            "UIImage::ApplyTexture",
            (base + RVA_UI_IMAGE_APPLY_TEX) as *mut u8,
            &PROLOGUE_UI_IMAGE_APPLY_TEX,
            hook_ui_image_apply_tex as *const () as usize,
        )?
    };
    let tramp_load_tiled = unsafe {
        detour::install(
            "Scaleform::LoadTiledTexture",
            (base + RVA_LOAD_TILED_TEXTURE) as *mut u8,
            &PROLOGUE_LOAD_TILED_TEXTURE,
            hook_load_tiled_texture as *const () as usize,
        )?
    };

    // SAFETY: exact verified function addresses in `game_scarlett_master.exe`.
    let fns = unsafe {
        TitleFns {
            base,
            orig_insert_child: std::mem::transmute::<usize, InsertChildNodeFn>(tramp_insert),
            orig_post_event: std::mem::transmute::<usize, PostUiEventFn>(tramp_post),
            orig_collection_add: std::mem::transmute::<usize, CollectionAddItemFn>(tramp_coll),
            orig_enum_managed: std::mem::transmute::<usize, EnumManagedCollFn>(tramp_enum),
            orig_managed_get_count: std::mem::transmute::<usize, ManagedGetCountFn>(
                tramp_get_count,
            ),
            orig_managed_list_get_item: std::mem::transmute::<usize, ManagedListGetItemFn>(
                tramp_list_get,
            ),
            orig_resolve_path: std::mem::transmute::<usize, ResolveManagedPathFn>(tramp_resolve),
            orig_resolve_ui_text: std::mem::transmute::<usize, ResolveUiTextFn>(tramp_resolve_text),
            orig_copy_managed_prop: std::mem::transmute::<usize, CopyManagedPropFn>(tramp_copy_prop),
            orig_ui_image_get_state: std::mem::transmute::<usize, UiImageGetStateFn>(
                tramp_img_state,
            ),
            orig_ui_image_apply_tex: std::mem::transmute::<usize, UiImageApplyTexFn>(
                tramp_img_apply,
            ),
            ui_sync_transform: std::mem::transmute::<usize, UiSyncTransformFn>(
                base + RVA_UI_SYNC_TRANSFORM,
            ),
            ui_get_parent_origin: std::mem::transmute::<usize, UiGetParentOriginFn>(
                base + RVA_UI_GET_PARENT_ORIGIN,
            ),
            apply_sf_tiled_tex: std::mem::transmute::<usize, ApplySfTiledTexFn>(
                base + RVA_APPLY_SF_TILED_TEX,
            ),
            ui_image_clear_pending: std::mem::transmute::<usize, UiImageClearPendingFn>(
                base + RVA_UI_IMAGE_CLEAR_PENDING,
            ),
            orig_load_tiled_texture: std::mem::transmute::<usize, LoadTiledTextureFn>(
                tramp_load_tiled,
            ),
            create_gfx_image: std::mem::transmute::<usize, CreateGfxImageFn>(
                base + RVA_CREATE_GFX_IMAGE,
            ),
            init_texture_desc: std::mem::transmute::<usize, InitTextureDescFn>(
                base + RVA_INIT_TEXTURE_DESC,
            ),
            create_texture_resource: std::mem::transmute::<usize, CreateTextureResourceFn>(
                base + RVA_CREATE_TEXTURE_RESOURCE,
            ),
            get_managed_obj: std::mem::transmute::<usize, GetManagedObjFn>(
                base + RVA_GET_MANAGED_OBJ,
            ),
            add_container: std::mem::transmute::<usize, AddDataContainerFn>(
                base + RVA_ADD_DATA_CONTAINER,
            ),
            add_hash: std::mem::transmute::<usize, AddDataHashFn>(base + RVA_ADD_DATA_HASH),
            add_int: std::mem::transmute::<usize, AddDataIntFn>(base + RVA_ADD_DATA_INT),
            add_bool: std::mem::transmute::<usize, AddDataBoolFn>(base + RVA_ADD_DATA_BOOL),
            get_handle_from_node: std::mem::transmute::<usize, GetHandleFromNodeFn>(
                base + RVA_GET_HANDLE_FROM_NODE,
            ),
            write_property: std::mem::transmute::<usize, WritePropertyFn>(
                base + RVA_WRITE_PROPERTY,
            ),
            get_ui_app_state: std::mem::transmute::<usize, GetUiAppStateFn>(
                base + RVA_GET_UI_APP_STATE,
            ),
        }
    };
    let _ = FNS.set(fns);

    phone_screen::diag_log(&format!(
        "installed detours: InsertChildNode={:#x} PostEvent={:#x} | H_APP_LIST=({:#010x},{:#010x}) H_APP_ID=({:#010x},{:#010x}) CHANNEL_CELLPHONE={:#010x}",
        base + RVA_INSERT_CHILD_NODE,
        base + RVA_POST_UI_EVENT,
        H_APP_LIST_L,
        H_APP_LIST_C,
        H_APP_ID_L,
        H_APP_ID_C,
        CHANNEL_CELLPHONE
    ));
    tracing::info!(
        insert_rva = format_args!("{RVA_INSERT_CHILD_NODE:#x}"),
        post_event_rva = format_args!("{RVA_POST_UI_EVENT:#x}"),
        app_count = tile::entries().len(),
        "phone-yt: installed DataBinding and CELLPHONE event hooks"
    );
    Ok(())
}

/// Dumps live runtime state of `fwuiAppManager`, `DataProviderRegistry`, and
/// hook hit counters to `%TEMP%\victory-phone-yt.log`.
pub(super) fn dump_diagnostics(reason: &str) {
    let Some(fns) = FNS.get() else {
        phone_screen::diag_log(&format!("dump_diagnostics({reason}): FNS not initialized"));
        return;
    };
    let inserts = INSERT_CALL_COUNT.load(Ordering::Relaxed);
    let events = EVENT_CALL_COUNT.load(Ordering::Relaxed);
    let coll_adds = COLL_ADD_COUNT.load(Ordering::Relaxed);
    let g_db_mgr = unsafe { *((fns.base + RVA_GLOBAL_DATABINDING_MGR) as *const usize) };
    let g_app_mgr = unsafe { *((fns.base + RVA_GLOBAL_UI_APP_MGR) as *const usize) };
    let g_prov_reg = unsafe { *((fns.base + RVA_GLOBAL_PROVIDER_REGISTRY) as *const usize) };
    let g_dm_mgr = unsafe { *((fns.base + RVA_GLOBAL_DATAMODEL_MGR) as *const usize) };
    phone_screen::diag_log(&format!(
        "DIAG({reason}): insert_calls={inserts} event_calls={events} coll_adds={coll_adds} g_db_mgr={g_db_mgr:#x} g_app_mgr={g_app_mgr:#x} g_prov_reg={g_prov_reg:#x} g_dm_mgr={g_dm_mgr:#x}"
    ));

    if g_app_mgr >= 0x1_0000 {
        let entries_ptr = unsafe { *((g_app_mgr + 0x20) as *const usize) };
        let count = unsafe { *((g_app_mgr + 0x28) as *const u16) } as usize;
        phone_screen::diag_log(&format!(
            "  fwuiAppManager: entries={entries_ptr:#x} count={count}"
        ));
        if entries_ptr >= 0x1_0000 && count > 0 && count <= 128 {
            let mut summary = String::new();
            for i in 0..count.min(32) {
                let key = unsafe { *((entries_ptr + i * 16) as *const u32) };
                let val = unsafe { *((entries_ptr + i * 16 + 8) as *const usize) };
                let _ = std::fmt::Write::write_fmt(
                    &mut summary,
                    format_args!("[{i}:{key:#010x}->{val:#x}] "),
                );
            }
            phone_screen::diag_log(&format!("  fwuiAppManager entries: {summary}"));
        }
    }

    if g_prov_reg >= 0x1_0000 {
        // Layout from FUN_1458404d0(lockState[5], (short)lockState[6], hash):
        // +0x28 = entries_ptr, +0x30 = u16 count
        let entries_ptr = unsafe { *((g_prov_reg + 0x28) as *const usize) };
        let count = unsafe { *((g_prov_reg + 0x30) as *const u16) } as usize;
        phone_screen::diag_log(&format!(
            "  DataProviderRegistry: entries={entries_ptr:#x} count={count}"
        ));
        if entries_ptr >= 0x1_0000 && count > 0 && count <= 128 {
            for i in 0..count.min(32) {
                let key = unsafe { *((entries_ptr + i * 16) as *const u32) };
                let prov = unsafe { *((entries_ptr + i * 16 + 8) as *const usize) };
                let store = if prov >= 0x1_0000 {
                    unsafe { *((prov + 8) as *const usize) }
                } else {
                    0
                };
                phone_screen::diag_log(&format!(
                    "    provider[{i}]: hash={key:#010x} prov={prov:#x} store={store:#x}"
                ));
            }
        }
    }

    if g_dm_mgr >= 0x1_0000 {
        // Layout verified from FUN_141b18330:
        // +0x18: u32 num_groups, +0x1c: u32 count, +0x20: *const Group (stride 400 bytes)
        // Each Group: [u8; 16] ctrl (< 0x80 = occupied), then 16 x 24-byte entries (u32 hash, u32 pad, usize prov, usize ref)
        let n_groups = unsafe { *((g_dm_mgr + 0x18) as *const u32) } as usize;
        let dm_count = unsafe { *((g_dm_mgr + 0x1c) as *const u32) };
        let groups_ptr = unsafe { *((g_dm_mgr + 0x20) as *const usize) };
        phone_screen::diag_log(&format!(
            "  DataModelManager(DAT_149e24da8): n_groups={n_groups} count={dm_count} groups={groups_ptr:#x}"
        ));
        if groups_ptr >= 0x1_0000 && n_groups > 0 && n_groups <= 256 {
            let mut logged = 0usize;
            for g in 0..n_groups {
                let g_base = groups_ptr + g * 400;
                for s in 0..16usize {
                    let ctrl = unsafe { *((g_base + s) as *const u8) };
                    if ctrl < 0x80 {
                        let entry = g_base + 0x10 + s * 0x18;
                        let key = unsafe { *(entry as *const u32) };
                        let prov = unsafe { *((entry + 8) as *const usize) };
                        let (cpp_obj, par_struct, name2) = if prov >= 0x1_0000 {
                            let base_p = prov.wrapping_sub(8);
                            unsafe {
                                (
                                    *((base_p + 0x4b8) as *const usize),
                                    *((base_p + 0x4c0) as *const usize),
                                    *((base_p + 0x4c8) as *const u32),
                                )
                            }
                        } else {
                            (0, 0, 0)
                        };
                        phone_screen::diag_log(&format!(
                            "    dm[{logged}]: hash={key:#010x} prov={prov:#x} obj={cpp_obj:#x} par={par_struct:#x} name2={name2:#010x}"
                        ));
                        logged += 1;
                        if logged >= 64 {
                            break;
                        }
                    }
                }
                if logged >= 64 {
                    break;
                }
            }
        }
    }
}

/// Polls `fwuiAppManager` (`DAT_149e24e10`) to check if the `CELLPHONE` UIApp
/// is currently open. Safe to call periodically from the WebView2 background thread.
pub(super) fn poll_phone_open() -> bool {
    let Some(fns) = FNS.get() else {
        return false;
    };
    // SAFETY: reads the title's global `fwuiAppManager*` pointer; null-checked.
    let mgr = unsafe { *((fns.base + RVA_GLOBAL_UI_APP_MGR) as *const usize) };
    if mgr < 0x1_0000 {
        return false;
    }
    // Layout verified from FUN_1423bf890 & FUN_141b15010:
    // +0x20: *const Entry (16-byte stride, u32 key at +0)
    // +0x28: u16 count
    let entries_ptr = unsafe { *((mgr + 0x20) as *const usize) };
    let count = unsafe { *((mgr + 0x28) as *const u16) };
    if entries_ptr < 0x1_0000 || count == 0 || count > 256 {
        return false;
    }
    for i in 0..(count as usize) {
        let key = unsafe { *((entries_ptr + i * 16) as *const u32) };
        if key == CHANNEL_CELLPHONE {
            // Query exact UIApp state via FUN_1406affb0 (matches FUN_1423bf890).
            let mut state: u32 = 0;
            unsafe {
                (fns.get_ui_app_state)(entries_ptr as *const c_void, count, &mut state, CHANNEL_CELLPHONE);
            }
            return state != 0 && state != APP_STATE_CLOSED;
        }
    }
    false
}

/// Update only the phone's label while a custom tile is focused.
fn write_focused_label(fns: &TitleFns) {
    let Some(item) = tile::focused(FOCUSED_CUSTOM_APP.load(Ordering::Acquire)) else { return; };
    let handle = FOCUSED_LABEL_HANDLE.load(Ordering::Relaxed);
    let mgr = FOCUSED_LABEL_MGR.load(Ordering::Relaxed) as *mut c_void;
    if handle == 0 || mgr.is_null() {
        return;
    }
    let label = item.name.to_bytes_with_nul();
    // Flags verified from FUN_1427d5740 / FUN_1427d5560: type=0xb, flags=0xff01_0000_0002.
    let flags: u64 = 0x0000_ff01_0000_0002;
    // SAFETY: valid DataBinding manager & string property handle on the UI thread.
    unsafe {
        (fns.write_property)(
            mgr,
            handle,
            label.as_ptr().cast::<c_void>(),
            label.len() as u32,
            0xb,
            &flags,
        );
    }
}

/// Detour for `FUN_141cf4ad0` (`DataBinding::InsertChildNode`).
extern "system" fn hook_insert_child_node(
    mgr: *mut c_void,
    out_handle: *mut u32,
    parent: *mut c_void,
    new_node_ptr: *mut *mut c_void,
) {
    let Some(fns) = FNS.get() else {
        return;
    };
    INSERT_CALL_COUNT.fetch_add(1, Ordering::Relaxed);

    // Read parent/child metadata BEFORE original runs (original nulls `*new_node_ptr`).
    let (parent_hash, child_hash, child_node, _grandparent_node) =
        if !parent.is_null() && !new_node_ptr.is_null() {
            // SAFETY: valid fwuiDataNode pointers passed to InsertChildNode.
            // Layout verified from FUN_141cf4ad0: +0x10 = parent*, +0x38 = name_hash (u32).
            unsafe {
                let p_hash = *(parent.cast::<u8>().add(0x38).cast::<u32>());
                let gp = *(parent.cast::<u8>().add(0x10).cast::<*mut c_void>());
                let child = *new_node_ptr;
                let c_hash = if !child.is_null() {
                    *(child.cast::<u8>().add(0x38).cast::<u32>())
                } else {
                    0
                };
                (p_hash, c_hash, child, gp)
            }
        } else {
            (0, 0, std::ptr::null_mut(), std::ptr::null_mut())
        };

    // Call original InsertChildNode.
    // SAFETY: calls relocated trampoline with original arguments.
    unsafe { (fns.orig_insert_child)(mgr, out_handle, parent, new_node_ptr) };

    if out_handle.is_null() {
        return;
    }
    // SAFETY: `out_handle` was written by original.
    let handle = unsafe { *out_handle };
    if handle == 0 {
        return;
    }

    // Log the first 80 unique `(parent_hash, child_hash)` pairs so we can see
    // exact DataBinding node names in `%TEMP%\victory-phone-yt.log`.
    {
        let mut seen = LOGGED_NODES.lock().unwrap_or_else(|e| e.into_inner());
        let pair = (parent_hash, child_hash);
        let ui_log = crate::d3d::ui_logging();
        if ui_log || (seen.len() < 80 && !seen.contains(&pair)) {
            if !seen.contains(&pair) {
                seen.push(pair);
            }
            let g_mgr = unsafe { *((fns.base + RVA_GLOBAL_DATABINDING_MGR) as *const usize) };
            phone_screen::diag_log(&format!(
                "InsertChildNode: parent={parent_hash:#010x} child={child_hash:#010x} handle={handle:#x} is_script_mgr={}",
                mgr as usize == g_mgr
            ));
        }
    }

    // Track `UiHomeScreenApp._homeScreenDynamicAppList` creation.
    if is_hash(child_hash, H_APP_LIST_L, H_APP_LIST_C) {
        APPLIST_NODE.store(child_node as usize, Ordering::Relaxed);
        APPLIST_HANDLE.store(handle, Ordering::Relaxed);
        phone_screen::diag_log(&format!(
            "CAPTURED _homeScreenDynamicAppList! parent={parent_hash:#010x} child={child_hash:#010x} handle={handle:#x} mgr={mgr:p}"
        ));
    }

    // Track `UiHomeScreenApp._appHomeScreenFocusedAppLabel` creation.
    if is_hash(child_hash, H_FOCUSED_LABEL_L, H_FOCUSED_LABEL_C)
        && (is_hash(parent_hash, H_HOME_APP_L, H_HOME_APP_C) || parent_hash != 0)
    {
        FOCUSED_LABEL_HANDLE.store(handle, Ordering::Relaxed);
        FOCUSED_LABEL_MGR.store(mgr as usize, Ordering::Relaxed);
        phone_screen::diag_log(&format!(
            "CAPTURED _appHomeScreenFocusedAppLabel! handle={handle:#x} mgr={mgr:p}"
        ));
    }

}

/// Detour for `FUN_141b96760` (`UIEventsManager::PostEvent`).
extern "system" fn hook_post_ui_event(
    mgr: *mut c_void,
    channel_hash: u32,
    event: *const UiScriptEvent,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    EVENT_CALL_COUNT.fetch_add(1, Ordering::Relaxed);

    if !event.is_null() {
        // SAFETY: valid 24-byte `UiScriptEvent` passed by caller.
        let ev = unsafe { *event };

        // Log first 64 distinct `(channel_hash, event_type, hash_param)` pairs
        // across all channels so we see exact CELLPHONE channel & event hashes.
        {
            let mut seen = LOGGED_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
            let key = (channel_hash, ev.event_type, ev.hash_param);
            let ui_log = crate::d3d::ui_logging();
            static UI_LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            // While logging, every event (repeats too: when matters), up to 3000.
            if ui_log && UI_LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3000 {
                phone_screen::diag_log(&format!(
                    "UI LOG: ch={channel_hash:#010x} type={:#010x} int={} hash={:#010x} container={:#x}",
                    ev.event_type, ev.int_param, ev.hash_param, ev.container_handle
                ));
            } else if seen.len() < 64 && !seen.contains(&key) {
                seen.push(key);
                phone_screen::diag_log(&format!(
                    "PostUiEvent: ch={channel_hash:#010x} type={:#010x} int={} hash={:#010x} container={:#x}",
                    ev.event_type, ev.int_param, ev.hash_param, ev.container_handle
                ));
            }
        }

        if channel_hash == CHANNEL_CELLPHONE {
            if phone_screen::is_youtube_open() {
                handle_app_event(ev.hash_param);
                return 1;
            }

            match tile::home_event(ev.hash_param, poll_phone_open()) {
                tile::HomeEvent::Focus => {
                    // Only refresh native focus. The selected custom ID is
                    // retained for the explicit LaunchFocusedApp event.
                    let proxy = choose_focus_proxy();
                    write_focused_label(fns);
                    let Some(proxy) = proxy else { return 1; };
                    let mut ev_alt = ev;
                    ev_alt.hash_param = proxy.id;
                    ev_alt.int_param = proxy.index;
                    return unsafe { (fns.orig_post_event)(mgr, channel_hash, &ev_alt) };
                }
                tile::HomeEvent::Launched => return 1,
                tile::HomeEvent::Pass => {}
            }
        }
    }

    // SAFETY: invokes original `UIEventsManager::PostEvent` via trampoline.
    unsafe { (fns.orig_post_event)(mgr, channel_hash, event) }
}

/// Detour for `FUN_141b19dd0` (`fwuiDataCollection::AddItem(list, item)`).
extern "system" fn hook_collection_add_item(list: *mut c_void, item: *mut c_void) {
    let Some(fns) = FNS.get() else {
        return;
    };
    COLL_ADD_COUNT.fetch_add(1, Ordering::Relaxed);
    let count_before = if !list.is_null() {
        unsafe { *((list.cast::<u8>().add(0x1c)).cast::<u32>()) }
    } else {
        0
    };

    // Call original AddItem first.
    unsafe { (fns.orig_collection_add)(list, item) };

    if list.is_null() || item.is_null() {
        return;
    }
    let vtbl = unsafe { *(item.cast::<usize>()) };
    let vtbl_rva = vtbl.wrapping_sub(fns.base);
    let w = unsafe {
        [
            *((item.cast::<u8>().add(0x20)).cast::<u32>()),
            *((item.cast::<u8>().add(0x24)).cast::<u32>()),
            *((item.cast::<u8>().add(0x28)).cast::<u32>()),
            *((item.cast::<u8>().add(0x2c)).cast::<u32>()),
            *((item.cast::<u8>().add(0x30)).cast::<u32>()),
            *((item.cast::<u8>().add(0x34)).cast::<u32>()),
            *((item.cast::<u8>().add(0x38)).cast::<u32>()),
            *((item.cast::<u8>().add(0x3c)).cast::<u32>()),
        ]
    };
    // Observed phone app hashes from PostUiEvent on CELLPHONE:
    const PHONE_APP_HASHES: [u32; 9] = [
        0xde4c_1007,
        0xdaaf_4950,
        0x2558_4db6,
        0x1a7e_17bc,
        0x590c_3b27,
        0x6eaf_6b7d,
        0x5e18_de2b,
        0xc55f_9698,
        0xa4fe_b6f7,
    ];
    let hit_phone_app = w.iter().any(|x| PHONE_APP_HASHES.contains(x));
    let should_log = if hit_phone_app || crate::d3d::ui_logging() {
        true
    } else {
        let mut seen = LOGGED_COLL_ITEMS.lock().unwrap_or_else(|e| e.into_inner());
        let key = (list as usize, vtbl_rva);
        if seen.len() < 48 && !seen.contains(&key) {
            seen.push(key);
            true
        } else {
            false
        }
    };
    if should_log {
        phone_screen::diag_log(&format!(
            "CollectionAddItem{}: list={list:p} idx={count_before} item={item:p} vtbl_rva={vtbl_rva:#x} w20..3c=[{:#010x},{:#010x},{:#010x},{:#010x},{:#010x},{:#010x},{:#010x},{:#010x}]",
            if hit_phone_app { " [PHONE_APP!]" } else { "" },
            w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7],
        ));
    }
}

/// Known stock phone home-screen `_cellphoneAppId` hashes observed on `CELLPHONE`.
const STOCK_PHONE_APP_IDS: [u32; 9] = [
    0xde4c_1007, // Messages
    0xdaaf_4950, // Contacts
    0x2558_4db6, // Camera
    0x1a7e_17bc, // Photos
    0x590c_3b27, // Mail
    0x6eaf_6b7d, // News
    0x5e18_de2b, // Weather
    0xc55f_9698, // Reminders
    0xa4fe_b6f7, // Settings
];

#[path = "tile.rs"]
mod tile;

fn focus_rows() -> std::sync::MutexGuard<'static, tile::FocusRows> {
    static ROWS: OnceLock<Mutex<tile::FocusRows>> = OnceLock::new();
    ROWS.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn choose_focus_proxy() -> Option<tile::FocusProxy> {
    let proxy = focus_rows().choose(LAST_STOCK_APP_ID.load(Ordering::Relaxed))?;
    LAST_STOCK_APP_ID.store(proxy.id, Ordering::Relaxed);
    Some(proxy)
}

fn clear_focus_rows() {
    *focus_rows() = tile::FocusRows::default();
    LAST_STOCK_APP_ID.store(0, Ordering::Relaxed);
}

unsafe fn observe_phone_item(index: u32, elem: *mut c_void) {
    if index >= PHONE_APPLIST_REAL_COUNT.load(Ordering::Acquire) { return; }
    let Ok(index) = i32::try_from(index) else { return; };
    let row = unsafe { tile::Tile::observe(tile::entries(), elem) };
    focus_rows().observe(index, row);
}

static PHONE_APPLIST_COLL: AtomicUsize = AtomicUsize::new(0);
static PHONE_APPLIST_REAL_COUNT: AtomicU32 = AtomicU32::new(0);
static LOGGED_GET_COUNT: AtomicBool = AtomicBool::new(false);
static ENUM_INJECT_COUNT: AtomicU32 = AtomicU32::new(0);
static GET_ITEM_INJECT_COUNT: AtomicU32 = AtomicU32::new(0);

fn is_readable_ptr(addr: usize, len: usize) -> bool {
    if !(0x1_0000..=0x7fff_ffff_0000).contains(&addr) || (addr & 3) != 0 {
        return false;
    }
    let mut mbi = MEMORY_BASIC_INFORMATION::default();
    let queried = unsafe {
        VirtualQuery(
            addr as *const c_void,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 || mbi.State != MEM_COMMIT {
        return false;
    }
    let prot = mbi.Protect;
    if (prot & (PAGE_NOACCESS | PAGE_GUARD)) != 0 {
        return false;
    }
    let readable = (prot
        & (PAGE_READONLY | PAGE_READWRITE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE))
        != 0;
    if !readable {
        return false;
    }
    let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
    addr.saturating_add(len) <= region_end
}

struct ProxyEnumState {
    orig_cb: ManagedDelegate,
    is_phone_list: bool,
    last_elem_type: *mut c_void,
    item_count: i32,
    last_ret: i32,
}

struct ProxyGetItemState {
    orig_cb: ManagedDelegate,
    index: u32,
}

unsafe extern "system" fn proxy_noop(_p: *mut c_void) {}
unsafe extern "system" fn proxy_copy(dst: *mut *mut c_void, src: *const *mut c_void) {
    if !dst.is_null() && !src.is_null() {
        unsafe { *dst = *src };
    }
}

unsafe fn call_managed_cb(
    cb: &ManagedDelegate,
    elem_type: *mut c_void,
    idx: i32,
    elem: *mut c_void,
) -> i32 {
    if cb.ctx.is_null() {
        let f: unsafe extern "system" fn(*mut c_void, i32, *mut c_void) -> i32 =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(elem_type, idx, elem) }
    } else {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, i32, *mut c_void) -> i32 =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(cb.ctx, elem_type, idx, elem) }
    }
}

unsafe fn call_get_item_cb(cb: &ManagedDelegate, elem_type: *mut c_void, elem: *mut c_void) {
    if cb.ctx.is_null() {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(elem_type, elem) };
    } else {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(cb.ctx, elem_type, elem) };
    }
}

unsafe extern "system" fn proxy_get_item_callback(
    state_ptr: *mut c_void,
    elem_type: *mut c_void,
    elem: *mut c_void,
) {
    let state = unsafe { &mut *state_ptr.cast::<ProxyGetItemState>() };
    unsafe { observe_phone_item(state.index, elem) };
    unsafe { call_get_item_cb(&state.orig_cb, elem_type, elem) };
}

unsafe extern "system" fn proxy_enum_callback(
    state_ptr: *mut c_void,
    elem_type: *mut c_void,
    idx: i32,
    elem: *mut c_void,
) -> i32 {
    let state = unsafe { &mut *state_ptr.cast::<ProxyEnumState>() };
    state.last_elem_type = elem_type;
    state.item_count = idx + 1;
    if state.is_phone_list && idx >= 0 {
        unsafe { observe_phone_item(idx as u32, elem) };
    }
    let ret = unsafe { call_managed_cb(&state.orig_cb, elem_type, idx, elem) };
    state.last_ret = ret;
    ret
}

/// Detour for `FUN_14100c980` (`ManagedUI::GetCount`).
///
/// Captures `UiHomeScreenApp._homeScreenDynamicAppList`'s managed collection
/// pointer and reserves one extra slot for each installed player.
extern "system" fn hook_managed_get_count(param_1: *mut c_void) -> u32 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    let real_count = unsafe { (fns.orig_managed_get_count)(param_1) };
    if param_1.is_null() || real_count == 0 {
        return real_count;
    }
    let obj = unsafe { param_1.cast::<u8>().sub(0xe8) };
    let path_len = unsafe { *(obj.add(0xe0).cast::<u32>()) } as usize;
    let p0 = if path_len >= 1 {
        unsafe { *(obj.add(0x20).cast::<u32>()) }
    } else {
        0
    };
    if p0 == H_HOME_APP_C || p0 == H_HOME_APP_L {
        let vtbl = unsafe { *(obj.cast::<*const usize>()) };
        let mut leaf_hash: u32 = 0;
        if !vtbl.is_null() {
            let get_leaf: unsafe extern "system" fn(*mut c_void, *mut u32) =
                unsafe { std::mem::transmute(*vtbl.add(0x78 / 8)) };
            unsafe { get_leaf(obj.cast::<c_void>(), &mut leaf_hash) };
        }
        if is_hash(leaf_hash, H_APP_LIST_L, H_APP_LIST_C) {
            let coll = unsafe { (fns.get_managed_obj)(obj.cast::<c_void>()) };
            if !coll.is_null() {
                if PHONE_APPLIST_COLL.load(Ordering::Acquire) != coll as usize
                    || PHONE_APPLIST_REAL_COUNT.load(Ordering::Acquire) != real_count {
                    clear_focus_rows();
                }
                PHONE_APPLIST_COLL.store(coll as usize, Ordering::Release);
                PHONE_APPLIST_REAL_COUNT.store(real_count, Ordering::Release);
                if !LOGGED_GET_COUNT.swap(true, Ordering::Relaxed) {
                    phone_screen::diag_log(&format!(
                        "GetCount(UiHomeScreenApp._homeScreenDynamicAppList): coll={coll:p} real={real_count} -> returning {}",
                        real_count + tile::entries().len() as u32
                    ));
                }
                return real_count + tile::entries().len() as u32;
            }
        }
    }
    real_count
}

/// Detour for `FUN_145728d80` (`ManagedIList::GetItemAt`).
///
/// Bind custom entries after the current stock count, even when the phone list shrinks.
extern "system" fn hook_managed_list_get_item(
    domain_id: u32,
    list_obj: *mut c_void,
    idx: u32,
    cb: *const ManagedDelegate,
) {
    let Some(fns) = FNS.get() else {
        return;
    };
    let phone_coll = PHONE_APPLIST_COLL.load(Ordering::Acquire);
    if phone_coll != 0 && list_obj as usize == phone_coll && !cb.is_null() {
        let real_count = PHONE_APPLIST_REAL_COUNT.load(Ordering::Acquire);
        if tile::bind_extra(tile::entries(), idx, real_count, |tile| {
            unsafe { call_get_item_cb(&*cb, tile.row_type(), tile.as_row()) };
            if GET_ITEM_INJECT_COUNT.fetch_add(1, Ordering::Relaxed) < 8 {
                phone_screen::diag_log(&format!("Bound custom tile at phone index {idx}"));
            }
        }) {
            return;
        }
        let mut state = ProxyGetItemState {
            orig_cb: unsafe { *cb },
            index: idx,
        };
        let proxy = ManagedDelegate {
            ctx: (&raw mut state).cast::<c_void>(),
            invoke: proxy_get_item_callback as *const () as *const c_void,
            copy: proxy_copy as *const () as *const c_void,
            dtor: proxy_noop as *const () as *const c_void,
        };
        unsafe { (fns.orig_managed_list_get_item)(domain_id, list_obj, idx, &proxy) };
        return;
    }
    unsafe { (fns.orig_managed_list_get_item)(domain_id, list_obj, idx, cb) };
}

/// Detour for `FUN_141542330` (`ManagedUI::EnumerateCollection`).
///
/// Append the same app entries used by indexed requests when `app_tile.xml`
/// resolves bindings (`_cellphoneAppId`, `_appTiledTextureId`, `_isAppEnabled`,
/// `_notificationVisible`) on the injected tile.
extern "system" fn hook_enum_managed_coll(
    domain_id: u32,
    collection_obj: *mut c_void,
    cb: *const ManagedDelegate,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if collection_obj.is_null() || cb.is_null() {
        return unsafe { (fns.orig_enum_managed)(domain_id, collection_obj, cb) };
    }
    let phone_coll = PHONE_APPLIST_COLL.load(Ordering::Acquire);
    let is_phone = phone_coll != 0 && collection_obj as usize == phone_coll;

    let mut state = ProxyEnumState {
        orig_cb: unsafe { *cb },
        is_phone_list: is_phone,
        last_elem_type: std::ptr::null_mut(),
        item_count: 0,
        last_ret: 0,
    };
    let proxy = ManagedDelegate {
        ctx: (&raw mut state).cast::<c_void>(),
        invoke: proxy_enum_callback as *const () as *const c_void,
        copy: proxy_copy as *const () as *const c_void,
        dtor: proxy_noop as *const () as *const c_void,
    };

    let ret = unsafe { (fns.orig_enum_managed)(domain_id, collection_obj, &proxy) };

    if is_phone && state.last_ret != 1 && !state.last_elem_type.is_null()
    {
        tile::enumerate(tile::entries(), state.item_count, |index, tile| unsafe {
            call_managed_cb(&state.orig_cb, state.last_elem_type, index, tile.as_row())
        });
    }

    ret
}

static LOGGED_PHONE_PATHS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());

/// Detour for `FUN_1415415b0` (`ManagedUI::ResolvePath`) — logs paths queried on
/// `UiHomeScreenApp` (`0x5af9e133`).
extern "system" fn hook_resolve_managed_path(
    param_1: *mut c_void,
    param_2: *mut c_void,
    param_3: *const c_void,
    param_4: isize,
    param_5: *const c_void,
    param_6: *mut c_void,
) -> u8 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if !param_3.is_null() {
        let arr_ptr = unsafe { *(param_3.cast::<*const u32>()) };
        let arr_len = unsafe { *((param_3.cast::<usize>()).add(1)) };
        if !arr_ptr.is_null() && (2..=16).contains(&arr_len) {
            let h0 = unsafe { *arr_ptr };
            if h0 == H_HOME_APP_C || h0 == H_HOME_APP_L {
                let h1 = unsafe { *arr_ptr.add(1) };
                let h2 = if arr_len >= 3 { unsafe { *arr_ptr.add(2) } } else { 0 };
                let h3 = if arr_len >= 4 { unsafe { *arr_ptr.add(3) } } else { 0 };
                let mut seen = LOGGED_PHONE_PATHS.lock().unwrap_or_else(|e| e.into_inner());
                let key = (h1, h2, h3);
                if seen.len() < 48 && !seen.contains(&key) {
                    seen.push(key);
                    phone_screen::diag_log(&format!(
                        "ResolvePath(UiHomeScreenApp): len={arr_len} [{h0:#010x}, {h1:#010x}, {h2:#010x}, {h3:#010x}] start={param_4}"
                    ));
                }
            }
        }
    }
    unsafe { (fns.orig_resolve_path)(param_1, param_2, param_3, param_4, param_5, param_6) }
}

static LAST_STOCK_APP_ID: AtomicU32 = AtomicU32::new(0);
static LOGGED_LABEL_COPY: AtomicBool = AtomicBool::new(false);
static LOGGED_TEXT_OVERRIDE: AtomicBool = AtomicBool::new(false);
static LOGGED_ICON_STATE: AtomicBool = AtomicBool::new(false);
static LOGGED_ICON_APPLY: AtomicBool = AtomicBool::new(false);
/// Exact `(pos - parent_origin)` margin offset captured from a stock 128x128
/// phone icon (`f32::to_bits` packed into `u64`), so each custom icon matches
/// every stock phone icon's centering bit-for-bit at any resolution/aspect.
static STOCK_ICON_OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ICON_LOCK: Mutex<()> = Mutex::new(());

/// Detour for `FUN_140b853b0` (`UIText::ResolveLocalizedText`).
///
/// Only the focused alternate phone label or the unique app hashes qualify.
fn resolve_label(label_hash: u32, focused: u8) -> Option<&'static tile::Entry> {
    if focused != 0 && focus_rows().matches(label_hash) {
        return tile::focused(focused);
    }
    tile::entries().iter().find(|item| item.label == label_hash)
}

#[test]
fn restricted_camera_does_not_block_launch_or_change_the_selected_app() {
    use tile::{HomeEvent, home_event};
    update_phone_open(true);
    PHONE_APPLIST_REAL_COUNT.store(10, Ordering::Release);
    let observe = |index, id, enabled| {
        let data = [1usize, id, 0, if enabled { 0x100 } else { 0 }];
        let mut row = [1usize, data.as_ptr() as usize];
        unsafe { observe_phone_item(index, row.as_mut_ptr().cast()); }
    };
    for messages_enabled in [true, false] {
        clear_focus_rows();
        observe(0, 0xde4c_1007, messages_enabled);
        observe(2, 0x2558_4db6, false);
        observe(7, 0x5e18_de2b, true);
        observe(9, 0xa4fe_b6f7, true);
        for entry in tile::entries() {
            // Move from Messages to each custom icon, then press A. The old
            // refresh used Camera here, suppressing the native launch event.
            assert_eq!(home_event(0xde4c_1007, true), HomeEvent::Pass);
            assert_eq!(home_event(entry.id, true), HomeEvent::Focus);
            let proxy = choose_focus_proxy().unwrap();
            assert_eq!((proxy.id, proxy.index), (0x5e18_de2b, 7));
            let focus = FOCUSED_CUSTOM_APP.load(Ordering::Acquire);
            assert_eq!(resolve_label(joaat_lower(b"CT_WEATHER"), focus).unwrap().name, entry.name);
            assert_eq!(home_event(HASH_LAUNCH_LOWER, true), HomeEvent::Launched);
            assert_eq!(phone_screen::active_app(), entry.app);
            phone_screen::open_app(PhoneApp::None);
            assert_eq!(home_event(HASH_LAUNCH_LOWER, true), HomeEvent::Pass);
        }
    }
    update_phone_open(false);
    PHONE_APPLIST_REAL_COUNT.store(0, Ordering::Release);
}

#[test]
fn stock_labels_are_restored_when_focus_changes() {
    clear_focus_rows();
    PHONE_APPLIST_REAL_COUNT.store(10, Ordering::Release);
    let texts = joaat_lower(b"CT_TEXTS");
    let camera = joaat_lower(b"CT_CAMERA");
    let mut data = [1usize, 0xde4c_1007, 0, 0x100];
    let mut row = [1usize, data.as_mut_ptr() as usize];
    unsafe { observe_phone_item(4, row.as_mut_ptr().cast()); }
    assert_eq!(focus_rows().choose(0).unwrap().index, 4);
    for entry in tile::entries() {
        assert_eq!(resolve_label(entry.label,0).unwrap().app,entry.app);
        assert_eq!(resolve_label(texts,entry.app as u8).unwrap().app,entry.app);
        assert!(resolve_label(camera,entry.app as u8).is_none());
        assert!(resolve_label(0xbeeffeed,entry.app as u8).is_none());
    }
    assert!(resolve_label(texts,0).is_none());
    update_phone_open(true);
    update_phone_open(false);
    assert!(focus_rows().choose(0).is_none());
    PHONE_APPLIST_REAL_COUNT.store(0, Ordering::Release);
}

extern "system" fn hook_resolve_ui_text(ui_text: *mut c_void, flag: u32) -> *const i8 {
    let Some(fns) = FNS.get() else {
        return std::ptr::null();
    };
    if !ui_text.is_null() {
        // SAFETY: `ui_text + 0x198` is the `u32` GXT2 text label hash (verified in FUN_140b853b0).
        let label_hash = unsafe { *(ui_text.cast::<u8>().add(0x198).cast::<u32>()) };
        let focused = FOCUSED_CUSTOM_APP.load(Ordering::Acquire);
        if let Some(entry) = resolve_label(label_hash, focused) {
            return entry.name.as_ptr();
        }
    }
    unsafe { (fns.orig_resolve_ui_text)(ui_text, flag) }
}

/// Detour for `FUN_1422e80f0` (`ManagedUI::CopyPropToUi`).
extern "system" fn hook_copy_managed_prop(
    src_prop: *mut c_void,
    p2: *mut c_void,
    dst_prop: *mut c_void,
    flags: u32,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    let focused = FOCUSED_CUSTOM_APP.load(Ordering::Acquire);
    if let Some(entry) = tile::focused(focused) && !src_prop.is_null() {
        let override_hash = entry.label;
        let vtbl = unsafe { *(src_prop.cast::<*const usize>()) };
        if !vtbl.is_null() {
            let mut leaf_hash: u32 = 0;
            let get_leaf: unsafe extern "system" fn(*mut c_void, *mut u32) =
                unsafe { std::mem::transmute(*vtbl.add(0x78 / 8)) };
            unsafe { get_leaf(src_prop, &mut leaf_hash) };

            if is_hash(leaf_hash, H_FOCUSED_LABEL_L, H_FOCUSED_LABEL_C) {
                let get_ptr: unsafe extern "system" fn(*mut c_void) -> *mut c_void =
                    unsafe { std::mem::transmute(*vtbl.add(0x50 / 8)) };
                let get_size: unsafe extern "system" fn(*mut c_void) -> usize =
                    unsafe { std::mem::transmute(*vtbl.add(0x58 / 8)) };
                let get_type: unsafe extern "system" fn(*mut c_void) -> u32 =
                    unsafe { std::mem::transmute(*vtbl.add(0x60 / 8)) };
                let src_ptr = unsafe { get_ptr(src_prop) };
                let src_size = unsafe { get_size(src_prop) };
                let src_type = unsafe { get_type(src_prop) };

                if !LOGGED_LABEL_COPY.swap(true, Ordering::Relaxed) {
                    let preview = if !src_ptr.is_null() && src_size >= 4 {
                        unsafe { *(src_ptr.cast::<u32>()) }
                    } else {
                        0
                    };
                    phone_screen::diag_log(&format!(
                        "CopyProp(_appHomeScreenFocusedAppLabel): src_ptr={src_ptr:p} size={src_size} type={src_type} old={preview:#010x} -> {override_hash:#010x}"
                    ));
                }

                if src_size == 4 && !src_ptr.is_null() {
                    let slot = src_ptr.cast::<u32>();
                    let old = unsafe { *slot };
                    unsafe { *slot = override_hash };
                    let ret = unsafe { (fns.orig_copy_managed_prop)(src_prop, p2, dst_prop, flags) };
                    unsafe { *slot = old };
                    return ret;
                }
            }
        }
    }
    unsafe { (fns.orig_copy_managed_prop)(src_prop, p2, dst_prop, flags) }
}

static LOGGED_STOCK_TILED_TEX: AtomicBool = AtomicBool::new(false);

fn dump_grc_texture(label: &str, tex: *mut c_void) {
    if tex.is_null() || !is_readable_ptr(tex as usize, 0x58) {
        phone_screen::diag_log(&format!("{label}: tex={tex:p} (unreadable)"));
        return;
    }
    let words = unsafe { std::slice::from_raw_parts(tex.cast::<u32>(), 0x50 / 4) };
    let gpu_va = unsafe { *(tex.cast::<u8>().add(0x18).cast::<u64>()) };
    let srv_ptr = unsafe { *(tex.cast::<u8>().add(0x28).cast::<*const u32>()) };
    let srv_desc = if !srv_ptr.is_null() && is_readable_ptr(srv_ptr as usize, 0x20) {
        let s = unsafe { std::slice::from_raw_parts(srv_ptr, 8) };
        format!(
            "srv={srv_ptr:p} [{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x}]",
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]
        )
    } else {
        format!("srv={srv_ptr:p}")
    };
    let w = unsafe { *(tex.cast::<u8>().add(0x38).cast::<u16>()) };
    let h = unsafe { *(tex.cast::<u8>().add(0x3a).cast::<u16>()) };
    let depth = unsafe { *(tex.cast::<u8>().add(0x3c).cast::<u16>()) };
    let dim = unsafe { *(tex.cast::<u8>().add(0x3e)) };
    let fmt = unsafe { *(tex.cast::<u8>().add(0x3f)) };
    let swz = unsafe { *(tex.cast::<u8>().add(0x40)) };
    let msaa = unsafe { *(tex.cast::<u8>().add(0x41)) };
    let mips = unsafe { *(tex.cast::<u8>().add(0x42)) };
    phone_screen::diag_log(&format!(
        "{label}: tex={tex:p} {w}x{h}x{depth} dim={dim} fmt={fmt:#x} swz={swz:#x} msaa={msaa} mips={mips} gpu_va={gpu_va:#x} hdr=[{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x}] {srv_desc}",
        words[2], words[3], words[4], words[5], words[6], words[7], words[17], words[18]
    ));
}

#[inline]
fn is_custom_icon_id(tiled_id: u64) -> bool {
    tile::icon(tiled_id).is_some()
}

/// Detour for `FUN_1413b8880` (`UIImage::GetLoadState`).
///
/// Reports `4` ("ready") for custom phone app icons and seeds `app_tile.xml`'s `128x128` icon size if layout
/// left it at `(0x0)`.
extern "system" fn hook_ui_image_get_state(ui_image: *mut c_void) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if !ui_image.is_null() {
        let base = ui_image.cast::<u8>();
        let tiled_id = unsafe { *(base.add(0x198).cast::<u64>()) };
        if is_custom_icon_id(tiled_id) {
            let layout_w = unsafe { *(base.add(0x118).cast::<f32>()) };
            let layout_h = unsafe { *(base.add(0x11c).cast::<f32>()) };
            if layout_w <= 0.0 && layout_h <= 0.0 {
                unsafe {
                    *(base.add(0x118).cast::<f32>()) = 128.0;
                    *(base.add(0x11c).cast::<f32>()) = 128.0;
                }
            }
            if !LOGGED_ICON_STATE.swap(true, Ordering::Relaxed) {
                phone_screen::diag_log(&format!(
                    "UIImage::GetLoadState -> ready(4) for custom tiled_id={tiled_id:#x} layout=({layout_w:.1}x{layout_h:.1})"
                ));
            }
            return 4;
        }
    }
    unsafe { (fns.orig_ui_image_get_state)(ui_image) }
}

/// Detour for `FUN_1422cabb0` (`UIImage::ApplyTexture`).
///
/// For our custom icons, aligns the
/// `UIImage` position to match the stock `128x128` phone icons' `(pos - parent)`
/// margin, pushes the transform via `FUN_140593c00`, and dispatches directly into
/// `FUN_142317320` -> `Scaleform::LoadTiledTexture`.
extern "system" fn hook_ui_image_apply_tex(
    ui_image: *mut c_void,
    sf_obj: *mut c_void,
    txd_hash: u64,
    tex_hash: u32,
    tiled_id: u64,
    flag: u8,
) {
    let Some(fns) = FNS.get() else {
        return;
    };
    if let Some((entry, _)) = tile::icon(tiled_id) && !ui_image.is_null() {
        // The UI can reapply a row copied before the user changed themes.
        // Resolve the current ID before Scaleform looks up its image cache.
        let tiled_id = entry.selected().texture;
        let base = ui_image.cast::<u8>();
        let size = unsafe { *(base.add(0x118).cast::<[f32; 2]>()) };
        let mut parent_origin = [0.0f32; 2];
        unsafe { (fns.ui_get_parent_origin)(ui_image, &mut parent_origin) };
        let mut pos = unsafe { *(base.add(0x120).cast::<[f32; 2]>()) };
        let rel_x = pos[0] - parent_origin[0];
        let rel_y = pos[1] - parent_origin[1];
        let cached = STOCK_ICON_OFFSET.load(Ordering::Acquire);
        let (off_x, off_y) = if cached != 0 {
            (
                f32::from_bits(cached as u32),
                f32::from_bits((cached >> 32) as u32),
            )
        } else if rel_x > 10.0 && rel_y > 10.0 {
            (rel_x * (8.0 / 72.0), rel_y * (8.0 / 72.0))
        } else {
            (rel_x, rel_y)
        };
        pos[0] = parent_origin[0] + off_x;
        pos[1] = parent_origin[1] + off_y;
        unsafe {
            *(base.add(0x120).cast::<[f32; 2]>()) = pos;
            *base.add(0x14c) |= 0x02;
            (fns.ui_sync_transform)(ui_image, sf_obj, 1);
        }
        let has_rect = unsafe { *base.add(0x1a8) } != 0;
        let rect_ptr = if has_rect {
            unsafe { base.add(0x1ac).cast::<c_void>() }
        } else {
            std::ptr::null()
        };
        if !LOGGED_ICON_APPLY.swap(true, Ordering::Relaxed) {
            phone_screen::diag_log(&format!(
                "UIImage::ApplyTexture -> native tiled bind {tiled_id:#x} size=({:.1}x{:.1}) pos=({:.1},{:.1}) parent=({:.1},{:.1}) off=({off_x:.2},{off_y:.2})",
                size[0], size[1], pos[0], pos[1], parent_origin[0], parent_origin[1]
            ));
        }
        unsafe {
            (fns.apply_sf_tiled_tex)(
                sf_obj,
                tiled_id,
                &size,
                rect_ptr,
                u8::from(flag == 2),
            );
            (fns.ui_image_clear_pending)(ui_image);
            *base.add(0x1a2) = 1;
        }
        return;
    }
    if tiled_id != 0 && !ui_image.is_null() && STOCK_ICON_OFFSET.load(Ordering::Relaxed) == 0 {
        let base = ui_image.cast::<u8>();
        let size = unsafe { *(base.add(0x118).cast::<[f32; 2]>()) };
        if (size[0] - 128.0).abs() < 0.5 && (size[1] - 128.0).abs() < 0.5 {
            let pos = unsafe { *(base.add(0x120).cast::<[f32; 2]>()) };
            let mut parent_origin = [0.0f32; 2];
            unsafe { (fns.ui_get_parent_origin)(ui_image, &mut parent_origin) };
            let off_x = pos[0] - parent_origin[0];
            let off_y = pos[1] - parent_origin[1];
            if off_x > 0.5 && off_x < 20.0 && off_y > 0.5 && off_y < 20.0 {
                let packed = (off_x.to_bits() as u64) | ((off_y.to_bits() as u64) << 32);
                STOCK_ICON_OFFSET.store(packed, Ordering::Release);
                phone_screen::diag_log(&format!(
                    "UIImage::ApplyTexture(stock {tiled_id:#018x}) -> cached 128x128 icon margin off=({off_x:.2},{off_y:.2})"
                ));
            }
        }
    }
    unsafe { (fns.orig_ui_image_apply_tex)(ui_image, sf_obj, txd_hash, tex_hash, tiled_id, flag) };
}

/// Lazily creates a 256x256 `DXGI_FORMAT_R8G8B8A8_UNORM` `grcTexture` holding
/// one immutable icon variant. The same ID always serves the same pixels.
fn get_or_create_custom_icon_texture(fns: &TitleFns, tiled_id: u64) -> *mut c_void {
    let Some((entry, icon)) = tile::icon(tiled_id) else { return std::ptr::null_mut(); };
    let slot = &icon.texture_ptr;
    let existing = slot.load(Ordering::Acquire);
    if existing != 0 {
        return existing as *mut c_void;
    }
    let _guard = ICON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let existing = slot.load(Ordering::Acquire);
    if existing != 0 {
        return existing as *mut c_void;
    }

    let tex = create_rgba_texture(fns, icon.pixels, 256, entry.name.to_str().unwrap_or("Phone"));
    if !tex.is_null() {
        slot.store(tex as usize, Ordering::Release);
    }
    tex
}

/// A `size` square `R8G8B8A8_UNORM` `grcTexture` of `pixels` (which must
/// outlive it).
fn create_rgba_texture(fns: &TitleFns, pixels: &'static [u8], size: u16, label: &str) -> *mut c_void {
    let mut desc = [0u8; 16];
    let zero16 = [0u8; 16];
    let init_data = TexInitData {
        src_linear_pixels: pixels.as_ptr(),
        _reserved: 0,
        gpu_mem: std::ptr::null_mut(),
        gpu_mem_size: 0,
        pad0: 0,
        pad1: 0,
        pad2: [0u8; 3],
    };

    unsafe {
        (fns.init_texture_desc)(
            &mut desc,
            0x1c,
            size,
            size,
            1,
            0,
            0xff,
            1,
            1,
        );
    }
    let tex = unsafe {
        (fns.create_texture_resource)(
            0,
            &desc,
            1,
            2,
            &init_data,
            8,
            0,
            &zero16,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    dump_grc_texture(&format!("{label} grcTexture"), tex);
    tex
}

/// Detour for `FUN_144037a10` (`Scaleform::LoadTiledTexture`).
///
/// Serves the installed players' `grcTexture`s through the exact
/// same `LoadTiledTexture` -> `CreateGfxImage` pipeline used by stock phone icons.
extern "system" fn hook_load_tiled_texture(
    loader: *mut c_void,
    req: *mut c_void,
    tiled_id: u64,
    rect: *const [f32; 4],
) -> *mut c_void {
    let Some(fns) = FNS.get() else {
        return std::ptr::null_mut();
    };
    if is_custom_icon_id(tiled_id) && !loader.is_null() && !req.is_null() && !rect.is_null() {
        let tex = get_or_create_custom_icon_texture(fns, tiled_id);
        if !tex.is_null() {
            let gfx_mgr = unsafe { *(loader.cast::<u8>().add(0x18).cast::<*mut c_void>()) };
            let flags = unsafe { *(req.cast::<u8>().add(0x10).cast::<u32>()) };
            let local_rect = unsafe { *rect };
            let img = unsafe {
                (fns.create_gfx_image)(
                    gfx_mgr,
                    tex,
                    0,
                    flags,
                    0x3f_ffff,
                    std::ptr::null_mut(),
                    &local_rect,
                )
            };
            phone_screen::diag_log(&format!(
                "Scaleform::LoadTiledTexture({tiled_id:#x}) -> flags={flags:#x} GFxImage={img:p}"
            ));
            return img;
        }
    }
    let ret = unsafe { (fns.orig_load_tiled_texture)(loader, req, tiled_id, rect) };
    if crate::d3d::ui_logging() {
        let r = if rect.is_null() { [0.0; 4] } else { unsafe { *rect } };
        phone_screen::diag_log(&format!("UI LOG: LoadTiledTexture({tiled_id:#018x}) rect={r:?} -> {ret:p}"));
    }
    if !ret.is_null() && !LOGGED_STOCK_TILED_TEX.swap(true, Ordering::Relaxed) {
        let flags = if !req.is_null() {
            unsafe { *(req.cast::<u8>().add(0x10).cast::<u32>()) }
        } else {
            0
        };
        let r = if !rect.is_null() {
            unsafe { *rect }
        } else {
            [0.0; 4]
        };
        // `GFxImage + 0x10` -> `GFxTexture*`; `GFxTexture + 0x60` -> `planes*`; `*planes` -> `grcTexture*`.
        let stock_tex = if is_readable_ptr(ret as usize, 0x20) {
            let gfx_tex = unsafe { *(ret.cast::<u8>().add(0x10).cast::<*const u8>()) };
            if !gfx_tex.is_null() && is_readable_ptr(gfx_tex as usize, 0x68) {
                let planes = unsafe { *(gfx_tex.add(0x60).cast::<*const *mut c_void>()) };
                if !planes.is_null() && is_readable_ptr(planes as usize, 8) {
                    unsafe { *planes }
                } else {
                    std::ptr::null_mut()
                }
            } else {
                std::ptr::null_mut()
            }
        } else {
            std::ptr::null_mut()
        };
        phone_screen::diag_log(&format!(
            "Scaleform::LoadTiledTexture(stock {tiled_id:#018x}) -> flags={flags:#x} rect={r:?} GFxImage={ret:p}"
        ));
        dump_grc_texture("Stock phone icon grcTexture", stock_tex);
    }
    ret
}
