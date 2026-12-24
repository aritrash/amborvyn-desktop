/*
 * Filename: reservations.rs
 * Purpose: Tracks physical memory ranges that must remain unavailable to allocators.
 */

const MAX_RESERVATIONS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservationReason {
    Kernel,
    Framebuffer,
    DeviceTree,
    Firmware,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReservation {
    pub base: u64,
    pub size: u64,
    pub reason: ReservationReason,
}

impl MemoryReservation {
    pub const fn new(base: u64, size: u64, reason: ReservationReason) -> Self {
        Self { base, size, reason }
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
pub enum ReservationError {
    InvalidRange,
    CapacityExceeded,
}

pub struct ReservationMap {
    reservations: [Option<MemoryReservation>; MAX_RESERVATIONS],
    count: usize,
}

impl ReservationMap {
    pub const fn new() -> Self {
        Self {
            reservations: [None; MAX_RESERVATIONS],
            count: 0,
        }
    }

    pub fn reserve(&mut self, reservation: MemoryReservation) -> Result<(), ReservationError> {
        if !reservation.is_valid() {
            return Err(ReservationError::InvalidRange);
        }

        if self.count >= MAX_RESERVATIONS {
            return Err(ReservationError::CapacityExceeded);
        }

        self.reservations[self.count] = Some(reservation);
        self.count += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize) -> Option<&MemoryReservation> {
        self.reservations.get(index).and_then(Option::as_ref)
    }

    pub fn iter(&self) -> impl Iterator<Item = &MemoryReservation> {
        self.reservations[..self.count].iter().filter_map(Option::as_ref)
    }
}