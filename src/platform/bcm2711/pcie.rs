/*
 * Filename: pcie.rs
 * Purpose: Discovers BCM2711 PCIe DMA translations, outbound address
 *          mappings, register addresses and SCB memory sizes from FDT.
 */

use core::ptr;
use fdt::{node::FdtNode, Fdt};

const FDT_MAGIC: u32 = 0xD00D_FEED;
const FDT_HEADER_SIZE: usize = 40;
const PCIE_COMPATIBLE: &str = "brcm,bcm2711-pcie";
const MAX_DMA_RANGES: usize = 8;
const MAX_OUTBOUND_RANGES: usize = 3;
const MAX_DMA_CELLS: usize = 7;
const MAX_MEMC: usize = 3;
const PCI_SPACE_MASK: u32 = 0x0300_0000;
const PCI_SPACE_IO: u32 = 0x0100_0000;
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
    MissingRanges,
    InvalidCellWidth,
    InvalidProperty,
    InvalidReg,
    InvalidDmaRanges,
    InvalidRanges,
    UnsupportedAddressSpace,
    UnsupportedAddressWidth,
    TooManyDmaRanges,
    TooManyOutboundRanges,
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
        Self { pci_base, cpu_base, size }
    }

    pub const fn is_valid(&self) -> bool {
        self.size != 0 && self.pci_base.checked_add(self.size).is_some() && self.cpu_base.checked_add(self.size).is_some()
    }

    /// Translates a CPU physical address into its PCIe DMA address.
    pub fn cpu_to_pci(&self, cpu_address: u64) -> Option<u64> {
        if !self.is_valid() || cpu_address < self.cpu_base { return None; }
        let offset = cpu_address.checked_sub(self.cpu_base)?;
        if offset >= self.size { return None; }
        self.pci_base.checked_add(offset)
    }

    /// Translates a PCIe DMA address into its CPU physical address.
    pub fn pci_to_cpu(&self, pci_address: u64) -> Option<u64> {
        if !self.is_valid() || pci_address < self.pci_base { return None; }
        let offset = pci_address.checked_sub(self.pci_base)?;
        if offset >= self.size { return None; }
        self.cpu_base.checked_add(offset)
    }
}

/// CPU-to-PCIe address translation used by outbound PCIe windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutboundRange {
    /// PCIe bus address exposed by this window.
    pub pci_base: u64,
    /// CPU physical address mapped to the PCIe bus address.
    pub cpu_base: u64,
    /// Number of bytes covered by this window.
    pub size: u64,
}

impl OutboundRange {
    pub const fn new(pci_base: u64, cpu_base: u64, size: u64) -> Self {
        Self { pci_base, cpu_base, size }
    }

    pub const fn is_valid(&self) -> bool {
        self.size != 0 && self.pci_base.checked_add(self.size).is_some() && self.cpu_base.checked_add(self.size).is_some()
    }

    /// Translates a CPU physical address into its PCIe bus address.
    pub fn cpu_to_pci(&self, cpu_address: u64) -> Option<u64> {
        if !self.is_valid() || cpu_address < self.cpu_base { return None; }
        let offset = cpu_address.checked_sub(self.cpu_base)?;
        if offset >= self.size { return None; }
        self.pci_base.checked_add(offset)
    }

