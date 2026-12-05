//! Readout provider for the public Chaos Core Cube host extension.

use core::{ffi::c_void, mem, ptr};

use crate::{sample, Sample};

type ReadResource = unsafe extern "C" fn(u32, *mut u8, u32) -> i32;
type Sampler = unsafe extern "C" fn(ReadResource, *mut Sample) -> i32;

#[repr(C)]
struct ResourceHost {
    size: u32,
    abi: u32,
    owner: u32,
    open_page: extern "C" fn(u32, u32) -> i32,
    redraw: extern "C" fn(u32),
    register_resource_sampler: Option<extern "C" fn(u32, Option<Sampler>) -> i32>,
}

#[repr(C)]
struct Descriptor {
    size: u32,
    magic: u32,
    abi: u32,
    id: &'static u8,
    page_count: u32,
    activate: unsafe extern "C" fn(*const c_void) -> i32,
    deactivate: extern "C" fn() -> i32,
    title: Option<unsafe extern "C" fn(u32) -> *const u8>,
    render: Option<unsafe extern "C" fn(u32, *const c_void) -> i32>,
    event: Option<unsafe extern "C" fn(u32, u32) -> i32>,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(mem::size_of::<Descriptor>() == 40);
    assert!(mem::size_of::<ResourceHost>() == 24);
    assert!(mem::size_of::<Sample>() == 20);
};

#[used]
#[no_mangle]
static cube_plugin: Descriptor = Descriptor {
    size: mem::size_of::<Descriptor>() as u32,
    magic: u32::from_le_bytes(*b"CBA1"),
    abi: 1,
    id: &b"resource_monitor\0"[0],
    page_count: 1 << 30,
    activate,
    deactivate,
    title: None,
    render: None,
    event: None,
};

unsafe extern "C" fn activate(host: *const c_void) -> i32 {
    let header = host.cast::<[u32; 2]>();
    if header.is_null() || !header.is_aligned() {
        return -22;
    }
    let [size, abi] = header.read();
    if abi != 1 || size < mem::size_of::<ResourceHost>() as u32 {
        return -71;
    }
    let host = &*host.cast::<ResourceHost>();
    let Some(register) = host.register_resource_sampler else { return -71; };
    register(host.owner, Some(collect))
}

extern "C" fn deactivate() -> i32 {
    0
}

unsafe extern "C" fn collect(read: ReadResource, output: *mut Sample) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return -22;
    }
    let data = sample(|metric, buffer| read(metric as u32, buffer.as_mut_ptr(), buffer.len() as u32));
    ptr::write(output, data);
    0
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
