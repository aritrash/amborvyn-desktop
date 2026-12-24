/*
 * Filename: map.rs
 * Purpose: Defines physical memory regions and maintains a bounded memory map.
 */

const MAX_MEMORY_REGIONS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryRegionType {
    Ram,
    Reserved,
    Mmio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRegion {
    pub base: u64,
    pub size: u64,
    pub region_type: MemoryRegionType,
}

impl MemoryRegion {
    pub const fn new(base: u64, size: u64, region_type: MemoryRegionType) -> Self {
        Self { base, size, region_type }
    }

    pub const fn end(&self) -> Option<u64> {
        self.base.checked_add(self.size)
    }

    pub const fn is_valid(&self) -> bool {
        self.size != 0 && self.end().is_some()
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        match (self.end(), other.end()) {
            (Some(a_end), Some(b_end)) => self.base < b_end && other.base < a_end,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryMapError {
    InvalidRegion,
    CapacityExceeded,
}

pub struct MemoryMap {
    regions: [Option<MemoryRegion>; MAX_MEMORY_REGIONS],
    count: usize,
}

impl MemoryMap {
    pub const fn new() -> Self {
        Self {
            regions: [None; MAX_MEMORY_REGIONS],
            count: 0,
        }
    }

    pub fn add_region(&mut self, region: MemoryRegion) -> Result<(), MemoryMapError> {
        if !region.is_valid() {
            return Err(MemoryMapError::InvalidRegion);
        }

        if self.count >= MAX_MEMORY_REGIONS {
            return Err(MemoryMapError::CapacityExceeded);
        }

        self.regions[self.count] = Some(region);
        self.count += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize) -> Option<&MemoryRegion> {
        self.regions.get(index).and_then(Option::as_ref)
    }

    pub fn iter(&self) -> impl Iterator<Item = &MemoryRegion> {
        self.regions[..self.count].iter().filter_map(Option::as_ref)
    }
}