    /// Translates a PCIe bus address into its CPU physical address.
    pub fn pci_to_cpu(&self, pci_address: u64) -> Option<u64> {
        if !self.is_valid() || pci_address < self.pci_base { return None; }
        let offset = pci_address.checked_sub(self.pci_base)?;
        if offset >= self.size { return None; }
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
    outbound_ranges: [OutboundRange; MAX_OUTBOUND_RANGES],
    outbound_range_count: usize,
    scb_sizes: [u64; MAX_MEMC],
    scb_size_count: usize,
    scb_sizes_inferred: bool,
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
            outbound_ranges: [OutboundRange::default(); MAX_OUTBOUND_RANGES],
            outbound_range_count: 0,
            scb_sizes: [0; MAX_MEMC],
            scb_size_count: 0,
            scb_sizes_inferred: false,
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

    /// Returns the discovered outbound CPU-to-PCIe memory windows.
    pub fn outbound_ranges(&self) -> &[OutboundRange] {
        &self.outbound_ranges[..self.outbound_range_count]
    }

    pub fn outbound_range_count(&self) -> usize {
        self.outbound_range_count
    }

    /// Translates a CPU physical address using an outbound window.
    pub fn cpu_to_pci_outbound(&self, cpu_address: u64) -> Option<u64> {
        self.outbound_ranges().iter().find_map(|range| range.cpu_to_pci(cpu_address))
    }

    /// Translates a PCIe bus address using an outbound window.
    pub fn pci_to_cpu_outbound(&self, pci_address: u64) -> Option<u64> {
        self.outbound_ranges().iter().find_map(|range| range.pci_to_cpu(pci_address))
    }

    /// Returns the discovered or inferred SCB memory-controller sizes.
    pub fn scb_sizes(&self) -> &[u64] {
        &self.scb_sizes[..self.scb_size_count]
    }

    pub fn scb_size_count(&self) -> usize {
        self.scb_size_count
    }

    /// Indicates whether SCB sizes came from the FDT or were inferred.
    pub fn scb_sizes_inferred(&self) -> bool {
        self.scb_sizes_inferred
    }

    /// Returns the aggregate SCB size.
    pub fn total_scb_size(&self) -> Option<u64> {
        self.scb_sizes().iter().try_fold(0u64, |total, size| total.checked_add(*size))
    }

    /// Translates a CPU physical address using discovered DMA windows.
    pub fn cpu_to_pci(&self, cpu_address: u64) -> Option<u64> {
        self.dma_ranges().iter().find_map(|range| range.cpu_to_pci(cpu_address))
    }

    /// Translates a PCIe DMA address using discovered DMA windows.
    pub fn pci_to_cpu(&self, pci_address: u64) -> Option<u64> {
        self.dma_ranges().iter().find_map(|range| range.pci_to_cpu(pci_address))
    }

    fn add_dma_range(&mut self, range: DmaRange) -> Result<(), PcieError> {
        if !range.is_valid() { return Err(PcieError::InvalidDmaRanges); }
        if self.dma_range_count >= MAX_DMA_RANGES { return Err(PcieError::TooManyDmaRanges); }
        self.dma_ranges[self.dma_range_count] = range;
        self.dma_range_count += 1;
        Ok(())
    }

    fn add_outbound_range(&mut self, range: OutboundRange) -> Result<(), PcieError> {
        if !range.is_valid() { return Err(PcieError::InvalidRanges); }
        if self.outbound_range_count >= MAX_OUTBOUND_RANGES { return Err(PcieError::TooManyOutboundRanges); }
        self.outbound_ranges[self.outbound_range_count] = range;
        self.outbound_range_count += 1;
        Ok(())
    }

    fn add_scb_size(&mut self, size: u64) -> Result<(), PcieError> {
        if size < (1 << 15) || !size.is_power_of_two() { return Err(PcieError::InvalidProperty); }
        if self.scb_size_count >= MAX_MEMC { return Err(PcieError::InvalidProperty); }
        self.scb_sizes[self.scb_size_count] = size;
        self.scb_size_count += 1;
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
        Self { address: 2, size: 1 }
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
    if bytes.len() != 4 { return Err(PcieError::InvalidProperty); }
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Reads a node's cell-width property without using cell_sizes().
fn read_cell_width(node: &FdtNode<'_, '_>, property_name: &str, default: usize) -> Result<usize, PcieError> {
    let Some(property) = node.property(property_name) else { return Ok(default); };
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
        value = value.checked_shl(32).ok_or(PcieError::AddressOverflow)?;
        value |= read_be_cell(chunk)? as u64;
    }
    Ok(value)
}

/// Checks whether the node contains the requested compatible string.
fn has_compatible(node: &FdtNode<'_, '_>, compatible: &str) -> bool {
    let Some(property) = node.property("compatible") else { return false; };
    property.value.split(|byte| *byte == 0).any(|entry| entry == compatible.as_bytes())
}

/// Reads and translates the first PCIe register address through the
/// BCM2711 SCB bus address window into CPU physical address space.
fn read_register_base(node: &FdtNode<'_, '_>, parent_widths: CellWidths) -> Result<u64, PcieError> {
    const SCB_CHILD_BASE: u64 = 0x7C00_0000;
    const SCB_CPU_BASE: u64 = 0xFC00_0000;
    const SCB_WINDOW_SIZE: u64 = 0x0380_0000;

    let property = node.property("reg").ok_or(PcieError::MissingReg)?;
    if parent_widths.address == 0 || parent_widths.address > 2 || parent_widths.size > 2 {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let address_bytes = parent_widths.address * 4;
    let size_bytes = parent_widths.size * 4;
    let entry_size = address_bytes.checked_add(size_bytes).ok_or(PcieError::AddressOverflow)?;
    if entry_size == 0 || property.value.len() < entry_size {
        return Err(PcieError::InvalidReg);
    }

    let bus_address = read_u64_cells(&property.value[..address_bytes])?;
    let offset = bus_address.checked_sub(SCB_CHILD_BASE).ok_or(PcieError::InvalidReg)?;
    if offset >= SCB_WINDOW_SIZE { return Err(PcieError::InvalidReg); }
    SCB_CPU_BASE.checked_add(offset).ok_or(PcieError::AddressOverflow)
}

/// Parses the PCIe host's dma-ranges property.
///
/// Each entry consists of:
/// PCI child address | CPU parent address | transfer size.
fn parse_dma_ranges(node: &FdtNode<'_, '_>, parent_widths: CellWidths, topology: &mut PcieDmaTopology) -> Result<(), PcieError> {
    let property = node.property("dma-ranges").ok_or(PcieError::MissingDmaRanges)?;
    let child_widths = CellWidths::from_node(node)?;

    if child_widths.address != 3 || child_widths.size == 0 || child_widths.size > 2 || parent_widths.address == 0 || parent_widths.address > 2 || parent_widths.size > 2 {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let child_address_bytes = child_widths.address * 4;
    let parent_address_bytes = parent_widths.address * 4;
    let size_bytes = child_widths.size * 4;
    let entry_size = child_address_bytes.checked_add(parent_address_bytes).and_then(|value| value.checked_add(size_bytes)).ok_or(PcieError::AddressOverflow)?;

    if entry_size == 0 || property.value.is_empty() || property.value.len() % entry_size != 0 {
        return Err(PcieError::InvalidDmaRanges);
    }

    for entry in property.value.chunks_exact(entry_size) {
        if topology.raw_dma_cell_count == 0 {
            for (index, cell) in entry.chunks_exact(4).enumerate() {
                if index >= MAX_DMA_CELLS { return Err(PcieError::InvalidDmaRanges); }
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

        topology.add_dma_range(DmaRange::new(pci_address, cpu_address, size))?;
    }

    if topology.dma_range_count() == 0 { return Err(PcieError::InvalidDmaRanges); }
    Ok(())
}

/// Parses the PCIe host's ranges property.
///
/// Each entry consists of:
/// PCI child address | CPU parent address | transfer size.
///
/// PCI child addresses contain three cells:
/// phys.hi | address high | address low.
///
/// I/O-space entries are ignored because the BCM2711 outbound
/// memory-window setup in this driver handles memory-space mappings.
fn parse_outbound_ranges(node: &FdtNode<'_, '_>, parent_widths: CellWidths, topology: &mut PcieDmaTopology) -> Result<(), PcieError> {
    let property = node.property("ranges").ok_or(PcieError::MissingRanges)?;
    let child_widths = CellWidths::from_node(node)?;

    if child_widths.address != 3 || child_widths.size == 0 || child_widths.size > 2 || parent_widths.address == 0 || parent_widths.address > 2 {
        return Err(PcieError::UnsupportedAddressWidth);
    }

    let child_address_bytes = child_widths.address * 4;
    let parent_address_bytes = parent_widths.address * 4;
    let size_bytes = child_widths.size * 4;
    let entry_size = child_address_bytes.checked_add(parent_address_bytes).and_then(|value| value.checked_add(size_bytes)).ok_or(PcieError::AddressOverflow)?;

    if entry_size == 0 || property.value.is_empty() || property.value.len() % entry_size != 0 {
        return Err(PcieError::InvalidRanges);
    }

    for entry in property.value.chunks_exact(entry_size) {
        let pci_space = read_be_cell(&entry[..4])? & PCI_SPACE_MASK;

        if pci_space == PCI_SPACE_IO { continue; }
        if pci_space != PCI_SPACE_MEM32 && pci_space != PCI_SPACE_MEM64 {
            return Err(PcieError::UnsupportedAddressSpace);
        }

        let pci_address = read_u64_cells(&entry[4..child_address_bytes])?;
        let parent_start = child_address_bytes;
        let parent_end = parent_start + parent_address_bytes;
        let cpu_address = read_u64_cells(&entry[parent_start..parent_end])?;
        let size = read_u64_cells(&entry[parent_end..])?;

        if pci_space == PCI_SPACE_MEM32 && pci_address.checked_add(size).filter(|end| *end <= 0x1_0000_0000).is_none() {
            return Err(PcieError::InvalidRanges);
        }

        topology.add_outbound_range(OutboundRange::new(pci_address, cpu_address, size))?;
    }

    if topology.outbound_range_count() == 0 { return Err(PcieError::InvalidRanges); }
    Ok(())
}

/// Parses BCM2711 system-controller memory-controller sizes.
///
/// The brcm,scb-sizes property contains one to three 64-bit values.
/// When absent, the Linux-compatible fallback derives one power-of-two
/// viewport from the aggregate DMA aperture.
fn parse_scb_sizes(node: &FdtNode<'_, '_>, topology: &mut PcieDmaTopology) -> Result<(), PcieError> {
    let Some(property) = node.property("brcm,scb-sizes") else {
        let total_dma_size = topology.dma_ranges().iter().try_fold(0u64, |total, range| {
            total.checked_add(range.size).ok_or(PcieError::AddressOverflow)
        })?;

        if total_dma_size == 0 { return Err(PcieError::InvalidDmaRanges); }

        let inferred_size = total_dma_size.checked_next_power_of_two().ok_or(PcieError::AddressOverflow)?;
        topology.add_scb_size(inferred_size)?;
        topology.scb_sizes_inferred = true;
        return Ok(());
    };

    if property.value.is_empty() || property.value.len() % 8 != 0 {
        return Err(PcieError::InvalidProperty);
    }

    let count = property.value.len() / 8;
    if count == 0 || count > MAX_MEMC { return Err(PcieError::InvalidProperty); }

    for entry in property.value.chunks_exact(8) {
        let size = read_u64_cells(entry)?;
        topology.add_scb_size(size)?;
    }

    topology.scb_sizes_inferred = false;
    Ok(())
}

/// Recursively searches the FDT for the BCM2711 PCIe host.
///
/// parent_widths describes the bus containing the current node. It is
/// therefore the correct width for interpreting this node's reg,
/// dma-ranges and ranges parent-address fields.
fn find_pcie_host(node: FdtNode<'_, '_>, parent_widths: CellWidths) -> Result<Option<PcieDmaTopology>, PcieError> {
    if has_compatible(&node, PCIE_COMPATIBLE) {
        let register_base = read_register_base(&node, parent_widths)?;
        let mut topology = PcieDmaTopology::new(register_base);

        parse_dma_ranges(&node, parent_widths, &mut topology)?;
        parse_outbound_ranges(&node, parent_widths, &mut topology)?;
        parse_scb_sizes(&node, &mut topology)?;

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

/// Discovers the BCM2711 PCIe host and its address translations.
///
/// fdt_address and fdt_size must refer to the bootloader-provided FDT blob.
/// This function performs no PCIe register access or hardware setup.
pub fn discover(fdt_address: usize, fdt_size: usize) -> Result<PcieDmaTopology, PcieError> {
    if fdt_address == 0 { return Err(PcieError::NullFdtAddress); }
    if fdt_size < FDT_HEADER_SIZE || fdt_size > isize::MAX as usize {
        return Err(PcieError::InvalidFdtSize);
    }

    let end_address = fdt_address.checked_add(fdt_size).ok_or(PcieError::InvalidFdtSize)?;
    if end_address <= fdt_address { return Err(PcieError::InvalidFdtSize); }

    let pointer = fdt_address as *const u8;
    let magic = unsafe { u32::from_be(ptr::read_unaligned(pointer.cast::<u32>())) };
    let total_size = unsafe { u32::from_be(ptr::read_unaligned(pointer.add(4).cast::<u32>())) as usize };

    if magic != FDT_MAGIC { return Err(PcieError::InvalidFdtHeader); }
    if total_size < FDT_HEADER_SIZE || total_size > fdt_size || total_size > isize::MAX as usize {
        return Err(PcieError::InvalidFdtSize);
    }

    let blob = unsafe { core::slice::from_raw_parts(pointer, total_size) };
    let tree = Fdt::new(blob).map_err(|_| PcieError::InvalidFdtBlob)?;
    let root = tree.find_node("/").ok_or(PcieError::InvalidFdtBlob)?;
    let root_widths = CellWidths::from_node(&root)?;

    find_pcie_host(root, root_widths)?.ok_or(PcieError::HostNotFound)
}