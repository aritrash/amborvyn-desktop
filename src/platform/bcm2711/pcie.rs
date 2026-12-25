/*
 * Filename: pcie.rs
 * Purpose: Discovers BCM2711 PCIe DMA address translations from the runtime FDT.
 */

use core::ptr;

use fdt::{node::FdtNode, Fdt};

const FDT_MAGIC: u32 = 0xD00D_FEED;
const FDT_HEADER_SIZE: usize = 40;

const PCIE_COMPATIBLE: &str = "brcm,bcm2711-pcie";
const MAX_DMA_RANGES: usize = 8;
const MAX_DMA_CELLS: usize = 7;

const PCI_SPACE_MASK: u32 = 0x0300_0000;
const PCI_SPACE_MEM32: u32 = 0x0200_0000;
const PCI_SPACE_MEM64: u32 = 0x0300_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcieError {
    NullFdtAddress,
    InvalidFdtHeader,
    InvalidFdtSize,
    InvalidFdtBlob,
    HostNotFound,
    MissingReg,
    MissingDmaRanges,
    InvalidCellWidth,
    InvalidProperty,
    InvalidReg,
    InvalidDmaRanges,
    UnsupportedAddressSpace,
    UnsupportedAddressWidth,
    TooManyDmaRanges,
    AddressOverflow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaRange {
    /// PCIe bus/DMA address corresponding to the CPU physical address.
    pub pci_base: u64,

    /// CPU physical address corresponding to the PCIe bus address.
    pub cpu_base: u64,

    /// Number of bytes covered by this translation.
    pub size: u64,
}

impl DmaRange {
    pub const fn new(pci_base: u64, cpu_base: u64, size: u64) -> Self {
        Self {
            pci_base,
            cpu_base,
            size,
        }
    }

    pub const fn is_valid(&self) -> bool {
        self.size != 0
            && self.pci_base.checked_add(self.size).is_some()
            && self.cpu_base.checked_add(self.size).is_some()
    }

    /// Translates a CPU physical address into its PCIe DMA address.
    ///
    /// Returns None when the address is outside this range or arithmetic
    /// would overflow.
    pub fn cpu_to_pci(&self, cpu_address: u64) -> Option<u64> {
        if !self.is_valid() || cpu_address < self.cpu_base {
            return None;
        }

        let offset = cpu_address.checked_sub(self.cpu_base)?;

        if offset >= self.size {
            return None;
        }

        self.pci_base.checked_add(offset)
    }

    /// Translates a PCIe DMA address into its CPU physical address.
    pub fn pci_to_cpu(&self, pci_address: u64) -> Option<u64> {
        if !self.is_valid() || pci_address < self.pci_base {
            return None;
        }

        let offset = pci_address.checked_sub(self.pci_base)?;

        if offset >= self.size {
            return None;
        }

        self.cpu_base.checked_add(offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcieDmaTopology {
    pub host_compatible: &'static str,
    pub register_base: u64,
    dma_ranges: [DmaRange; MAX_DMA_RANGES],
    dma_range_count: usize,
    raw_dma_cells: [u32; MAX_DMA_CELLS],
    raw_dma_cell_count: usize,
}

impl PcieDmaTopology {
    fn new(register_base: u64) -> Self {
        Self {
            host_compatible: PCIE_COMPATIBLE,
            register_base,
            dma_ranges: [DmaRange::default(); MAX_DMA_RANGES],
            dma_range_count: 0,
            raw_dma_cells: [0; MAX_DMA_CELLS],
            raw_dma_cell_count: 0,
        }
    }

    pub fn dma_ranges(&self) -> &[DmaRange] {
        &self.dma_ranges[..self.dma_range_count]
    }

    pub fn dma_range_count(&self) -> usize {
        self.dma_range_count
    }

    pub fn raw_dma_cells(&self) -> &[u32] {
        &self.raw_dma_cells[..self.raw_dma_cell_count]
    }

    /// Translates a CPU physical address using the discovered DMA windows.
    ///
    /// Returns None if no discovered window covers the address.
    pub fn cpu_to_pci(&self, cpu_address: u64) -> Option<u64> {
        self.dma_ranges()
            .iter()
            .find_map(|range| range.cpu_to_pci(cpu_address))
    }

    /// Translates a PCIe DMA address using the discovered DMA windows.
    pub fn pci_to_cpu(&self, pci_address: u64) -> Option<u64> {
        self.dma_ranges()
            .iter()
            .find_map(|range| range.pci_to_cpu(pci_address))
    }

    fn add_dma_range(&mut self, range: DmaRange) -> Result<(), PcieError> {
        if !range.is_valid() {
            return Err(PcieError::InvalidDmaRanges);
        }

        if self.dma_range_count >= MAX_DMA_RANGES {
            return Err(PcieError::TooManyDmaRanges);
        }

        self.dma_ranges[self.dma_range_count] = range;
        self.dma_range_count += 1;

        Ok(())
    }
}

#[derive(Clone, Copy)]
struct CellWidths {
    address: usize,
    size: usize,
}

impl CellWidths {
    const fn root_defaults() -> Self {
        Self {
            address: 2,
            size: 1,
        }
    }

    fn from_node(node: &FdtNode<'_, '_>) -> Result<Self, PcieError> {
        let address = read_cell_width(node, "#address-cells", 2)?;
        let size = read_cell_width(node, "#size-cells", 1)?;

        if !(1..=3).contains(&address) || size > 2 {
            return Err(PcieError::InvalidCellWidth);
        }

        Ok(Self { address, size })
    }
}

/// Reads a big-endian FDT cell.
fn read_be_cell(bytes: &[u8]) -> Result<u32, PcieError> {
    if bytes.len() != 4 {
        return Err(PcieError::InvalidProperty);
    }

    Ok(u32::from_be_bytes([
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
    ]))
}

/// Reads a node's cell-width property without using cell_sizes().
///
/// This avoids the FDT crate's expect() behaviour for malformed properties.
fn read_cell_width(
    node: &FdtNode<'_, '_>,
    property_name: &str,
    default: usize,
) -> Result<usize, PcieError> {
    let Some(property) = node.property(property_name) else {
        return Ok(default);
    };

    let value = read_be_cell(property.value)?;

    usize::try_from(value).map_err(|_| PcieError::InvalidCellWidth)
}

/// Reads a big-endian address or size represented by one or two cells.
fn read_u64_cells(bytes: &[u8]) -> Result<u64, PcieError> {
    if bytes.is_empty() || bytes.len() > 8 || bytes.len() % 4 != 0 {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let mut value = 0u64;

    for chunk in bytes.chunks_exact(4) {
        value = value
            .checked_shl(32)
            .ok_or(PcieError::AddressOverflow)?;

        value |= read_be_cell(chunk)? as u64;
    }

    Ok(value)
}

/// Checks whether the node contains the requested compatible string.
fn has_compatible(node: &FdtNode<'_, '_>, compatible: &str) -> bool {
    let Some(property) = node.property("compatible") else {
        return false;
    };

    property.value.split(|byte| *byte == 0).any(|entry| {
        entry == compatible.as_bytes()
    })
}

/// Reads the first register address using the parent bus's cell widths.
fn read_register_base(
    node: &FdtNode<'_, '_>,
    parent_widths: CellWidths,
) -> Result<u64, PcieError> {
    let property = node.property("reg").ok_or(PcieError::MissingReg)?;

    if parent_widths.address == 0
        || parent_widths.address > 2
        || parent_widths.size > 2
    {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let address_bytes = parent_widths.address * 4;
    let size_bytes = parent_widths.size * 4;
    let entry_size = address_bytes
        .checked_add(size_bytes)
        .ok_or(PcieError::AddressOverflow)?;

    if entry_size == 0 || property.value.len() < entry_size {
        return Err(PcieError::InvalidReg);
    }

    read_u64_cells(&property.value[..address_bytes])
}

/// Parses the PCIe host's dma-ranges property.
///
/// Each entry consists of:
///     PCI child address | CPU parent address | transfer size
///
/// PCI child addresses contain three cells:
///     phys.hi | address high | address low
///
/// phys.hi is decoded separately because it contains PCI address-space
/// flags and is not part of the 64-bit address itself.
fn parse_dma_ranges(
    node: &FdtNode<'_, '_>,
    parent_widths: CellWidths,
    topology: &mut PcieDmaTopology,
) -> Result<(), PcieError> {
    let property = node
        .property("dma-ranges")
        .ok_or(PcieError::MissingDmaRanges)?;

    let child_widths = CellWidths::from_node(node)?;

    if child_widths.address != 3
        || child_widths.size == 0
        || child_widths.size > 2
        || parent_widths.address == 0
        || parent_widths.address > 2
        || parent_widths.size > 2
    {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let child_address_bytes = child_widths.address * 4;
    let parent_address_bytes = parent_widths.address * 4;
    let size_bytes = child_widths.size * 4;

    let entry_size = child_address_bytes
        .checked_add(parent_address_bytes)
        .and_then(|value| value.checked_add(size_bytes))
        .ok_or(PcieError::AddressOverflow)?;

    if entry_size == 0 || property.value.is_empty() || property.value.len() % entry_size != 0 {
        return Err(PcieError::InvalidDmaRanges);
    }

    for entry in property.value.chunks_exact(entry_size) {
        if topology.raw_dma_cell_count == 0 {
            for (index, cell) in entry.chunks_exact(4).enumerate() {
                if index >= MAX_DMA_CELLS {
                    return Err(PcieError::InvalidDmaRanges);
                }
                topology.raw_dma_cells[index] = read_be_cell(cell)?;
                topology.raw_dma_cell_count += 1;
            }
        }

        let pci_space = read_be_cell(&entry[..4])? & PCI_SPACE_MASK;

        if pci_space != PCI_SPACE_MEM32 && pci_space != PCI_SPACE_MEM64 {
            return Err(PcieError::UnsupportedAddressSpace);
        }

        let pci_address = read_u64_cells(&entry[4..child_address_bytes])?;

        let parent_start = child_address_bytes;
        let parent_end = parent_start + parent_address_bytes;
        let cpu_address = read_u64_cells(&entry[parent_start..parent_end])?;

        let size = read_u64_cells(&entry[parent_end..])?;

        let range = DmaRange::new(pci_address, cpu_address, size);
        topology.add_dma_range(range)?;
    }

    if topology.dma_range_count() == 0 {
        return Err(PcieError::InvalidDmaRanges);
    }

    Ok(())
}

/// Recursively searches the FDT for the BCM2711 PCIe host.
///
/// parent_widths describes the bus containing the current node. It is
/// therefore the correct width for interpreting this node's "reg" and
/// the parent-address portion of its "dma-ranges".
fn find_pcie_host(
    node: FdtNode<'_, '_>,
    parent_widths: CellWidths,
) -> Result<Option<PcieDmaTopology>, PcieError> {
    if has_compatible(&node, PCIE_COMPATIBLE) {
        let register_base = read_register_base(&node, parent_widths)?;
        let mut topology = PcieDmaTopology::new(register_base);

        parse_dma_ranges(&node, parent_widths, &mut topology)?;

        return Ok(Some(topology));
    }

    let child_widths = CellWidths::from_node(&node)?;

    for child in node.children() {
        if let Some(topology) = find_pcie_host(child, child_widths)? {
            return Ok(Some(topology));
        }
    }

    Ok(None)
}

/// Discovers the BCM2711 PCIe host and its DMA address translations.
///
/// `fdt_address` and `fdt_size` must refer to the validated bootloader-provided
/// FDT blob. This function performs no PCIe register access or hardware setup.
pub fn discover(
    fdt_address: usize,
    fdt_size: usize,
) -> Result<PcieDmaTopology, PcieError> {
    if fdt_address == 0 {
        return Err(PcieError::NullFdtAddress);
    }

    if fdt_size < FDT_HEADER_SIZE || fdt_size > isize::MAX as usize {
        return Err(PcieError::InvalidFdtSize);
    }

    let end_address = fdt_address
        .checked_add(fdt_size)
        .ok_or(PcieError::InvalidFdtSize)?;

    if end_address <= fdt_address {
        return Err(PcieError::InvalidFdtSize);
    }

    let pointer = fdt_address as *const u8;

    let magic = unsafe {
        u32::from_be(ptr::read_unaligned(pointer.cast::<u32>()))
    };

    let total_size = unsafe {
        u32::from_be(ptr::read_unaligned(pointer.add(4).cast::<u32>())) as usize
    };

    if magic != FDT_MAGIC {
        return Err(PcieError::InvalidFdtHeader);
    }

    if total_size < FDT_HEADER_SIZE
        || total_size > fdt_size
        || total_size > isize::MAX as usize
    {
        return Err(PcieError::InvalidFdtSize);
    }

    let blob = unsafe {
        core::slice::from_raw_parts(pointer, total_size)
    };

    let tree = Fdt::new(blob).map_err(|_| PcieError::InvalidFdtBlob)?;

    let root = tree.find_node("/").ok_or(PcieError::InvalidFdtBlob)?;

    let root_widths = CellWidths::from_node(&root)?;

    find_pcie_host(root, root_widths)?
        .ok_or(PcieError::HostNotFound)
}