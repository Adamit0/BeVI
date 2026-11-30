//! Host FidelityFX upscaling, adapted from Marvisak/VIctory PR #2751
//! (GPL-3.0-or-later), as the sibling GPL-3 fork has it in
//! `crates/victory-hle/src/modules/fidelityfx/pc.rs` (the newest provider
//! choice, pr3857). Enabled explicitly and independent of DLSS; upscaling
//! only.

use super::*;
use std::ffi::CStr;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

const UPSCALER_DLL: &str = "amd_fidelityfx_upscaler_dx12.dll";
/// The PC FSR DLL's signer.
const AMD: &str = "Advanced Micro Devices";
const GET_VERSIONS: u64 = 4;
/// `ffxOverrideVersion`: a header and the provider's id, in a creation chain.
const OVERRIDE_VERSION: u64 = 5;
/// `ffxQueryGetProviderVersion`: the provider a context was made with.
const GET_PROVIDER_VERSION: u64 = 6;
const QUERY_MEMORY_USAGE: u64 = 0x1_0009;
const NO_PROVIDER: u32 = 4;

#[repr(C)]
struct Versions {
    header: Header,
    effect: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const std::ffi::c_char,
}

#[repr(C)]
struct Override {
    header: Header,
    id: u64,
}

#[repr(C)]
struct ProviderVersion {
    header: Header,
    id: u64,
    name: *const std::ffi::c_char,
}

const _: () = {
    assert!(size_of::<Versions>() == 56);
    assert!(size_of::<Override>() == 24);
    assert!(size_of::<ProviderVersion>() == 32);
};

/// The newest of the upscaler versions the SDK offers for the device (FSR 4
/// where it offers it, else the newest FSR 3.1; the older PR #1236's
/// `fsr_upscale` picked the same), by the numbers in their names; the index
/// into `offered`.
fn newest(offered: &[(u64, String)]) -> Option<usize> {
    let key = |name: &str| -> Vec<u32> {
        name.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
    };
    offered.iter().enumerate().filter(|(_, (id, _))| *id != 0).max_by(|a, b| key(&a.1.1).cmp(&key(&b.1.1))).map(|(i, _)| i)
}

#[repr(C)]
struct Backend {
    header: Header,
    device: *mut c_void,
}

struct Module(usize);
impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: one owned reference from LoadLibraryExW.
        unsafe { FreeLibrary(self.0 as _) };
    }
}

struct Api {
    _library: Module,
    create: Create,
    destroy: Destroy,
    configure: Call,
    query: Call,
    dispatch: Call,
    device: usize,
    /// The provider asked for at creation ([`newest`]): its id and name.
    /// `None`: the SDK's own choice (no names were given).
    provider: Option<(u64, String)>,
}

static API: OnceLock<Api> = OnceLock::new();

struct Context {
    handle: Mutex<usize>,
    created: Created,
}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(api) = API.get() {
            let handle = *self.handle.get_mut().unwrap_or_else(|e| e.into_inner());
            let mut handle = handle as *mut c_void;
            // SAFETY: the title and any queued recording have released their reference.
            unsafe { (api.destroy)(&mut handle, null()) };
        }
    }
}

static CONTEXTS: Mutex<Option<HashMap<usize, Arc<Context>>>> = Mutex::new(None);

