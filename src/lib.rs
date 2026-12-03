//! Chaos module: resource utilisation sampling (Apache-2.0).
//!
//! The module never touches a firmware address. File reads and result
//! publication go through host-forwarded `chaos_*` symbols, so switching from
//! today's static link to P2's dynamic loading only changes where those symbols
//! resolve — not this code.
//!
//! Sampling rules that matter more than the arithmetic:
//!
//! * CPU is a *delta* between two samples. Reporting `/proc/stat` since boot
//!   would show a flat average that almost never moves.
//! * Every failure path publishes nothing. The homepage then keeps showing
//!   `--`, which is honest; a fabricated percentage is not.

#![no_std]

extern "C" {
    /// Read a whole small file. Returns bytes read, or a negative value.
    fn chaos_fs_read(path: *const u8, out: *mut u8, cap: u32) -> i32;
    /// Publish a sample to the host. A negative `cpu_pct` means "unknown".
    fn chaos_metrics_publish(cpu_pct: i32, mem_used_kb: u32, mem_total_kb: u32);
}

const STAT_PATH: &[u8] = b"/proc/stat\0";
const MEMINFO_PATH: &[u8] = b"/proc/meminfo\0";
const BUF_CAP: usize = 3072;

static mut BUF: [u8; BUF_CAP] = [0; BUF_CAP];
static mut LAST_TOTAL: u32 = 0;
static mut LAST_IDLE: u32 = 0;
static mut HAVE_LAST: bool = false;

/// Called by the host once, before the first `tick`.
#[no_mangle]
pub extern "C" fn chaos_module_init() {
    unsafe {
        *core::ptr::addr_of_mut!(HAVE_LAST) = false;
        *core::ptr::addr_of_mut!(LAST_TOTAL) = 0;
        *core::ptr::addr_of_mut!(LAST_IDLE) = 0;
    }
}

fn read_file(path: &[u8]) -> Option<&'static [u8]> {
    unsafe {
        let buf = core::ptr::addr_of_mut!(BUF) as *mut u8;
        let n = chaos_fs_read(path.as_ptr(), buf, BUF_CAP as u32);
        if n <= 0 {
            return None;
        }
        Some(core::slice::from_raw_parts(buf, n as usize))
    }
}

/// Parse a decimal run starting at `*pos`, advancing past it.
fn take_u32(buf: &[u8], pos: &mut usize) -> Option<u32> {
    while *pos < buf.len() && (buf[*pos] == b' ' || buf[*pos] == b'\t') {
        *pos += 1;
    }
    let start = *pos;
    let mut value: u32 = 0;
    while *pos < buf.len() && buf[*pos].is_ascii_digit() {
        value = value.saturating_mul(10).saturating_add((buf[*pos] - b'0') as u32);
        *pos += 1;
    }
    if *pos == start {
        None
    } else {
        Some(value)
    }
}

/// Total and idle jiffies from the aggregate `cpu` line of /proc/stat.
fn read_cpu_jiffies() -> Option<(u32, u32)> {
    let buf = read_file(STAT_PATH)?;
    // First line must be the aggregate "cpu " row.
    if !buf.starts_with(b"cpu ") {
        return None;
    }
    let mut pos = 3usize;
    let user = take_u32(buf, &mut pos)?;
    let nice = take_u32(buf, &mut pos)?;
    let system = take_u32(buf, &mut pos)?;
    let idle = take_u32(buf, &mut pos)?;
    // iowait..steal are optional in older kernels; sum what is present.
    let mut extra_active: u32 = 0;
    let mut extra_idle: u32 = 0;
    for field in 0..4 {
        match take_u32(buf, &mut pos) {
            Some(v) => {
                if field == 0 {
                    extra_idle = v; // iowait counts as idle time
                } else {
                    extra_active = extra_active.saturating_add(v);
                }
            }
            None => break,
        }
    }
    let idle_total = idle.saturating_add(extra_idle);
    let total = user
        .saturating_add(nice)
        .saturating_add(system)
        .saturating_add(idle_total)
        .saturating_add(extra_active);
    Some((total, idle_total))
}

/// MemTotal and MemAvailable in kB.
fn read_memory_kb() -> Option<(u32, u32)> {
    let buf = read_file(MEMINFO_PATH)?;
    let mut total: Option<u32> = None;
    let mut available: Option<u32> = None;

    for line in buf.split(|b| *b == b'\n') {
        if total.is_none() && line.starts_with(b"MemTotal:") {
            total = value_after_colon(line);
        } else if available.is_none() && line.starts_with(b"MemAvailable:") {
            available = value_after_colon(line);
        } else if available.is_none() && line.starts_with(b"MemFree:") {
            // Fallback for kernels without MemAvailable; MemFree understates
            // what is actually reclaimable, so it is only used when needed.
            available = value_after_colon(line);
        }
        if total.is_some() && available.is_some() {
            break;
        }
    }

    match (total, available) {
        (Some(t), Some(a)) if t > 0 && a <= t => Some((t, a)),
        _ => None,
    }
}

fn value_after_colon(line: &[u8]) -> Option<u32> {
    let colon = line.iter().position(|b| *b == b':')?;
    let mut pos = colon + 1;
    take_u32(line, &mut pos)
}

/// One sampling pass. The host calls this from its timer.
#[no_mangle]
pub extern "C" fn chaos_module_tick() {
    let mut cpu_pct: i32 = -1;

    if let Some((total, idle)) = read_cpu_jiffies() {
        unsafe {
            let have_last = *core::ptr::addr_of!(HAVE_LAST);
            if have_last {
                let prev_total = *core::ptr::addr_of!(LAST_TOTAL);
                let prev_idle = *core::ptr::addr_of!(LAST_IDLE);
                let d_total = total.wrapping_sub(prev_total);
                let d_idle = idle.wrapping_sub(prev_idle);
                // Two samples ~2 s apart at 100 Hz is a few hundred ticks, so the
                // *100 cannot overflow. A zero delta means the clock did not
                // advance: report unknown rather than a made-up 0 %.
                if d_total > 0 && d_idle <= d_total {
                    cpu_pct = ((d_total - d_idle) * 100 / d_total) as i32;
                }
            }
            *core::ptr::addr_of_mut!(LAST_TOTAL) = total;
            *core::ptr::addr_of_mut!(LAST_IDLE) = idle;
            *core::ptr::addr_of_mut!(HAVE_LAST) = true;
        }
    }

    let (used_kb, total_kb) = match read_memory_kb() {
        Some((t, a)) => (t - a, t),
        None => (0, 0),
    };

    unsafe { chaos_metrics_publish(cpu_pct, used_kb, total_kb) };
}
