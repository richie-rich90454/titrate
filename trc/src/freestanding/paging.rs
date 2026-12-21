//! 4-level x86-64 page tables: entries, address math, and a mapper.
//!
//! The mapper walks a PML4 (level 4) table down to a 4 KiB page table (level
//! 1), allocating intermediate tables from a caller-supplied pool. It is
//! deliberately self-contained: it uses `core` only and keeps every operation
//! that does not touch the CPU testable on the host.
//!
//! Intermediate entries store the *pool slot* of the child table shifted into
//! the address field (`slot << 12`) instead of a physical frame address. A
//! real image would store a physical frame and reach it through its identity
//! map; the pool is the host stand-in for that frame source, so the walk logic
//! is the same either way.
//!
//! Actually loading a table into `CR3` is gated to the freestanding image and
//! is not exercised here.

/// Size of a page and of a page table, in bytes.
pub const PAGE_SIZE: usize = 4096;
/// Number of entries in every level of the table.
pub const ENTRIES_PER_TABLE: usize = 512;
/// Bits of an entry that hold the physical address of the next table/page.
pub const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;

/// Entry is present and the walk may descend into it.
pub const PTE_PRESENT: u64 = 1 << 0;
/// Writable page.
pub const PTE_WRITABLE: u64 = 1 << 1;
/// Accessible from privilege level 3.
pub const PTE_USER: u64 = 1 << 2;
/// Write-through caching.
pub const PTE_WRITE_THROUGH: u64 = 1 << 3;
/// Disable caching for the page.
pub const PTE_CACHE_DISABLE: u64 = 1 << 4;
/// Set by the CPU when the entry is used.
pub const PTE_ACCESSED: u64 = 1 << 5;
/// Set by the CPU when a page is written.
pub const PTE_DIRTY: u64 = 1 << 6;
/// Entry maps a large page (2 MiB in a PDE, 1 GiB in a PDPTE).
pub const PTE_HUGE: u64 = 1 << 7;
/// Do not flush this entry from the TLB on `CR3` reload.
pub const PTE_GLOBAL: u64 = 1 << 8;
/// Instruction fetch is forbidden (requires EFER.NXE).
pub const PTE_NO_EXECUTE: u64 = 1 << 63;

/// PML4 (level 4) index of `address`.
pub const fn pml4_index(address: u64) -> usize {
    ((address >> 39) & 0x1FF) as usize
}

/// PDPT (level 3) index of `address`.
pub const fn pdpt_index(address: u64) -> usize {
    ((address >> 30) & 0x1FF) as usize
}

/// Page directory (level 2) index of `address`.
pub const fn pd_index(address: u64) -> usize {
    ((address >> 21) & 0x1FF) as usize
}

/// Page table (level 1) index of `address`.
pub const fn pt_index(address: u64) -> usize {
    ((address >> 12) & 0x1FF) as usize
}

/// Offset of `address` inside its 4 KiB page.
pub const fn page_offset(address: u64) -> usize {
    (address & (PAGE_SIZE as u64 - 1)) as usize
}

/// The four indices used to walk to `address`, from PML4 to PT.
pub const fn indices(address: u64) -> [usize; 4] {
    [
        pml4_index(address),
        pdpt_index(address),
        pd_index(address),
        pt_index(address),
    ]
}

/// Round `address` down to a page boundary.
pub const fn align_down(address: u64) -> u64 {
    address & !(PAGE_SIZE as u64 - 1)
}

/// Round `address` up to a page boundary, or `None` on overflow.
pub const fn align_up(address: u64) -> Option<u64> {
    match address.checked_add(PAGE_SIZE as u64 - 1) {
        Some(sum) => Some(align_down(sum)),
        None => None,
    }
}

/// Number of pages needed to cover `[start, end)`, or `None` if `start > end`.
pub fn page_count(start: u64, end: u64) -> Option<usize> {
    if start >= end {
        return Some(0);
    }
    let first = align_down(start);
    let last = align_up(end)?;
    Some(((last - first) / PAGE_SIZE as u64) as usize)
}