pub(super) fn init(dir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let path = std::path::absolute(dir.join(UPSCALER_DLL)).map_err(|e| e.to_string())?;
    if !path.is_file() {
        return Err(format!("no {UPSCALER_DLL} in {} (VICTORY_FSR_DIR)", dir.display()));
    }
    // The PC FSR DLL must be AMD's; the open handle keeps that file the one
    // loaded below.
    let _checked = streamline::verify_signature(&path, AMD)?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a signed DLL, named by absolute path and resolved from its directory and System32.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let library = Module(module as usize);
    let export = |name: &CStr| {
        // SAFETY: valid module and a nul-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const ())
            .ok_or_else(|| format!("missing {}", name.to_string_lossy()))
    };
    let device = streamline::host_upscale_device().ok_or("no host D3D12 device")?;
    let device_ptr = device as *mut c_void;
    // SAFETY: these are the signed SDK's published entry points.
    let mut api = unsafe {
        Api {
            _library: library,
            create: std::mem::transmute::<*const (), Create>(export(c"ffxCreateContext")?),
            destroy: std::mem::transmute::<*const (), Destroy>(export(c"ffxDestroyContext")?),
            configure: std::mem::transmute::<*const (), Call>(export(c"ffxConfigure")?),
            query: std::mem::transmute::<*const (), Call>(export(c"ffxQuery")?),
            dispatch: std::mem::transmute::<*const (), Call>(export(c"ffxDispatch")?),
            device,
            provider: None,
        }
    };
    let mut count = 0;
    let mut versions = Versions {
        header: Header {
            kind: GET_VERSIONS,
            next: null_mut(),
        },
        effect: CREATE_UPSCALE,
        device: device_ptr,
        count: &mut count,
        ids: null_mut(),
        names: null_mut(),
    };
    // SAFETY: a null context enumerates providers for the live device.
    if unsafe { (api.query)(null_mut(), &mut versions.header) } != OK || count == 0 {
        return Err("the selected device exposes no PC FidelityFX upscaler".to_owned());
    }
    // Their ids and names, asked again with room for them.
    let mut offered = Vec::new();
    if count <= 64 {
        let mut ids = vec![0u64; count as usize];
        let mut names = vec![null::<std::ffi::c_char>(); count as usize];
        versions.ids = ids.as_mut_ptr();
        versions.names = names.as_mut_ptr();
        // SAFETY: both arrays have room for the `count` the first query gave.
        let code = unsafe { (api.query)(null_mut(), &mut versions.header) };
        if code == OK && count as usize <= ids.len() {
            offered = ids
                .into_iter()
                .zip(names)
                .take(count as usize)
                .filter(|(_, name)| !name.is_null())
                // SAFETY: the SDK's static, nul-terminated version names.
                .map(|(id, name)| (id, unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()))
                .collect();
        }
    }
    api.provider = newest(&offered).map(|i| offered[i].clone());
    let picked = api.provider.as_ref().map(|(_, name)| name.clone());
    tracing::info!(
        count,
        versions = ?offered,
        picked = picked.as_deref().unwrap_or("the SDK's default (no names given)"),
        dll = %path.display(),
        "PC FidelityFX upscaling available (versions offered on this device: id, name)"
    );
    streamline::host_upscaler_is(picked.as_deref().unwrap_or("(SDK DEFAULT)"));
    let _ = API.set(api);
    Ok(())
}

pub(super) fn active() -> bool {
    API.get().is_some()
}

