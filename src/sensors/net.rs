use std::ptr::{addr_of, NonNull};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
// Bits of MIB_IF_ROW2.InterfaceAndOperStatusFlags
const HARDWARE_INTERFACE: u8 = 1 << 0;
const FILTER_INTERFACE: u8 = 1 << 1;

/// Shorter gaps give noisy rates (one packet burst divided by a few milliseconds).
const MIN_GAP: Duration = Duration::from_millis(200);

/// Live network speed: the delta of the byte counters of physical, up interfaces.
/// Virtual (Hyper-V, VPN), loopback and filter interfaces are skipped so the same traffic isn't counted twice.
///
/// Each interface is tracked by its LUID and only interfaces present in both samples count. Otherwise
/// an adapter coming back up (Wi-Fi reconnect, resume from sleep) would add its whole lifetime counter
/// in one tick and show a GB/s spike.
pub struct Net {
    /// (interface LUID, bytes in, bytes out) from the last sample
    last: Vec<(u64, u64, u64)>,
    cur: Vec<(u64, u64, u64)>,
    at: Option<Instant>,
    value: Option<(f64, f64)>,
}

impl Net {
    pub fn new() -> Self {
        let mut n = Self { last: Vec::new(), cur: Vec::new(), at: None, value: None };
        n.sample();
        n
    }

    fn read(into: &mut Vec<(u64, u64, u64)>) -> bool {
        into.clear();
        unsafe {
            let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_err() {
                return false;
            }
            let Some(table) = NonNull::new(t) else { return false };
            let t = table.as_ptr();
            // `Table` is declared with one row but holds `NumEntries`: take its address without a
            // reference to the one-row array, which wouldn't cover the others.
            let rows = std::slice::from_raw_parts(addr_of!((*t).Table).cast::<MIB_IF_ROW2>(), (*t).NumEntries as usize);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                if r.Type == IF_TYPE_SOFTWARE_LOOPBACK
                    || flags & HARDWARE_INTERFACE == 0
                    || flags & FILTER_INTERFACE != 0
                    || r.OperStatus != IfOperStatusUp
                {
                    continue;
                }
                into.push((r.InterfaceLuid.Value, r.InOctets, r.OutOctets));
            }
            FreeMibTable(t as *const _);
        }
        true
    }

    /// Forgets the last sample (after a pause): the next call starts a fresh interval.
    pub fn reset(&mut self) {
        self.at = None;
        self.value = None;
    }

    /// (download, upload) bytes/second. `None` on the first call; if the last sample is too recent,
    /// the previous result.
    pub fn sample(&mut self) -> Option<(f64, f64)> {
        let now = Instant::now();
        if self.at.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
            return self.value;
        }
        if !Self::read(&mut self.cur) {
            return None;
        }
        let r = self.at.map(|lt| {
            let dt = now.duration_since(lt).as_secs_f64().max(0.001);
            let (mut down, mut up) = (0u64, 0u64);
            for &(luid, i, o) in &self.cur {
                if let Some(&(_, li, lo)) = self.last.iter().find(|e| e.0 == luid) {
                    // A counter can be reset when a driver restarts: count that interface as zero.
                    down += i.saturating_sub(li);
                    up += o.saturating_sub(lo);
                }
            }
            (down as f64 / dt, up as f64 / dt)
        });
        std::mem::swap(&mut self.last, &mut self.cur);
        self.at = Some(now);
        self.value = r;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_interface_table() {
        let mut rows = Vec::new();
        assert!(Net::read(&mut rows));
        // Every interface once (there may be none, e.g. in a virtual machine).
        let n = rows.len();
        rows.sort();
        rows.dedup_by_key(|r| r.0);
        assert_eq!(rows.len(), n);
    }
}
