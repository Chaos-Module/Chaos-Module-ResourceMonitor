//! NuttX procfs resource sampling through the host file API (Apache-2.0).
//! No firmware addresses or private memory layouts are used by this module.
#![no_std]

#[cfg(feature = "cube")]
mod cube;

#[cfg(feature = "manual-home")]
pub use cube::{activate, deactivate};

#[cfg(not(feature = "cube"))]
extern "C" {
    fn chaos_fs_read(path: *const u8, out: *mut u8, cap: u32) -> i32;
    /// CPU in tenths of a percent; capacities in KiB. Each unavailable metric
    /// is invalidated independently (-1 for CPU, zero total for capacities).
    fn chaos_resource_publish_v1(cpu_tenths: i32, memory_used: u32, memory_total: u32,
        storage_used: u32, storage_total: u32);
}

#[cfg(not(feature = "cube"))]
const CPU: &[u8] = b"/proc/cpuload\0";
#[cfg(not(feature = "cube"))]
const MEMORY: &[u8] = b"/proc/meminfo\0";
#[cfg(not(feature = "cube"))]
const STORAGE: &[u8] = b"/proc/fs/usage\0";

#[cfg(not(feature = "cube"))]
#[no_mangle]
pub extern "C" fn chaos_module_init() {
    unsafe { chaos_resource_publish_v1(-1, 0, 0, 0, 0); }
}

fn tokens(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(u8::is_ascii_whitespace).filter(|token| !token.is_empty())
}

fn decimal(token: &[u8]) -> Option<u32> {
    if token.is_empty() { return None; }
    token.iter().try_fold(0u32, |value, &c| {
        if !c.is_ascii_digit() { return None; }
        value.checked_mul(10)?.checked_add(u32::from(c - b'0'))
    })
}

// The kernel has already sampled the busy ratio. Do not apply Linux jiffy
// arithmetic or subtract it from 100 a second time.
fn cpu_tenths(bytes: &[u8]) -> Option<u32> {
    let mut sum = 0u32;
    let mut count = 0;
    for line in bytes.split(|&c| c == b'\n') {
        let mut fields = tokens(line);
        let Some(field) = fields.next() else { continue; };
        if fields.next().is_some() { return None; }
        let value = field.strip_suffix(b"%")?;
        let mut parts = value.split(|&c| c == b'.');
        let whole = decimal(parts.next()?)?;
        let fractional = match parts.next() {
            Some(digit) if digit.len() == 1 => decimal(digit)?,
            Some(_) => return None,
            None => 0,
        };
        if parts.next().is_some() { return None; }
        let value = whole.checked_mul(10)?.checked_add(fractional)?;
        if value > 1000 { return None; }
        sum = sum.checked_add(value)?;
        count += 1;
    }
    if count == 0 { None } else { Some(sum / count) }
}

// Some NuttX builds replace "largest" with two high-water columns.
// Require their exact header so an extra field on a legacy row is rejected.
fn memory_kib(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut high_water = false;
    for line in bytes.split(|&c| c == b'\n') {
        let mut fields = tokens(line);
        let Some(first) = fields.next() else { continue; };
        if first == b"total" {
            high_water = fields.eq([b"used".as_slice(), b"free", b"maxused", b"maxfree", b"nused", b"nfree"]);
            continue;
        }
        let name_first = first == b"Umem:";
        if !name_first && tokens(line).last() != Some(b"Umem".as_slice()) { continue; }
        let total = decimal(if name_first { fields.next()? } else { first })?;
        let used = decimal(fields.next()?)?;
        let free = decimal(fields.next()?)?;
        let remaining_columns = if name_first && !high_water { 3 } else { 4 };
        for _ in 0..remaining_columns { decimal(fields.next()?)?; }
        if (!name_first && fields.next() != Some(b"Umem".as_slice())) || fields.next().is_some()
            || total < 1024 || used > total || free > total { return None; }
        return Some((used / 1024, total / 1024));
    }
    None
}

fn size_kib(token: &[u8]) -> Option<u32> {
    let (&last, _) = token.split_last()?;
    let (number, unit) = if last.is_ascii_alphabetic() {
        (&token[..token.len() - 1], last.to_ascii_uppercase())
    } else { (token, b'B') };
    let mut parts = number.split(|&c| c == b'.');
    let whole = decimal(parts.next()?)?;
    let fraction = parts.next();
    if parts.next().is_some() { return None; }
    let (fraction, divisor) = match fraction {
        Some(digits) if (1..=3).contains(&digits.len()) =>
            (decimal(digits)?, 10u32.pow(digits.len() as u32)),
        Some(_) => return None,
        None => (0, 1),
    };
    let multiplier: u32 = match unit {
        b'B' => return Some(whole / 1024),
        b'K' => 1, b'M' => 1024, b'G' => 1024 * 1024, b'T' => 1024 * 1024 * 1024,
        _ => return None,
    };
    // Split before multiplying to avoid u64 division/runtime dependencies.
    let partial = (multiplier / divisor).checked_mul(fraction)?
        .checked_add((multiplier % divisor) * fraction / divisor)?;
    whole.checked_mul(multiplier)?.checked_add(partial)
}

