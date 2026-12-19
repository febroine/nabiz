use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
// Bits of MIB_IF_ROW2.InterfaceAndOperStatusFlags
const HARDWARE_INTERFACE: u8 = 1 << 0;
const FILTER_INTERFACE: u8 = 1 << 1;

/// Live network speed: the delta of the byte counters of physical, up interfaces.
/// Virtual (Hyper-V, VPN), loopback and filter interfaces are skipped so the same traffic isn't counted twice.
pub struct Net {
    last: Option<(u64, u64, Instant)>,
}

impl Net {
    pub fn new() -> Self {
        let mut n = Self { last: None };
        n.sample();
        n
    }

    fn totals() -> Option<(u64, u64)> {
        unsafe {
            let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_err() || t.is_null() {
                return None;
            }
            let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
            let (mut down, mut up) = (0u64, 0u64);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                if r.Type == IF_TYPE_SOFTWARE_LOOPBACK
                    || flags & HARDWARE_INTERFACE == 0
                    || flags & FILTER_INTERFACE != 0
                    || r.OperStatus != IfOperStatusUp
                {
                    continue;
                }
                down = down.wrapping_add(r.InOctets);
                up = up.wrapping_add(r.OutOctets);
            }
            FreeMibTable(t as *const _);
            Some((down, up))
        }
    }

    /// (download, upload) bytes/second.
    pub fn sample(&mut self) -> Option<(f64, f64)> {
        let (down, up) = Self::totals()?;
        let now = Instant::now();
        let r = self.last.map(|(ld, lu, lt)| {
            let dt = now.duration_since(lt).as_secs_f64().max(0.001);
            // A counter can go backwards when an interface goes down and up: count that tick as zero.
            (down.saturating_sub(ld) as f64 / dt, up.saturating_sub(lu) as f64 / dt)
        });
        self.last = Some((down, up, now));
        r
    }
}
