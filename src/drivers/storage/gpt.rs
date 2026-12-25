/*
 * Filename: gpt.rs
 * Purpose: Discovers and validates GUID Partition Table metadata on block devices.
 */

use crate::drivers::storage::{BlockDevice, BlockDeviceError, BlockGeometryError};

const GPT_SIGNATURE: &[u8; 8] = b"EFI PART";
const GPT_REVISION_1_0: u32 = 0x0001_0000;
const GPT_HEADER_MIN_SIZE: usize = 92;
const MAX_BLOCK_SIZE: usize = 4096;
const MAX_ENTRY_SIZE: usize = 256;
const MAX_GPT_ENTRIES: u32 = 128;
const MAX_PARTITIONS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GptError<E> {
    Geometry(BlockGeometryError),
    Device(E),
    UnsupportedBlockSize,
    InvalidSignature,
    InvalidHeader,
    HeaderCrcMismatch,
    InvalidEntryArray,
    EntryArrayCrcMismatch,
    InvalidPartition,
    TooManyPartitions,
    AddressOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GptPartition {
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub first_lba: u64,
    pub last_lba: u64,
    pub attributes: u64,
}

impl GptPartition {
    pub const fn sector_count(&self) -> u64 {
        self.last_lba - self.first_lba + 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GptPartitionTable {
    pub disk_guid: [u8; 16],
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
    pub header_lba: u64,
    pub used_backup_header: bool,
    partitions: [Option<GptPartition>; MAX_PARTITIONS],
    partition_count: usize,
}

impl GptPartitionTable {
    fn new(header: &Header, used_backup_header: bool) -> Self {
        Self {
            disk_guid: header.disk_guid,
            first_usable_lba: header.first_usable_lba,
            last_usable_lba: header.last_usable_lba,
            header_lba: header.current_lba,
            used_backup_header,
            partitions: [None; MAX_PARTITIONS],
            partition_count: 0,
        }
    }

    pub fn partitions(&self) -> impl Iterator<Item = &GptPartition> {
        self.partitions[..self.partition_count].iter().filter_map(Option::as_ref)
    }

    pub const fn partition_count(&self) -> usize {
        self.partition_count
    }

    fn push(&mut self, partition: GptPartition) -> Result<(), GptError<core::convert::Infallible>> {
        if self.partition_count >= MAX_PARTITIONS {
            return Err(GptError::TooManyPartitions);
        }

        self.partitions[self.partition_count] = Some(partition);
        self.partition_count += 1;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Header {
    current_lba: u64,
    backup_lba: u64,
    first_usable_lba: u64,
    last_usable_lba: u64,
    disk_guid: [u8; 16],
    entries_lba: u64,
    entry_count: u32,
    entry_size: u32,
    entries_crc32: u32,
    array_end_lba: u64,
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/*
 * CRC-32/ISO-HDLC (IEEE 802.3):
 * Polynomial: 0xEDB88320
 * Initial value: 0xFFFFFFFF
 * Final XOR: 0xFFFFFFFF
 *
 * The update function deliberately returns the unfinalized state.
 * This permits incremental CRC calculation across multiple block reads.
 */
fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for byte in bytes {
        crc ^= *byte as u32;

        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }

    crc
}

fn crc32(bytes: &[u8]) -> u32 {
    !crc32_update(!0u32, bytes)
}

fn map_device_error<E>(error: BlockDeviceError<E>) -> GptError<E> {
    match error {
        BlockDeviceError::Geometry(error) => GptError::Geometry(error),
        BlockDeviceError::Device(error) => GptError::Device(error),
    }
}

fn read_block<D: BlockDevice>(
    device: &mut D,
    lba: u64,
    buffer: &mut [u8],
) -> Result<(), GptError<D::Error>> {
    device.read_blocks(lba, buffer).map_err(map_device_error)
}

fn ranges_overlap(first_start: u64, first_end: u64, second_start: u64, second_end: u64) -> bool {
    first_start < second_end && second_start < first_end
}

fn validate_block_size<D: BlockDevice>(device: &D) -> Result<usize, GptError<D::Error>> {
    let block_size = device.geometry().logical_block_size() as usize;

    if !(512..=MAX_BLOCK_SIZE).contains(&block_size) {
        return Err(GptError::UnsupportedBlockSize);
    }

    Ok(block_size)
}

/*
 * Reads and validates one GPT header.
 *
 * The header CRC covers exactly header_size bytes. The CRC field is
 * temporarily zeroed as required by the GPT specification.
 */
fn read_header<D: BlockDevice>(
    device: &mut D,
    lba: u64,
) -> Result<Header, GptError<D::Error>> {
    let block_size = validate_block_size(device)?;
    let geometry = device.geometry();

    if lba >= geometry.block_count() {
        return Err(GptError::InvalidHeader);
    }

    let mut block = [0u8; MAX_BLOCK_SIZE];
    read_block(device, lba, &mut block[..block_size])?;

    if &block[..8] != GPT_SIGNATURE {
        return Err(GptError::InvalidSignature);
    }

    let revision = read_u32(&block, 8);
    let header_size = read_u32(&block, 12) as usize;

    if revision != GPT_REVISION_1_0
        || header_size < GPT_HEADER_MIN_SIZE
        || header_size > block_size
        || read_u32(&block, 20) != 0
    {
        return Err(GptError::InvalidHeader);
    }

    let expected_header_crc = read_u32(&block, 16);
    block[16..20].fill(0);

    if crc32(&block[..header_size]) != expected_header_crc {
        return Err(GptError::HeaderCrcMismatch);
    }

    let current_lba = read_u64(&block, 24);
    let backup_lba = read_u64(&block, 32);
    let first_usable_lba = read_u64(&block, 40);
    let last_usable_lba = read_u64(&block, 48);

    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&block[56..72]);

    let entries_lba = read_u64(&block, 72);
    let entry_count = read_u32(&block, 80);
    let entry_size = read_u32(&block, 84);
    let entries_crc32 = read_u32(&block, 88);

    let block_count = geometry.block_count();

    if current_lba != lba
        || backup_lba >= block_count
        || backup_lba == current_lba
        || first_usable_lba > last_usable_lba
        || last_usable_lba >= block_count
        || entry_count == 0
        || entry_count > MAX_GPT_ENTRIES
        || entry_size < 128
        || entry_size as usize > MAX_ENTRY_SIZE
        || entry_size % 8 != 0
        || disk_guid.iter().all(|byte| *byte == 0)
    {
        return Err(GptError::InvalidHeader);
    }

    let array_bytes = (entry_count as u64)
        .checked_mul(entry_size as u64)
        .ok_or(GptError::AddressOverflow)?;

    let array_blocks = array_bytes
        .checked_add(block_size as u64 - 1)
        .ok_or(GptError::AddressOverflow)?
        / block_size as u64;

    if array_blocks == 0 {
        return Err(GptError::InvalidEntryArray);
    }

    let array_end_lba = entries_lba
        .checked_add(array_blocks)
        .ok_or(GptError::AddressOverflow)?;

    if entries_lba == 0 || array_end_lba > block_count {
        return Err(GptError::InvalidEntryArray);
    }

    let usable_end_lba = last_usable_lba
        .checked_add(1)
        .ok_or(GptError::AddressOverflow)?;

    if ranges_overlap(entries_lba, array_end_lba, first_usable_lba, usable_end_lba)
        || (current_lba >= first_usable_lba && current_lba <= last_usable_lba)
        || (backup_lba >= first_usable_lba && backup_lba <= last_usable_lba)
        || (current_lba >= entries_lba && current_lba < array_end_lba)
        || (backup_lba >= entries_lba && backup_lba < array_end_lba)
    {
        return Err(GptError::InvalidEntryArray);
    }

    Ok(Header {
        current_lba,
        backup_lba,
        first_usable_lba,
        last_usable_lba,
        disk_guid,
        entries_lba,
        entry_count,
        entry_size,
        entries_crc32,
        array_end_lba,
    })
}

/*
 * Validates the complete partition-entry array.
 *
 * Only entry_count * entry_size bytes participate in the CRC.
 * Padding bytes in the final logical block are deliberately excluded.
 */
fn validate_entry_array<D: BlockDevice>(
    device: &mut D,
    header: &Header,
) -> Result<(), GptError<D::Error>> {
    let block_size = validate_block_size(device)?;
    let total_bytes = (header.entry_count as u64)
        .checked_mul(header.entry_size as u64)
        .ok_or(GptError::AddressOverflow)?;

    if total_bytes == 0 {
        return Err(GptError::InvalidEntryArray);
    }

    let mut remaining = total_bytes;
    let mut lba = header.entries_lba;
    let mut crc_state = !0u32;
    let mut block = [0u8; MAX_BLOCK_SIZE];

    while remaining > 0 {
        read_block(device, lba, &mut block[..block_size])?;

        let bytes_to_hash = remaining.min(block_size as u64) as usize;

        crc_state = crc32_update(crc_state, &block[..bytes_to_hash]);
        remaining -= bytes_to_hash as u64;

        if remaining > 0 {
            lba = lba.checked_add(1).ok_or(GptError::AddressOverflow)?;
        }
    }

    let calculated_crc = !crc_state;

    if calculated_crc != header.entries_crc32 {
        return Err(GptError::EntryArrayCrcMismatch);
    }

    Ok(())
}

/*
 * Reads one partition entry.
 *
 * An entry can cross a logical-block boundary. The scratch buffer is
 * therefore large enough for two maximum-sized logical blocks.
 */
fn read_entry<D: BlockDevice>(
    device: &mut D,
    header: &Header,
    index: u32,
) -> Result<[u8; MAX_ENTRY_SIZE], GptError<D::Error>> {
    if index >= header.entry_count {
        return Err(GptError::InvalidEntryArray);
    }

    let block_size = validate_block_size(device)?;

    let offset = (index as u64)
        .checked_mul(header.entry_size as u64)
        .ok_or(GptError::AddressOverflow)?;

    let absolute = header
        .entries_lba
        .checked_mul(block_size as u64)
        .and_then(|base| base.checked_add(offset))
        .ok_or(GptError::AddressOverflow)?;

    let lba = absolute / block_size as u64;
    let in_block = (absolute % block_size as u64) as usize;
    let entry_size = header.entry_size as usize;

    let end_in_buffer = in_block
        .checked_add(entry_size)
        .ok_or(GptError::AddressOverflow)?;

    let blocks_to_read = end_in_buffer
        .checked_add(block_size - 1)
        .ok_or(GptError::AddressOverflow)?
        / block_size;

    if blocks_to_read == 0 || blocks_to_read > 2 {
        return Err(GptError::InvalidEntryArray);
    }

    let read_length = blocks_to_read
        .checked_mul(block_size)
        .ok_or(GptError::AddressOverflow)?;

    let mut scratch = [0u8; MAX_BLOCK_SIZE * 2];
    read_block(device, lba, &mut scratch[..read_length])?;

    let mut entry = [0u8; MAX_ENTRY_SIZE];
    entry[..entry_size].copy_from_slice(&scratch[in_block..end_in_buffer]);

    Ok(entry)
}

/*
 * Parses a GPT located at a specific header LBA.
 */
fn parse_at<D: BlockDevice>(
    device: &mut D,
    lba: u64,
    backup: bool,
) -> Result<GptPartitionTable, GptError<D::Error>> {
    let block_count = device.geometry().block_count();

    if block_count < 3 {
        return Err(GptError::InvalidHeader);
    }

    let expected_header_lba = if backup {
        block_count - 1
    } else {
        1
    };

    let expected_backup_lba = if backup {
        1
    } else {
        block_count - 1
    };

    if lba != expected_header_lba {
        return Err(GptError::InvalidHeader);
    }

    let header = read_header(device, lba)?;

    if header.backup_lba != expected_backup_lba {
        return Err(GptError::InvalidHeader);
    }

    if header.array_end_lba > block_count {
        return Err(GptError::InvalidEntryArray);
    }

    validate_entry_array(device, &header)?;

    let mut table = GptPartitionTable::new(&header, backup);

    for index in 0..header.entry_count {
        let entry = read_entry(device, &header, index)?;

        // A zero type GUID marks an unused GPT entry.
        if entry[..16].iter().all(|byte| *byte == 0) {
            continue;
        }

        let mut type_guid = [0u8; 16];
        let mut unique_guid = [0u8; 16];

        type_guid.copy_from_slice(&entry[..16]);
        unique_guid.copy_from_slice(&entry[16..32]);

        let first_lba = u64::from_le_bytes(entry[32..40].try_into().unwrap());
        let last_lba = u64::from_le_bytes(entry[40..48].try_into().unwrap());
        let attributes = u64::from_le_bytes(entry[48..56].try_into().unwrap());

        if unique_guid.iter().all(|byte| *byte == 0)
            || first_lba > last_lba
            || first_lba < header.first_usable_lba
            || last_lba > header.last_usable_lba
            || table.partitions().any(|existing| {
                existing.unique_guid == unique_guid
                    || ranges_overlap(
                        first_lba,
                        last_lba + 1,
                        existing.first_lba,
                        existing.last_lba + 1,
                    )
            })
        {
            return Err(GptError::InvalidPartition);
        }

        table.push(GptPartition {
            type_guid,
            unique_guid,
            first_lba,
            last_lba,
            attributes,
        }).map_err(|error| match error {
            GptError::TooManyPartitions => GptError::TooManyPartitions,
            _ => GptError::InvalidPartition,
        })?;
    }

    Ok(table)
}

/// Discovers a GPT using the primary header, falling back to the backup header.
pub fn discover<D: BlockDevice>(
    device: &mut D,
) -> Result<GptPartitionTable, GptError<D::Error>> {
    let block_count = device.geometry().block_count();

    if block_count < 3 {
        return Err(GptError::InvalidHeader);
    }

    match parse_at(device, 1, false) {
        Ok(table) => Ok(table),
        Err(_) => parse_at(device, block_count - 1, true),
    }
}

/*
 * Synthetic in-memory disk used exclusively by the GPT self-test.
 *
 * Layout:
 * LBA 0  : unused protective-MBR area
 * LBA 1  : primary GPT header
 * LBA 2  : primary partition-entry array
 * LBA 3-13 : usable partition area
 * LBA 14 : backup partition-entry array
 * LBA 15 : backup GPT header
 */
struct TestDisk {
    bytes: [u8; 16 * 512],
}

impl TestDisk {
    fn new() -> Self {
        Self {
            bytes: [0; 16 * 512],
        }
    }

    fn write_header(
        &mut self,
        lba: usize,
        backup_lba: u64,
        entries_lba: u64,
        entries_crc: u32,
    ) {
        let start = lba * 512;
        let header = &mut self.bytes[start..start + 512];

        header[..8].copy_from_slice(GPT_SIGNATURE);
        header[8..12].copy_from_slice(&GPT_REVISION_1_0.to_le_bytes());
        header[12..16].copy_from_slice(&(GPT_HEADER_MIN_SIZE as u32).to_le_bytes());
        header[16..20].fill(0);
        header[20..24].fill(0);

        header[24..32].copy_from_slice(&(lba as u64).to_le_bytes());
        header[32..40].copy_from_slice(&backup_lba.to_le_bytes());
        header[40..48].copy_from_slice(&3u64.to_le_bytes());
        header[48..56].copy_from_slice(&13u64.to_le_bytes());

        header[56..72].copy_from_slice(&[
            1, 2, 3, 4, 5, 6, 7, 8,
            9, 10, 11, 12, 13, 14, 15, 16,
        ]);

        header[72..80].copy_from_slice(&entries_lba.to_le_bytes());
        header[80..84].copy_from_slice(&4u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        header[88..92].copy_from_slice(&entries_crc.to_le_bytes());

        let checksum = crc32(&header[..GPT_HEADER_MIN_SIZE]);
        header[16..20].copy_from_slice(&checksum.to_le_bytes());
    }

    fn write_test_entries(&mut self, base: usize) {
        self.bytes[base..base + 16].copy_from_slice(&[
            0xA2, 0xA0, 0xD0, 0xEB,
            0xE5, 0xB9, 0x33, 0x44,
            0x87, 0xC0, 0x68, 0xB6,
            0xB7, 0x26, 0x99, 0xC7,
        ]);

        self.bytes[base + 16..base + 32].copy_from_slice(&[
            1, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 1,
        ]);

        self.bytes[base + 32..base + 40].copy_from_slice(&4u64.to_le_bytes());
        self.bytes[base + 40..base + 48].copy_from_slice(&10u64.to_le_bytes());
        self.bytes[base + 48..base + 56].copy_from_slice(&0u64.to_le_bytes());
    }
}

impl BlockDevice for TestDisk {
    type Error = ();

    fn geometry(&self) -> crate::drivers::storage::BlockGeometry {
        crate::drivers::storage::BlockGeometry::new(512, 16).unwrap()
    }

    fn read_blocks_raw(
        &mut self,
        lba: u64,
        block_count: u64,
        buffer: &mut [u8],
    ) -> Result<(), Self::Error> {
        let start = usize::try_from(lba).map_err(|_| ())?
            .checked_mul(512).ok_or(())?;

        let length = usize::try_from(block_count).map_err(|_| ())?
            .checked_mul(512).ok_or(())?;

        let end = start.checked_add(length).ok_or(())?;

        if end > self.bytes.len() || buffer.len() != length {
            return Err(());
        }

        buffer.copy_from_slice(&self.bytes[start..end]);
        Ok(())
    }

    fn write_blocks_raw(
        &mut self,
        lba: u64,
        block_count: u64,
        buffer: &[u8],
    ) -> Result<(), Self::Error> {
        let start = usize::try_from(lba).map_err(|_| ())?
            .checked_mul(512).ok_or(())?;

        let length = usize::try_from(block_count).map_err(|_| ())?
            .checked_mul(512).ok_or(())?;

        let end = start.checked_add(length).ok_or(())?;

        if end > self.bytes.len() || buffer.len() != length {
            return Err(());
        }

        self.bytes[start..end].copy_from_slice(buffer);
        Ok(())
    }

    fn flush_raw(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/*
 * Maps parser errors to stable HDMI diagnostic messages.
 */
fn primary_error_message<E>(error: GptError<E>) -> &'static str {
    match error {
        GptError::Geometry(_) => "GPT FAIL: primary geometry",
        GptError::Device(_) => "GPT FAIL: primary device read",
        GptError::UnsupportedBlockSize => "GPT FAIL: primary block size",
        GptError::InvalidSignature => "GPT FAIL: primary signature",
        GptError::InvalidHeader => "GPT FAIL: primary header validation",
        GptError::HeaderCrcMismatch => "GPT FAIL: primary header CRC",
        GptError::InvalidEntryArray => "GPT FAIL: primary entry-array bounds",
        GptError::EntryArrayCrcMismatch => "GPT FAIL: primary entry-array CRC",
        GptError::InvalidPartition => "GPT FAIL: primary partition validation",
        GptError::TooManyPartitions => "GPT FAIL: primary partition capacity",
        GptError::AddressOverflow => "GPT FAIL: primary address overflow",
    }
}

fn backup_error_message<E>(error: GptError<E>) -> &'static str {
    match error {
        GptError::Geometry(_) => "GPT FAIL: backup geometry",
        GptError::Device(_) => "GPT FAIL: backup device read",
        GptError::UnsupportedBlockSize => "GPT FAIL: backup block size",
        GptError::InvalidSignature => "GPT FAIL: backup signature",
        GptError::InvalidHeader => "GPT FAIL: backup header validation",
        GptError::HeaderCrcMismatch => "GPT FAIL: backup header CRC",
        GptError::InvalidEntryArray => "GPT FAIL: backup entry-array bounds",
        GptError::EntryArrayCrcMismatch => "GPT FAIL: backup entry-array CRC",
        GptError::InvalidPartition => "GPT FAIL: backup partition validation",
        GptError::TooManyPartitions => "GPT FAIL: backup partition capacity",
        GptError::AddressOverflow => "GPT FAIL: backup address overflow",
    }
}

/// Runs the GPT self-test and reports the precise failing stage.
pub fn self_test_diagnostic() -> &'static str {
    // First verify the CRC implementation against a standard test vector.
    if crc32(b"123456789") != 0xCBF4_3926 {
        return "GPT FAIL: CRC-32 standard test vector";
    }

    // Verify that incremental CRC calculation equals one-shot calculation.
    let vector = b"123456789";
    let incremental = !crc32_update(
        crc32_update(!0u32, &vector[..4]),
        &vector[4..],
    );

    if incremental != crc32(vector) {
        return "GPT FAIL: CRC-32 incremental calculation";
    }

    let mut disk = TestDisk::new();

    let primary_entries = 2 * 512;
    let backup_entries = 14 * 512;

    disk.write_test_entries(primary_entries);
    disk.write_test_entries(backup_entries);

    let entries_crc = crc32(&disk.bytes[primary_entries..primary_entries + 512]);

    // Confirm that the block-device interface returns the expected bytes.
    let mut primary_readback = [0u8; 512];

    if read_block(&mut disk, 2, &mut primary_readback).is_err() {
        return "GPT FAIL: primary synthetic read";
    }

    if primary_readback != disk.bytes[primary_entries..primary_entries + 512] {
        return "GPT FAIL: primary synthetic readback data";
    }

    if crc32(&primary_readback) != entries_crc {
        return "GPT FAIL: primary synthetic readback CRC";
    }

    disk.write_header(1, 15, 2, entries_crc);
    disk.write_header(15, 1, 14, entries_crc);

    // Confirm that the primary header can be read and its entry CRC recovered.
    let primary_header = match read_header(&mut disk, 1) {
        Ok(header) => header,
        Err(_) => return "GPT FAIL: primary header readback",
    };

    if primary_header.entries_crc32 != entries_crc {
        return "GPT FAIL: primary header entry CRC field";
    }

    // Test the primary parser independently of the discovery fallback.
    let primary = match parse_at(&mut disk, 1, false) {
        Ok(table) => table,
        Err(error) => return primary_error_message(error),
    };

    if primary.header_lba != 1 {
        return "GPT FAIL: primary header LBA";
    }

    if primary.used_backup_header {
        return "GPT FAIL: primary incorrectly marked as backup";
    }

    if primary.partition_count() != 1 {
        return "GPT FAIL: primary partition count";
    }

    let partition = match primary.partitions().next() {
        Some(partition) => partition,
        None => return "GPT FAIL: primary partition missing",
    };

    if partition.first_lba != 4
        || partition.last_lba != 10
        || partition.sector_count() != 7
    {
        return "GPT FAIL: primary partition geometry";
    }

    // Validate the backup GPT independently.
    let backup = match parse_at(&mut disk, 15, true) {
        Ok(table) => table,
        Err(error) => return backup_error_message(error),
    };

    if backup.header_lba != 15
        || !backup.used_backup_header
        || backup.partition_count() != 1
    {
        return "GPT FAIL: backup table validation";
    }

    // Corrupt the primary header signature and verify backup recovery.
    disk.bytes[512..520].fill(0);

    match discover(&mut disk) {
        Ok(table)
            if table.header_lba == 15
                && table.used_backup_header
                && table.partition_count() == 1 =>
        {
            "GPT PASS: primary and backup recovery"
        }
        Ok(_) => "GPT FAIL: backup recovery selection",
        Err(_) => "GPT FAIL: backup recovery discovery",
    }
}

/// Boolean wrapper retained for callers that only need pass/fail.
pub fn self_test() -> bool {
    self_test_diagnostic() == "GPT PASS: primary and backup recovery"
}