//! The record's own address arithmetic, run on the host.
//!
//! The cross window refused both map reads and accepted the single-run form, so the charge is on the dependent
//! access itself: a console address has to be resolved here, not in the shader. This is the arithmetic the record
//! module performs (a V# decoded as the reference decodes it, an index per fetch, the `& 0xFFFFFFFC` mask and the
//! one-run delta), in the form a caller can run over the window's bytes at draw time.

/// A console resource descriptor as four dwords, decoded the way the reference's `KnownRun::range` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed {
    pub base: u64,
    pub stride: u32,
    pub records: u32,
    pub mode: u32,
}

impl Seed {
    pub fn from_words(w: [u32; 4]) -> Seed {
        Seed {
            base: u64::from(w[0]) | (u64::from(w[1] & 0xFFFF) << 32),
            stride: (w[1] >> 16) & 0x3FFF,
            records: w[2],
            mode: (w[3] >> 28) & 3,
        }
    }

    /// The bytes the descriptor covers: the mode's own rule, as the reference writes it down.
    pub fn bytes(&self) -> u64 {
        let records = u64::from(self.records);
        let stride = u64::from(self.stride);
        match (self.mode, stride) {
            (3, _) => records.max(records * stride),
            (0, _) | (_, 0) if self.mode == 0 || stride == 0 => records * stride,
            (_, 0) => records,
            _ => records * stride,
        }
    }

    /// Whether an address falls in the run this descriptor covers.
    pub fn covers(&self, console: u64) -> bool {
        let bytes = self.bytes();
        bytes > 0 && console >= self.base && console - self.base < bytes
    }

    /// The console address an index names, or `None` when the run does not cover it.
    pub fn address(&self, index: u64) -> Option<u64> {
        let console = self.base.checked_add(index.checked_mul(u64::from(self.stride).max(1))?)?;
        self.covers(console).then_some(console)
    }

    /// The window dword offsets the module's accesses read, sorted and deduplicated.
    ///
    /// The module is fully unrolled: its non-data indices are compile-time constants and the only computed ones are
    /// the 40 the mask rewrite builds. Given those offsets (bytes from the run's base) this is the list of dwords the
    /// pack has to fill, and with the offsets all zero it collapses to a single dword — the collapse measured twice.
    pub fn offsets(&self, deltas: &[u64]) -> Vec<u32> {
        let mut seen: Vec<u32> = Vec::new();
        for delta in deltas {
            let Some(console) = self.base.checked_add(*delta) else { continue };
            if !self.covers(console) {
                continue;
            }
            let dword = ((console - self.base) & 0xFFFF_FFFC) / 4;
            if let Ok(dword) = u32::try_from(dword)
                && !seen.contains(&dword)
            {
                seen.push(dword);
            }
        }
        seen.sort_unstable();
        seen
    }

    /// Where that console address lands in this host's bytes: the shader's own mask and one-run delta.
    pub fn host(&self, console: u64, delta: u64) -> u64 {
        console.wrapping_sub(delta) & 0xFFFF_FFFC
    }
}

/// The index progression an unrolled body walks: `start`, `start + step`, ... `count` elements.
pub fn indices(start: u64, step: u64, count: u64) -> impl Iterator<Item = u64> {
    (0..count).map(move |n| start + n * step)
}

// The painting stage's own table, as its pixel module computes it.
//
// The module keeps its data addresses in an open-addressed table on binding 2: `slot * 10 + K` dwords, one record per
// slot, the probe starting at `FNV1a(key) + step` and the mask read from the table's own first dword. The data binding
// (31) has no page bits of its own -- it masks its address with `0xFFFC` -- so the page it reads is the one this
// arithmetic names, and the host has to run the arithmetic to know which page to fill.

/// Dwords per record: the module's stride is `* 10`.
pub const RECORD: u32 = 10;

/// Probes a walk may make before it is reported as a miss. The number is in the line, so a table that is deeper than
/// this says so instead of spinning.
pub const PROBE_MAX: u32 = 64;

/// Records a scan reads from one table page before it reports `slots=`. A 64 KiB page holds 1 638 records at ten
/// dwords each; 256 covers every table small enough to key with one page and bounds the reads either way.
pub const SLOTS_MAX: u32 = 256;