fn storage_kib(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut root = None;
    for line in bytes.split(|&c| c == b'\n') {
        let mut fields = tokens(line);
        let Some(_filesystem) = fields.next() else { continue; };
        let (Some(total), Some(used), Some(available), Some(mount)) =
            (fields.next(), fields.next(), fields.next(), fields.next()) else { continue; };
        if fields.next().is_some() || (mount != b"/data" && mount != b"/") { continue; }
        let total = size_kib(total)?;
        let used = size_kib(used)?;
        let available = size_kib(available)?;
        if total == 0 || used > total || available > total { return None; }
        let usage = (used, total);
        if mount == b"/data" { return Some(usage); }
        root = Some(usage);
    }
    root
}

#[cfg(not(feature="cube"))]
#[derive(Clone, Copy)]
#[repr(u32)]
enum Metric {
    Cpu = 1,
    Memory = 2,
    Storage = 3,
}

#[cfg(not(feature="cube"))]
#[derive(Clone, Copy)]
#[repr(C)]
struct Sample {
    cpu_tenths: i32,
    memory_used_kib: u32,
    memory_total_kib: u32,
    storage_used_kib: u32,
    storage_total_kib: u32,
}

#[cfg(not(feature="cube"))]
fn available_bytes(buffer: &[u8], length: i32) -> Option<&[u8]> {
    // A full buffer may have cut a row. Never treat truncated procfs as a sample.
    if length <= 0 || length as usize >= buffer.len() { return None; }
    Some(&buffer[..length as usize])
}

#[cfg(not(feature="cube"))]
fn sample(mut read: impl FnMut(Metric, &mut [u8]) -> i32) -> Sample {
    let mut buffer = [0u8; 1024];
    let cpu_buffer = &mut buffer[..64];
    let length = read(Metric::Cpu, cpu_buffer);
    let cpu_tenths = available_bytes(cpu_buffer, length)
        .and_then(cpu_tenths)
        .map(|value| value as i32)
        .unwrap_or(-1);
    let length = read(Metric::Memory, &mut buffer);
    let (memory_used_kib, memory_total_kib) =
        available_bytes(&buffer, length).and_then(memory_kib).unwrap_or((0, 0));
    let length = read(Metric::Storage, &mut buffer);
    let (storage_used_kib, storage_total_kib) =
        available_bytes(&buffer, length).and_then(storage_kib).unwrap_or((0, 0));
    Sample { cpu_tenths, memory_used_kib, memory_total_kib, storage_used_kib, storage_total_kib }
}

#[cfg(not(feature = "cube"))]
#[no_mangle]
pub extern "C" fn chaos_module_tick() {
    let data = sample(|metric, buffer| {
        let path = match metric {
            Metric::Cpu => CPU,
            Metric::Memory => MEMORY,
            Metric::Storage => STORAGE,
        };
        unsafe { chaos_fs_read(path.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) }
    });
    unsafe {
        chaos_resource_publish_v1(
            data.cpu_tenths, data.memory_used_kib, data.memory_total_kib,
            data.storage_used_kib, data.storage_total_kib,
        );
    }
}

#[cfg(all(test, not(feature = "cube")))]
extern crate std;
#[cfg(all(test, not(feature = "cube")))]
mod tests {
    use super::*;
    use std::{vec::Vec, sync::Mutex};
    static STATE: Mutex<(u8, Vec<(i32, u32, u32, u32, u32)>)> = Mutex::new((0, Vec::new()));

    #[no_mangle]
    unsafe extern "C" fn chaos_fs_read(path: *const u8, out: *mut u8, cap: u32) -> i32 {
        let sample = STATE.lock().unwrap().0;
        if sample == 2 { return -1; }
        let path = core::ffi::CStr::from_ptr(path.cast()).to_bytes();
        let data: &[u8] = match path {
            b"/proc/cpuload" => b" 67.5%\n",
            b"/proc/meminfo" => match sample {
                1 => b"        Kmem:    1048576     262144     786432     131072     20      8\n        Umem:   16777216    6291456   10485760    4194304     10      4\n",
                3 => b"        Umem:   16777216        bad   10485760    4194304     10      4\n",
                _ => b"total used free other heaps\n4096 3072 1024 0 0 0 0 Kmem\n8192 2048 6144 0 0 0 0 Umem\n",
            },
            b"/proc/fs/usage" => b"  Filesystem Size Used Available Mounted on\n  littlefs 128M 48M 80M /data\n",
            _ => panic!("unexpected resource path"),
        };
        assert!(data.len() < cap as usize);
        core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
        data.len() as i32
    }
    #[no_mangle]
    extern "C" fn chaos_resource_publish_v1(cpu: i32, mu: u32, mt: u32, su: u32, st: u32) {
        STATE.lock().unwrap().1.push((cpu, mu, mt, su, st));
    }