/// One 64-bit page-table entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(transparent)]
pub struct PageTableEntry(u64);

impl PageTableEntry {
    /// An absent entry.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// An entry mapping `address` with `flags`; the low address bits are masked.
    pub const fn new(address: u64, flags: u64) -> Self {
        Self((address & ADDR_MASK) | flags)
    }

    /// Raw entry bits.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Whether the entry is present.
    pub const fn is_present(self) -> bool {
        self.0 & PTE_PRESENT != 0
    }

    /// Whether the entry maps a large page.
    pub const fn is_huge(self) -> bool {
        self.0 & PTE_HUGE != 0
    }

    /// Mapped address, with the low bits cleared.
    pub const fn address(self) -> u64 {
        self.0 & ADDR_MASK
    }

    /// Flag bits, including the no-execute bit.
    pub const fn flags(self) -> u64 {
        self.0 & !ADDR_MASK
    }

    /// Overwrite the entry.
    pub fn set(&mut self, address: u64, flags: u64) {
        *self = Self::new(address, flags);
    }

    /// Mark the entry absent.
    pub fn clear(&mut self) {
        self.0 = 0;
    }
}

/// A 512-entry, 4 KiB-aligned page table.
#[derive(Clone)]
#[repr(C, align(4096))]
pub struct PageTable {
    entries: [PageTableEntry; ENTRIES_PER_TABLE],
}

impl PageTable {
    /// An all-absent table.
    pub const fn new() -> Self {
        Self {
            entries: [PageTableEntry::empty(); ENTRIES_PER_TABLE],
        }
    }

    /// Read an entry. Out-of-range indices wrap into the table.
    pub fn entry(&self, index: usize) -> PageTableEntry {
        self.entries[index % ENTRIES_PER_TABLE]
    }

    /// Mutable access to an entry.
    pub fn entry_mut(&mut self, index: usize) -> &mut PageTableEntry {
        &mut self.entries[index % ENTRIES_PER_TABLE]
    }

    /// Whether every entry is absent.
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|entry| entry.raw() == 0)
    }

    /// Mark every entry absent.
    pub fn clear(&mut self) {
        self.entries = [PageTableEntry::empty(); ENTRIES_PER_TABLE];
    }
}

impl Default for PageTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a mapping operation failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapError {
    /// The virtual or physical address was not page-aligned.
    Misaligned,
    /// No free page table was left in the pool.
    OutOfFrames,
    /// A leaf mapping already exists at the address.
    AlreadyMapped,
    /// There is no leaf mapping at the address.
    NotMapped,
    /// An intermediate entry maps a large page, which this mapper does not split.
    HugePage,
    /// A table entry pointed outside the pool.
    CorruptTable,
}

impl core::fmt::Display for MapError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Misaligned => "address is not page-aligned",
            Self::OutOfFrames => "page-table pool is exhausted",
            Self::AlreadyMapped => "page is already mapped",
            Self::NotMapped => "page is not mapped",
            Self::HugePage => "intermediate entry maps a large page",
            Self::CorruptTable => "page-table entry points outside the pool",
        })
    }
}

/// The tables of one address space plus a bump allocator for their children.
pub struct PageTableSet<'a> {
    tables: &'a mut [PageTable],
    next: usize,
    root: usize,
}

impl<'a> PageTableSet<'a> {
    /// Start an empty address space, using `tables[0]` as the PML4.
    pub fn new(tables: &'a mut [PageTable]) -> Option<Self> {
        let root = 0;
        tables.get_mut(root)?.clear();
        Some(Self {
            tables,
            next: 1,
            root,
        })
    }

    /// Pool slot of the PML4.
    pub fn root(&self) -> usize {
        self.root
    }