/// FNV-1a, 32-bit, as the module spells it out: `(h ^ word) * 0x01000193`, starting at `0x811C9DC5`.
pub const FNV_BASIS: u32 = 0x811C_9DC5;
pub const FNV_PRIME: u32 = 0x0100_0193;

/// The dword the module's record pairs are read against when the key is padded (`0xFFFFFFFF`, id 136 in the module).
pub const TAG_PAD: u32 = 0xFFFF_FFFF;

/// Why a walk stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A record was found and its address accepted.
    Found,
    /// The table's own mask is zero, so every probe lands in slot 0: the table was never built in guest memory.
    Empty,
    /// A dword the walk needed could not be read.
    Unreadable,
    /// Every probe ran and none produced an acceptable address.
    NoMatch,
    /// The probe bound or the slot bound ran out first.
    Overflow,
}

impl Stop {
    pub fn as_str(&self) -> &'static str {
        match self {
            Stop::Found => "found",
            Stop::Empty => "empty",
            Stop::Unreadable => "unreadable",
            Stop::NoMatch => "no-match",
            Stop::Overflow => "overflow",
        }
    }
}

/// The record a walk accepted: which slot, which dword pair formed the address, and the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub slot: u32,
    pub field: u32,
    pub address: u64,
}

/// What a walk found, in the numbers the log line prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    /// The table's own first dword, as the module reads it.
    pub mask: u32,
    /// Probes run (the probe form) or records read (the scan form).
    pub probes: u32,
    pub stop: Stop,
    pub hit: Option<Hit>,
    /// The record at slot 0, so the layout is read off the data instead of assumed.
    pub first: Option<[u32; RECORD as usize]>,
}

impl Walk {
    pub fn ok(&self) -> bool {
        self.hit.is_some()
    }
}