pub(super) fn create(
    context: *mut *mut c_void,
    mut asked: CreateUpscale,
    memory: *const c_void,
) -> u32 {
    let Some(api) = API.get() else {
        return NO_PROVIDER;
    };
    if context.is_null() {
        return PARAMETER;
    }
    let mut backend = Backend {
        header: Header {
            kind: 2,
            next: asked.header.next,
        },
        device: api.device as *mut c_void,
    };
    // SAFETY: the immediate extension, when present, is the title's borrowed descriptor.
    if let Some(extension) = unsafe { asked.header.next.as_ref() }
        && extension.kind == 0x100_0002
    {
        backend.header.next = extension.next;
    }
    let rest = backend.header.next;
    asked.header.next = &raw mut backend.header;
    // The provider picked at the check ([`newest`]) is asked for by its id; if the SDK
    // refuses a context of it, it is made again with the SDK's own choice.
    let mut chosen = Override {
        header: Header {
            kind: OVERRIDE_VERSION,
            next: rest,
        },
        id: api.provider.as_ref().map_or(0, |(id, _)| *id),
    };
    // The SDK reads `backend` through the chain's pointer (`asked.header.next`), which the
    // compiler does not see as a read of what is assigned here.
    #[allow(unused_assignments)]
    let preferred = if chosen.id != 0 {
        backend.header.next = &raw mut chosen.header;
        // SAFETY: the SDK sees a DX12 backend, the provider asked for and the context
        // output for this call; every description lives through it.
        let code = unsafe { (api.create)(context, &mut asked.header, memory) };
        if code != OK {
            tracing::warn!(code, provider = api.provider.as_ref().map_or("", |(_, n)| n.as_str()),
                "PC FidelityFX: the newest upscaler offered refused this context; the SDK's own choice is tried");
        }
        backend.header.next = rest;
        Some(code)
    } else {
        None
    };
    let code = match preferred {
        Some(OK) => OK,
        // SAFETY: the SDK sees a DX12 backend and the context output for this call.
        _ => unsafe { (api.create)(context, &mut asked.header, memory) },
    };
    if code != OK || context.is_null() {
        tracing::warn!(code, render = ?asked.max_render, output = ?asked.max_output, "PC FidelityFX context creation failed");
        return code;
    }
    // SAFETY: successful creation initialized the output slot.
    let handle = unsafe { *context } as usize;
    if handle == 0 {
        return NO_PROVIDER;
    }
    // The provider the context was made with, as the SDK names it (FSR 4 on RDNA 4, FSR 3.1
    // elsewhere): the log is the only place that says (as RB-404/VIctory-NVIDIA-AMD 0061fa29).
    let mut made = ProviderVersion {
        header: Header {
            kind: GET_PROVIDER_VERSION,
            next: null_mut(),
        },
        id: 0,
        name: null(),
    };
    let mut slot = handle as *mut c_void;
    // SAFETY: a provider query on the context just made, into a writable description.
    let provider = if unsafe { (api.query)(&mut slot, (&raw mut made).cast()) } == OK && !made.name.is_null() {
        // SAFETY: the SDK's static, nul-terminated version name.
        Some(unsafe { CStr::from_ptr(made.name) }.to_string_lossy().into_owned())
    } else {
        None
    };
    if let Some(name) = &provider {
        streamline::host_upscaler_is(name);
    }
    let created = Created {
        flags: asked.flags,
        max_render: asked.max_render,
        max_output: asked.max_output,
        clamped: false,
    };
    CONTEXTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            handle,
            Arc::new(Context {
                handle: Mutex::new(handle),
                created,
            }),
        );
    tracing::info!(
        render = ?asked.max_render,
        output = ?asked.max_output,
        provider = provider.as_deref().unwrap_or("?"),
        provider_id = format_args!("{:#x}", made.id),
        "PC FidelityFX upscaler created"
    );
    OK
}

fn get(slot: *mut *mut c_void) -> Option<(usize, Arc<Context>)> {
    // SAFETY: the title supplies the shared context slot. A null slot means no context.
    let key = unsafe { *slot.as_ref()? } as usize;
    let contexts = CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
    Some((key, contexts.as_ref()?.get(&key)?.clone()))
}

pub(super) fn destroy(slot: *mut *mut c_void) -> Option<u32> {
    let (key, context) = get(slot)?;
    streamline::finish_host_upscale();
    CONTEXTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()?
        .remove(&key);
    drop(context);
    // SAFETY: the title owns a writable context slot, as required by the destroy ABI.
    unsafe { *slot = null_mut() };
    Some(OK)
}

pub(super) fn call(slot: *mut *mut c_void, desc: *mut Header, query: bool) -> Option<u32> {
    let api = API.get()?;
    let (_, context) = get(slot)?;
    // Device queries use Xbox device pointers and are handled by the original
    // loader. A context the PC library owns must not be given to it, so such
    // a query is refused here instead.
    if query
        && unsafe { desc.as_ref() }
            .is_some_and(|header| matches!(header.kind, GET_VERSIONS | QUERY_MEMORY_USAGE))
    {
        return Some(PARAMETER);
    }
    let handle = context.handle.lock().unwrap_or_else(|e| e.into_inner());
    let mut handle = *handle as *mut c_void;
    let call = if query { api.query } else { api.configure };
    // SAFETY: the description is borrowed for this call and the PC context is live.
    Some(unsafe { call(&mut handle, desc) })
}