    /// Number of tables handed out so far, including the root.
    pub fn used(&self) -> usize {
        self.next
    }

    /// Read-only view of a table slot.
    pub fn table(&self, slot: usize) -> Option<&PageTable> {
        self.tables.get(slot)
    }

    fn alloc_table(&mut self) -> Option<usize> {
        let slot = self.next;
        let table = self.tables.get_mut(slot)?;
        table.clear();
        self.next += 1;
        Some(slot)
    }

    /// Walk to the table holding the leaf entry for `virt`, allocating missing
    /// intermediate tables. Returns the slot of the leaf table.
    fn leaf_table(&mut self, virt: u64) -> Result<usize, MapError> {
        if virt & (PAGE_SIZE as u64 - 1) != 0 {
            return Err(MapError::Misaligned);
        }
        let idx = indices(virt);
        let mut slot = self.root;
        for index in idx.into_iter().take(3) {
            let entry = self
                .tables
                .get(slot)
                .ok_or(MapError::CorruptTable)?
                .entry(index);
            if !entry.is_present() {
                let child = self.alloc_table().ok_or(MapError::OutOfFrames)?;
                self.tables[slot]
                    .entry_mut(index)
                    .set((child as u64) << 12, PTE_PRESENT | PTE_WRITABLE | PTE_USER);
                slot = child;
            } else if entry.is_huge() {
                return Err(MapError::HugePage);
            } else {
                let child = (entry.address() >> 12) as usize;
                if child >= self.tables.len() {
                    return Err(MapError::CorruptTable);
                }
                slot = child;
            }
        }
        Ok(slot)
    }

    /// Map one 4 KiB page, adding `PTE_PRESENT` to `flags`.
    pub fn map_page(&mut self, virt: u64, phys: u64, flags: u64) -> Result<(), MapError> {
        if phys & (PAGE_SIZE as u64 - 1) != 0 {
            return Err(MapError::Misaligned);
        }
        let table = self.leaf_table(virt)?;
        let entry = self.tables[table].entry_mut(pt_index(virt));
        if entry.is_present() {
            return Err(MapError::AlreadyMapped);
        }
        entry.set(phys, flags | PTE_PRESENT);
        Ok(())
    }

    /// Remove the mapping for `virt`, returning the physical address.
    pub fn unmap_page(&mut self, virt: u64) -> Result<u64, MapError> {
        if virt & (PAGE_SIZE as u64 - 1) != 0 {
            return Err(MapError::Misaligned);
        }
        let idx = indices(virt);
        let mut slot = self.root;
        for index in idx.into_iter().take(3) {
            let entry = self
                .tables
                .get(slot)
                .ok_or(MapError::CorruptTable)?
                .entry(index);
            if !entry.is_present() || entry.is_huge() {
                return Err(MapError::NotMapped);
            }
            slot = (entry.address() >> 12) as usize;
            if slot >= self.tables.len() {
                return Err(MapError::CorruptTable);
            }
        }
        let entry = self.tables[slot].entry_mut(idx[3]);
        if !entry.is_present() {
            return Err(MapError::NotMapped);
        }
        let phys = entry.address();
        entry.clear();
        Ok(phys)
    }

    /// Physical address backing `virt`, if it is mapped.
    pub fn translate(&self, virt: u64) -> Option<u64> {
        let idx = indices(virt);
        let mut slot = self.root;
        for index in idx.into_iter().take(3) {
            let entry = self.tables.get(slot)?.entry(index);
            if !entry.is_present() || entry.is_huge() {
                return None;
            }
            slot = (entry.address() >> 12) as usize;
        }
        let entry = self.tables.get(slot)?.entry(idx[3]);
        if !entry.is_present() {
            return None;
        }
        Some(entry.address() | page_offset(virt) as u64)
    }

    /// Whether `virt` has a leaf mapping.
    pub fn is_mapped(&self, virt: u64) -> bool {
        self.translate(virt).is_some()
    }