/// FNV-1a over the module's key words.
pub fn fnv1a(words: &[u32]) -> u32 {
    let mut hash = FNV_BASIS;
    for word in words {
        hash ^= *word;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// The console address a record's dword pair forms: the low word masked to four bytes, the high word above it.
pub fn pair(low: u32, high: u32) -> u64 {
    u64::from(low & 0xFFFF_FFFC) | (u64::from(high) << 32)
}

/// The window bias that puts `page` at offset 0: what the module adds to every address it forms.
pub fn bias(page: u64) -> u64 {
    0u64.wrapping_sub(page)
}

/// Where in the window the module reads `address`, or `None` when `page` does not cover it.
///
/// The module masks with `0xFFFC`, which keeps the low sixteen bits of `bias + address + 32` and silently wraps a page
/// it does not hold -- so the check the shader cannot make is made here: the byte offset must fit one window.
pub fn window_offset(address: u64, page: u64) -> Option<u32> {
    let biased = address.wrapping_add(bias(page)).wrapping_add(32);
    if biased & !0xFFFF != 0 {
        return None;
    }
    Some(((biased & 0xFFFC) >> 2) as u32)
}

/// Replays the module's probe: `slot = (fnv + step) & mask`, `step` accumulated from the record's own step field.
pub fn probe(
    key: &[u32],
    step_field: u32,
    table: impl Fn(u32) -> Option<u32>,
    plausible: impl Fn(u64) -> bool,
) -> Walk {
    let mask = match table(0) {
        Some(mask) => mask,
        None => {
            return Walk { mask: 0, probes: 0, stop: Stop::Unreadable, hit: None, first: None }
        }
    };
    let first = if mask == 0 { None } else { record(&table, 0) };
    if mask == 0 {
        return Walk { mask: 0, probes: 0, stop: Stop::Empty, hit: None, first };
    }
    let hash = fnv1a(key);
    let mut step = 0u32;
    for run in 0..PROBE_MAX {
        let slot = hash.wrapping_add(step) & mask;
        let Some(dwords) = record(&table, slot) else {
            return Walk { mask, probes: run, stop: Stop::Unreadable, hit: None, first };
        };
        if let Some(hit) = accept(slot, &dwords, &plausible) {
            return Walk { mask, probes: run, stop: Stop::Found, hit: Some(hit), first };
        }
        // The step is the record's own field; a slot whose field is zero would pin the walk, so it advances by one.
        step = step.wrapping_add(dwords[step_field as usize % RECORD as usize].max(1));
    }
    Walk { mask, probes: PROBE_MAX, stop: Stop::NoMatch, hit: None, first }
}

/// Reads every record of a table page and accepts the first whose pair decodes to a plausible address.
///
/// This is the form that needs no key: the key's provenance (push constants, or a load through the data binding) is
/// not decoded yet, and a scan of the page answers the same question -- which page does the table name -- without it.
pub fn scan(table: impl Fn(u32) -> Option<u32>, plausible: impl Fn(u64) -> bool) -> Walk {
    let Some(mask) = table(0) else {
        return Walk { mask: 0, probes: 0, stop: Stop::Unreadable, hit: None, first: None };
    };
    let first = record(&table, 0);
    if first.is_none() {
        return Walk { mask, probes: 0, stop: Stop::Unreadable, hit: None, first };
    }
    if mask == 0 {
        return Walk { mask, probes: 0, stop: Stop::Empty, hit: None, first };
    }
    let slots = SLOTS_MAX.min(mask.saturating_add(1));
    for slot in 0..slots {
        let Some(dwords) = record(&table, slot) else {
            return Walk { mask, probes: slot, stop: Stop::Unreadable, hit: None, first };
        };
        if let Some(hit) = accept(slot, &dwords, &plausible) {
            return Walk { mask, probes: slot, stop: Stop::Found, hit: Some(hit), first };
        }
    }
    Walk { mask, probes: slots, stop: Stop::NoMatch, hit: None, first }
}

/// One record's ten dwords, or `None` when any of them is unreadable.
fn record(table: &impl Fn(u32) -> Option<u32>, slot: u32) -> Option<[u32; RECORD as usize]> {
    let base = slot.checked_mul(RECORD)?;
    let mut dwords = [0u32; RECORD as usize];
    for (offset, dword) in dwords.iter_mut().enumerate() {
        *dword = table(base.checked_add(offset as u32)?)?;
    }
    Some(dwords)
}

/// The first dword pair of a record whose address the caller accepts. A record's pairs are every adjacent two dwords:
/// the layout is not decoded, so the walk takes whichever pair the data says is an address this process can name.
fn accept(slot: u32, dwords: &[u32; RECORD as usize], plausible: &impl Fn(u64) -> bool) -> Option<Hit> {
    for at in 0..(RECORD as usize - 1) {
        let address = pair(dwords[at], dwords[at + 1]);
        if address != 0 && plausible(address) {
            return Some(Hit { slot, field: at as u32, address });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(w0: u32, w1: u32, w2: u32, w3: u32) -> Seed {
        Seed::from_words([w0, w1, w2, w3])
    }

    #[test]
    fn the_reference_indices_decode_the_same_way() {
        let s = seed(0x2534_8000, 0x0003_0001, 200, 0);
        assert_eq!((s.base, s.stride, s.records, s.mode), (0x1_2534_8000, 3, 200, 0));
        assert_eq!(s.bytes(), 600);
        assert!(s.covers(0x1_2534_8000));
        assert!(s.covers(0x1_2534_8257));
        assert!(!s.covers(0x1_2534_8258));
    }

    #[test]
    fn an_index_inside_the_run_decodes_and_one_outside_does_not() {
        let s = seed(0x2534_8000, 0x0003_0001, 200, 0);
        assert_eq!(s.address(0), Some(0x1_2534_8000));
        assert_eq!(s.address(5), Some(0x1_2534_800F));
        assert_eq!(s.address(200), None);
    }

    #[test]
    fn the_mask_collapses_words_as_the_shader_does() {
        let s = seed(0x2534_8000, 0x0003_0001, 200, 0);
        let delta = 0x1_2534_8000 - 0x2534_8000;
        let host = |i| s.host(s.address(i).expect("in run"), delta);
        assert_eq!(host(0), 0x2534_8000);
        assert_eq!(host(1), 0x2534_8000, "three bytes on: the same word");
        assert_eq!(host(2), 0x2534_8004);
    }

    #[test]
    fn the_progression_is_the_unrolled_body() {
        let walked: Vec<u64> = indices(2, 1, 4).collect();
        assert_eq!(walked, vec![2, 3, 4, 5]);
    }

    #[test]
    fn the_offset_list_collapses_when_the_offsets_do() {
        let s = seed(0x2534_8000, 0x0003_0001, 200, 0);
        assert_eq!(s.offsets(&[0, 0, 0]), vec![0], "pc all zero: one dword");
        assert_eq!(s.offsets(&[0, 4, 8]), vec![0, 1, 2], "distinct offsets: distinct dwords");
        assert_eq!(s.offsets(&[0, 1, 2, 3]), vec![0], "four bytes: one dword");
        assert_eq!(s.offsets(&[0, 4, 600]), vec![0, 1], "past the run: dropped");
    }

    #[test]
    fn a_zero_window_covers_nothing() {
        let s = Seed::from_words([0, 0, 0, 0]);
        assert_eq!(s.bytes(), 0);
        assert_eq!(s.address(0), None);
    }
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    /// A table page as the walk sees it: 64 KiB of bytes, addressed by dword.
    fn page() -> Vec<u32> {
        vec![0u32; 0x4000]
    }

    fn at(table: &[u32], dword: u32) -> Option<u32> {
        table.get(dword as usize).copied()
    }

    /// A record whose dwords `field` and `field + 1` form `address`, at `slot`.
    fn put(table: &mut [u32], slot: u32, field: u32, address: u64) {
        let base = (slot * RECORD) as usize;
        table[base + field as usize] = address as u32;
        table[base + field as usize + 1] = (address >> 32) as u32;
    }

    /// The one range of addresses every test accepts.
    fn plausible(address: u64) -> bool {
        (0x7_0000_0000..0x8_0000_0000).contains(&address)
    }

    #[test]
    fn the_hash_is_the_modules_own_chain() {
        // `(0x811C9DC5 ^ 1) * 0x01000193`, folded over the words the module folds in.
        assert_eq!(fnv1a(&[1, 2, 3]), 0x56CF_37AB);
        assert_eq!(fnv1a(&[0xDEAD_BEEF, TAG_PAD]), 0xD242_8E33);
        assert_eq!(fnv1a(&[]), FNV_BASIS);
    }

    #[test]
    fn a_probe_lands_on_the_record_the_arithmetic_names() {
        let mut table = page();
        let key = [0x100u32, 0x2000, 0x30000, 0, 0, 0, 0, 0];
        let slot = fnv1a(&key) & 0xF;
        table[0] = 0xF;
        put(&mut table, slot, 3, 0x7_1234_5678);
        let walk = probe(&key, 9, |dword| at(&table, dword), plausible);
        assert_eq!(walk.stop, Stop::Found);
        assert_eq!(walk.probes, 0, "probes are counted from zero: the first probe is the one that names the record");
        let hit = walk.hit.expect("found");
        assert_eq!((hit.slot, hit.field, hit.address), (slot, 3, 0x7_1234_5678));
    }

    #[test]
    fn an_empty_table_is_reported_as_empty_and_not_as_a_page() {
        // The mask is the table's own first dword: zero means the title never built it here, and `& 0` pins every
        // probe to slot 0 -- the one failure a host walk must not read as an address.
        let mut table = page();
        put(&mut table, 0, 3, 0x7_1234_5678);
        let walk = probe(&[1, 2], 9, |dword| at(&table, dword), plausible);
        assert_eq!(walk.stop, Stop::Empty);
        assert_eq!(walk.mask, 0);
        assert!(!walk.ok());
    }

    #[test]
    fn the_step_field_advances_a_probe_over_an_occupied_slot() {
        let mut table = page();
        let key = [7u32, 0, 0, 0, 0, 0, 0, 0];
        let slot = fnv1a(&key) & 0xF;
        table[0] = 0xF;
        // The first slot holds a record with no acceptable address and a step of one; the next holds the answer.
        table[(slot * RECORD) as usize + 9] = 1;
        put(&mut table, (slot + 1) & 0xF, 5, 0x7_00AB_CD00);
        let walk = probe(&key, 9, |dword| at(&table, dword), plausible);
        assert_eq!(walk.stop, Stop::Found);
        assert_eq!(walk.probes, 1, "probes are counted from zero, so the second probe is 1");
        assert_eq!(walk.hit.expect("found").slot, (slot + 1) & 0xF);
    }

    #[test]
    fn a_walk_that_runs_out_says_so_with_its_bound() {
        let mut table = page();
        table[0] = 0xFF;
        let walk = probe(&[3, 1, 4], 9, |dword| at(&table, dword), plausible);
        assert_eq!(walk.stop, Stop::NoMatch);
        assert_eq!(walk.probes, PROBE_MAX, "the bound is in the line, not in a hang");
        assert!(!walk.ok());
    }

    #[test]
    fn an_unreadable_dword_stops_the_walk_instead_of_reading_past_it() {
        let walk = probe(&[1], 9, |_| None, plausible);
        assert_eq!(walk.stop, Stop::Unreadable);
        let short = vec![0xFu32, 1];
        let walk = probe(&[1], 9, |dword| at(&short, dword), plausible);
        assert_eq!(walk.stop, Stop::Unreadable, "a record that runs off the page is a read that failed");
    }

    #[test]
    fn a_scan_finds_the_record_without_a_key() {
        let mut table = page();
        table[0] = 0xFF;
        // Slots 0..4 hold addresses this host cannot name, so the acceptance test is what finds slot 7.
        for slot in 0..=4u32 {
            put(&mut table, slot, 2, 0x0_1000_0000 + u64::from(slot));
        }
        put(&mut table, 7, 2, 0x7_00FF_0004);
        let walk = scan(|dword| at(&table, dword), plausible);
        assert_eq!(walk.stop, Stop::Found);
        assert_eq!(walk.probes, 7);
        let hit = walk.hit.expect("found");
        assert_eq!((hit.slot, hit.field, hit.address), (7, 2, 0x7_00FF_0004));
    }

    #[test]
    fn a_scan_of_a_cleared_page_finds_nothing_and_says_so() {
        let cleared = page();
        let walk = scan(|dword| at(&cleared, dword), plausible);
        assert_eq!(walk.stop, Stop::Empty, "a mask of zero is a table that was never built");
        assert!(!walk.ok());
        let mut masked = page();
        masked[0] = 0xFF;
        let walk = scan(|dword| at(&masked, dword), plausible);
        assert_eq!(walk.stop, Stop::NoMatch);
        assert_eq!(walk.probes, SLOTS_MAX);
        assert!(!walk.ok());
    }

    #[test]
    fn the_record_at_slot_zero_is_kept_so_the_layout_is_read_from_data() {
        // The mask the module reads is the table's own first dword, which is also record 0's first field: the header
        // and slot 0 are the same record, which is why a walk that reads the mask has already read one field of it.
        let mut table = page();
        for index in 1..RECORD as usize {
            table[index] = 0xA000 + index as u32;
        }
        let walk = scan(|dword| at(&table, dword), plausible);
        let first = walk.first.expect("slot 0 is dumped whatever the walk finds");
        assert_eq!(first[0], 0, "the mask dword is record 0's own first field");
        assert_eq!(first[1], 0xA001);
        assert_eq!(first[9], 0xA009);
        // And with a mask, the same dword is both the bound and the first field.
        table[0] = 0x1FF;
        let walk = scan(|dword| at(&table, dword), plausible);
        assert_eq!(walk.first.expect("dumped")[0], 0x1FF);
        assert_eq!(walk.mask, 0x1FF);
    }

    #[test]
    fn the_window_bias_puts_the_page_at_zero_and_refuses_another_page() {
        let address = 0x7_2345_6789u64;
        let page = address & !0xFFFF;
        assert_eq!(page, 0x7_2345_0000);
        assert_eq!(bias(page), 0u64.wrapping_sub(0x7_2345_0000));
        // The module's own arithmetic: `((bias + address + 32) & 0xFFFC) >> 2`.
        let offset = window_offset(address, page).expect("in page");
        assert_eq!(offset, 0x19EA);
        assert_eq!(
            (address.wrapping_add(bias(page)).wrapping_add(32) & 0xFFFC) >> 2,
            u64::from(offset)
        );
        // A page that does not hold the address is refused rather than silently wrapped by the module's mask.
        assert_eq!(window_offset(address, page + 0x10000), None);
        assert_eq!(window_offset(address, 0), None);
        // And the boundary: an address in the last four bytes of a page cannot add its 32 bytes.
        assert_eq!(window_offset(page + 0xFFF0, page), None);
        assert_eq!(window_offset(page + 0xFFDF, page), Some(0x3FFF));
    }

    #[test]
    fn a_record_pair_is_the_low_word_masked_and_the_high_word_above_it() {
        assert_eq!(pair(0x1234_567B, 0x7), 0x7_1234_5678);
        assert_eq!(pair(0xFFFF_FFFF, 0), 0xFFFF_FFFC);
    }
}