struct Dispatch(DispatchUpscale);

// The title command list and textures travel separately as Upscale IDs.
// Before queuing, the header chain was checked empty and these fields
// are cleared. Recording installs the corresponding host references.
unsafe impl Send for Dispatch {}

impl Dispatch {
    fn record(
        mut self,
        api: &Api,
        context: &Context,
        list: *mut c_void,
        textures: [*mut c_void; 7],
    ) -> bool {
        self.0.list = list;
        for (desc, texture) in self.0.resources.iter_mut().zip(textures) {
            desc.resource = texture;
        }
        let handle = context.handle.lock().unwrap_or_else(|e| e.into_inner());
        let mut handle = *handle as *mut c_void;
        // SAFETY: the descriptors contain live host resources, and the PC context is retained.
        let code = unsafe { (api.dispatch)(&mut handle, &mut self.0.header) };
        if code == OK {
            once!(info, render = ?self.0.render_size, output = ?self.0.upscale_size,
                "PC FidelityFX recorded its first host upscale");
        } else {
            once!(warn, code, "PC FidelityFX refused a host upscale dispatch");
        }
        code == OK
    }
}

pub(super) fn dispatch(slot: *mut *mut c_void, desc: *mut Header) -> Option<u32> {
    let api = API.get()?;
    let (key, context) = get(slot)?;
    // The upscale dispatch is found the same way the creation description is;
    // a lone one is the PC upscaler's, while one with a next runs a plain
    // upscaling at its place.
    let Some(header) = find(desc, DISPATCH_UPSCALE) else {
        // The context is the PC library's: the title's own function must not
        // be given it.
        return Some(PARAMETER);
    };
    // SAFETY: the found descriptor type begins with DispatchUpscale.
    let mut desc = unsafe { header.cast::<DispatchUpscale>().read() };
    let up = upscale(&desc, &context.created, key);
    if !desc.header.next.is_null() {
        // The PC upscaler takes a lone description; a plain upscaling can
        // still run at its place.
        victory_gpu::upscale_fallback::upscale(&up);
        return Some(OK);
    }
    desc.list = null_mut();
    for resource in &mut desc.resources {
        resource.resource = null_mut();
    }
    let dispatch = Dispatch(desc);
    let queued = streamline::record_host_upscale(up, move |list, textures| {
        dispatch.record(api, &context, list, textures)
    });
    if !queued {
        // A texture was in a state the PC upscaler cannot take: a plain
        // upscaling at the dispatch's place keeps the picture moving.
        victory_gpu::upscale_fallback::upscale(&up);
    }
    Some(OK)
}

#[cfg(test)]
mod tests {
    use super::newest;

    fn offered(names: &[&str]) -> Vec<(u64, String)> {
        names.iter().enumerate().map(|(i, n)| (i as u64 + 1, (*n).to_owned())).collect()
    }

    /// FSR 4 where it is offered (the newest), else the newest FSR 3.1, by
    /// the numbers of the names, not their spelling.
    #[test]
    fn the_newest_upscaler_offered_is_picked() {
        assert_eq!(newest(&offered(&["3.1.5", "4.0.2", "3.1.4"])), Some(1));
        assert_eq!(newest(&offered(&["3.1.3", "3.1.4", "3.1.5"])), Some(2));
        assert_eq!(newest(&offered(&["3.1.10", "3.1.9"])), Some(0));
        assert_eq!(newest(&offered(&["4.0.3", "4.1.2 (ML)", "3.1.5"])), Some(1));
        assert_eq!(newest(&[]), None);
        // An id of 0 is no provider to ask for.
        assert_eq!(newest(&[(0, "4.0.0".to_owned()), (7, "3.1.5".to_owned())]), Some(1));
    }
}