    #[test]
    fn first_tick_has_three_real_metrics_and_failures_invalidate_them() {
        chaos_module_init();
        chaos_module_tick();
        assert_eq!(STATE.lock().unwrap().1.last(), Some(&(675, 2, 8, 48*1024, 128*1024)));
        STATE.lock().unwrap().0 = 1;
        chaos_module_tick();
        assert_eq!(STATE.lock().unwrap().1.last(), Some(&(675, 6*1024, 16*1024, 48*1024, 128*1024)));
        STATE.lock().unwrap().0 = 3;
        chaos_module_tick();
        assert_eq!(STATE.lock().unwrap().1.last(), Some(&(675, 0, 0, 48*1024, 128*1024)));
        STATE.lock().unwrap().0 = 2;
        chaos_module_tick();
        assert_eq!(STATE.lock().unwrap().1.last(), Some(&(-1, 0, 0, 0, 0)));
    }
    #[test]
    fn percent_is_already_busy_and_retains_its_decimal() {
        assert_eq!(cpu_tenths(b" 0.0%\n"), Some(0));
        assert_eq!(cpu_tenths(b"100.0%\n"), Some(1000));
        assert_eq!(cpu_tenths(b"25.5%\n75.5%\n"), Some(505));
        for data in [b"101.0%".as_slice(), b"foo", b"67.55%", b"", b"67.0% extra"] {
            assert_eq!(cpu_tenths(data), None);
        }
    }
    #[test]
    fn user_heap_is_selected_by_exact_name_and_bytes_are_converted() {
        assert_eq!(memory_kib(b"9000 8000 1000 0 0 0 0 Kmem\n8192 2048 6144 1 2 3 4 Umem\n"), Some((2,8)));
        for data in [b"8192 2048 6144 OtherUmem".as_slice(), b"8192 9000 0 0 0 0 0 Umem",
            b"8192 bad 0 0 0 0 0 Umem", b"MemTotal: 8192 kB\nMemFree: 6144 kB", b"8192 2048 6144 Umem"] {
            assert_eq!(memory_kib(data), None);
        }
    }
    #[test]
    fn name_first_heap_schema_selects_only_user_bytes() {
        let sample = b"                    total       used       free    largest  nused  nfree\n        Kmem:    1048576     262144     786432     131072     20      8\n        Umem:   16777216    6291456   10485760    4194304     10      4\n   img_cache:   13631488    8388608    5242880    1048576     12      2\n";
        assert_eq!(memory_kib(sample), Some((6144, 16384)));
        assert_eq!(memory_kib(b"\tUmem:\t8193 2049 6144 1024 2 1\r\n"), Some((2, 8)));
        assert_eq!(memory_kib(b"Umem: 8192 0 8192 8192 0 1\n"), Some((0, 8)));
    }
    #[test]
    fn memory_high_water_header_requires_all_seven_fields() {
        let sample = b"     total used free maxused maxfree nused nfree\n GImageCache: 10485760 1999216 8486544 2045648 8486544 5 1\n     Umem: 22545984 14639508 7906476 15976472 7820336 584 59\n";
        assert_eq!(memory_kib(sample), Some((14639508 / 1024, 22545984 / 1024)));
        assert_eq!(memory_kib(b"total used free maxused maxfree nused nfree\nUmem: 8192 2048 6144 3072 4096 2\n"), None);
        assert_eq!(memory_kib(b"total used free maxused maxfree nused nfree\nUmem: 8192 2048 6144 bad 4096 2 1\n"), None);
    }

    #[test]
    fn name_first_heap_schema_rejects_missing_corrupt_and_extra_columns() {
        for data in [b"Kmem: 8192 2048 6144 1024 2 1".as_slice(),
            b"OtherUmem: 8192 2048 6144 1024 2 1", b"Umem 8192 2048 6144 1024 2 1",
            b"Umem: 8192 2048 6144 1024 2", b"Umem: 8192 2048 6144 1024 2 1 0",
            b"Umem: 8192 bad 6144 1024 2 1", b"Umem: 8192 2048 6144 bad 2 1",
            b"Umem: 8192 2048 6144 1024 -2 1", b"Umem: 8192 9000 0 1024 2 1",
            b"Umem: 8192 2048 9000 1024 2 1", b"Umem: 0 0 0 0 0 0",
            b"Umem: 4294967296 2048 6144 1024 2 1"] {
            assert_eq!(memory_kib(data), None);
        }
    }
    #[test]
    fn storage_selects_data_mount_and_understands_each_units_column() {
        assert_eq!(storage_kib(b"littlefs 1G 256M 768M /\nromfs 99M 1M 98M /system\nlittlefs 128M 49152K 80M /data\n"), Some((49152,131072)));
        assert_eq!(storage_kib(b"littlefs 2G 1G 1G /"), Some((1048576,2097152)));
        assert_eq!(size_kib(b"2.5G"), Some(2621440));
        assert_eq!(size_kib(b"1024B"), Some(1));
        assert_eq!(size_kib(b"4294967296T"), None);
        assert_eq!(storage_kib(b"littlefs 8M 9M 0M /data"), None);
        assert_eq!(storage_kib(b"littlefs 8Z 2M 6M /data"), None);
        assert_eq!(storage_kib(b"littlefs 8M 2M 6M /unrelated"), None);
    }
}