    /// Map `[start, end)` to the same physical addresses, page by page.
    pub fn identity_map_range(
        &mut self,
        start: u64,
        end: u64,
        flags: u64,
    ) -> Result<usize, MapError> {
        if start >= end {
            return Ok(0);
        }
        let first = align_down(start);
        let last = align_up(end).ok_or(MapError::Misaligned)?;
        let mut mapped = 0;
        let mut address = first;
        while address < last {
            self.map_page(address, address, flags)?;
            address = address.checked_add(PAGE_SIZE as u64).ok_or(MapError::Misaligned)?;
            mapped += 1;
        }
        Ok(mapped)
    }
}

/// Load `address` into `CR3`, activating that PML4.
///
/// # Safety
///
/// The table at `address` must be a valid, identity-safe PML4 that still maps
/// the executing code and stack, or the CPU faults immediately after the load.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn load_cr3(address: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe { core::arch::asm!("mov cr3, {}", in(reg) address & ADDR_MASK, options(nostack, preserves_flags)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool<const N: usize>() -> [PageTable; N] {
        [const { PageTable::new() }; N]
    }

    #[test]
    fn table_and_entry_layouts_are_exact() {
        assert_eq!(core::mem::size_of::<PageTable>(), PAGE_SIZE);
        assert_eq!(core::mem::size_of::<PageTableEntry>(), 8);
        assert_eq!(core::mem::align_of::<PageTable>(), PAGE_SIZE);
    }

    #[test]
    fn address_indices_split_a_canonical_address() {
        assert_eq!(indices(0), [0, 0, 0, 0]);
        // 4 MiB lands in the third page-directory slot.
        assert_eq!(indices(0x0040_0000), [0, 0, 2, 0]);
        // The higher half starts at PML4 slot 256.
        assert_eq!(pml4_index(0xFFFF_8000_0000_0000), 256);
        // Page offset ignores the 4 KiB boundary.
        assert_eq!(page_offset(0x1234), 0x234);
        assert_eq!(page_offset(0x1000), 0);
        // Every index is inside a table.
        for address in [0x1234_5678_9abc_u64, 0xFFFF_FFFF_FFFF_F000] {
            assert!(indices(address).iter().all(|&index| index < ENTRIES_PER_TABLE));
        }
    }

    #[test]
    fn alignment_rounds_and_reports_overflow() {
        assert_eq!(align_down(0x1234), 0x1000);
        assert_eq!(align_down(0x1000), 0x1000);
        assert_eq!(align_up(0x1000), Some(0x1000));
        assert_eq!(align_up(0x1001), Some(0x2000));
        assert_eq!(align_up(u64::MAX), None);
    }

    #[test]
    fn page_count_covers_partial_pages() {
        assert_eq!(page_count(0x1000, 0x1000), Some(0));
        assert_eq!(page_count(0x1000, 0x1001), Some(1));
        assert_eq!(page_count(0x1001, 0x3000), Some(2));
        assert_eq!(page_count(0x3000, 0x1000), Some(0));
    }

    #[test]
    fn entries_preserve_the_address_and_every_flag() {
        let entry = PageTableEntry::new(
            0x0000_0000_1234_5000,
            PTE_PRESENT | PTE_WRITABLE | PTE_NO_EXECUTE,
        );
        assert!(entry.is_present());
        assert!(!entry.is_huge());
        assert_eq!(entry.address(), 0x1234_5000);
        assert_eq!(entry.flags(), PTE_PRESENT | PTE_WRITABLE | PTE_NO_EXECUTE);
        assert_eq!(PageTableEntry::empty().raw(), 0);
    }

    #[test]
    fn low_address_bits_do_not_leak_into_the_address_field() {
        let entry = PageTableEntry::new(0xFFFF_FFFF_FFFF_FFFF, 0);
        assert_eq!(entry.address(), ADDR_MASK);
        assert_eq!(entry.raw(), ADDR_MASK);
    }

    #[test]
    fn mapping_a_page_allocates_one_path_and_translates() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).expect("pool has a root");
        set.map_page(0x4000_0000, 0x8000_0000, PTE_WRITABLE)
            .expect("fresh mapping");
        // PML4, PDPT, PD and PT.
        assert_eq!(set.used(), 4);
        assert_eq!(set.translate(0x4000_0000), Some(0x8000_0000));
        assert_eq!(set.translate(0x4000_0123), Some(0x8000_0123));
        assert!(set.is_mapped(0x4000_0000));
        assert!(!set.is_mapped(0x4000_1000));
    }

    #[test]
    fn pages_in_the_same_table_reuse_the_path() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        set.map_page(0x1000, 0x9000, 0).unwrap();
        set.map_page(0x2000, 0xA000, 0).unwrap();
        assert_eq!(set.used(), 4);
        assert_eq!(set.translate(0x1000), Some(0x9000));
        assert_eq!(set.translate(0x2000), Some(0xA000));
    }

    #[test]
    fn a_new_region_allocates_more_intermediate_tables() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        set.map_page(0x0000, 0x1000, 0).unwrap();
        let after_first = set.used();
        // A different PDPT entry needs a fresh PD and PT.
        set.map_page(0x4000_0000, 0x2000, 0).unwrap();
        assert!(set.used() > after_first);
        assert_eq!(set.translate(0x4000_0000), Some(0x2000));
    }

    #[test]
    fn duplicate_and_misaligned_mappings_are_rejected() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        set.map_page(0x1000, 0x2000, 0).unwrap();
        assert_eq!(set.map_page(0x1000, 0x3000, 0), Err(MapError::AlreadyMapped));
        assert_eq!(set.map_page(0x1001, 0x2000, 0), Err(MapError::Misaligned));
        assert_eq!(set.map_page(0x1000, 0x2001, 0), Err(MapError::Misaligned));
        // The rejected attempts left the original mapping intact.
        assert_eq!(set.translate(0x1000), Some(0x2000));
    }

    #[test]
    fn unmapping_returns_the_frame_and_is_not_repeatable() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        set.map_page(0x5000, 0x7000, PTE_WRITABLE).unwrap();
        assert_eq!(set.unmap_page(0x5000), Ok(0x7000));
        assert_eq!(set.translate(0x5000), None);
        assert_eq!(set.unmap_page(0x5000), Err(MapError::NotMapped));
        assert_eq!(set.unmap_page(0x1001), Err(MapError::Misaligned));
    }

    #[test]
    fn identity_mapping_covers_a_range() {
        let mut tables = pool::<8>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        let mapped = set
            .identity_map_range(0x1000, 0x3001, PTE_WRITABLE | PTE_NO_EXECUTE)
            .expect("range maps");
        assert_eq!(mapped, 3);
        for address in [0x1000, 0x2000, 0x3000] {
            assert_eq!(set.translate(address), Some(address));
        }
        assert!(!set.is_mapped(0x4000));
        // An empty range maps nothing, even when it is not page-aligned.
        assert_eq!(set.identity_map_range(0x5001, 0x5001, 0), Ok(0));
        assert!(!set.is_mapped(0x5000));
    }

    #[test]
    fn exhausting_the_pool_is_reported_not_hidden() {
        let mut tables = pool::<2>();
        let mut set = PageTableSet::new(&mut tables).unwrap();
        // One mapping needs three child tables, more than the single slot left.
        assert_eq!(set.map_page(0x1000, 0x2000, 0), Err(MapError::OutOfFrames));
        assert!(!set.is_mapped(0x1000));
    }

    #[test]
    fn an_empty_pool_cannot_host_an_address_space() {
        let mut tables: [PageTable; 0] = [];
        assert!(PageTableSet::new(&mut tables).is_none());
    }
}

