# Amborvyn Desktop

**A bare-metal AArch64 operating system for the Raspberry Pi 4 Model B.**

**Development is currently parked to focus on the x86-64 implementation for the ease of demonstration purposes of the developer**

Amborvyn is an experimental operating-system project focused on low-level systems engineering, hardware initialization, memory management, peripheral communication and eventually a desktop environment.

The project is being developed from the ground up, with an emphasis on explicit hardware control, modular architecture, deterministic initialization and observable diagnostics.

---

## Project Goals

- Build a custom AArch64 operating system.
- Establish a reliable hardware initialization sequence.
- Implement physical memory management and virtual memory.
- Develop native peripheral drivers.
- Support PCIe and USB mass-storage devices.
- Build a graphical desktop environment.
- Maintain a modular architecture separating platform-specific and generic drivers.

## Target Hardware

| Component | Target |
|---|---|
| Board | Raspberry Pi 4 Model B |
| SoC | Broadcom BCM2711 |
| Architecture | AArch64 |
| CPU | Quad-core Cortex-A72 |
| RAM | 4 GB |
| PCIe endpoint | VIA VL805 |
| USB controller | xHCI |
| Display target | 1080 × 2400 logical portrait framebuffer |

The initial hardware development target is the Raspberry Pi 4 Model B.

## Architecture

Amborvyn follows a layered architecture.

```text
                 AMBORVYN DESKTOP
                        |
          +-------------+-------------+
          |                           |
       STARTUP                    KERNEL CORE
          |                           |
    Hardware Discovery          Memory Management
    Initialization              Exception Handling
    Diagnostics                 Scheduling (planned)
          |                           |
          +-------------+-------------+
                        |
                  PLATFORM LAYER
                        |
                  BCM2711 SUPPORT
                        |
          +-------------+-------------+
          |             |             |
        MMIO           PCIe        Memory Map
          |             |             |
          |       Root Complex       |
          |             |             |
          |           VL805           |
          |             |             |
          |           xHCI            |
          |             |             |
          +-------------+-------------+
                        |
                   DRIVER LAYER
                        |
                Generic PCI / USB
```

### Platform Layer

Platform-specific functionality resides under:

```text
src/platform/bcm2711/
```

This layer handles BCM2711-specific hardware initialization and register access.

Current components include:

- `mmio.rs` — bounded, ordered 32-bit MMIO access.
- `pcie.rs` — PCIe device-tree topology and address-range parsing.
- `pcie_host.rs` — PCIe root-complex initialization, reset sequencing, inbound/outbound windows and link validation.

### Driver Layer

Generic device functionality is separated from platform-specific implementation.

```text
src/drivers/
├── pci/
│   ├── config.rs
│   └── enumeration.rs
└── usb/
    └── xhci/
```

The PCI subsystem provides:

- PCI configuration-space access.
- Bus/device/function addressing.
- Device identification.
- PCI BAR decoding.
- Endpoint inspection.
- VL805 identification.

The USB subsystem is intended to provide a generic xHCI implementation.

### Startup and Diagnostics

Startup coordinates hardware discovery, initialization and subsystem tests.

The persistent **Amborvyn Boot Summary** provides a consolidated view of initialization results and hardware diagnostics.

The goal is to make important subsystem states observable without depending on transient serial or HDMI output.

---

## Memory Management

Memory management is a foundational part of Amborvyn.

The project includes:

- Device-tree-based memory discovery.
- Physical memory-region tracking.
- Reserved-memory handling.
- Buddy allocator integration.
- AArch64 MMU initialization.
- Device memory mapping.

The PCIe subsystem also distinguishes CPU physical addresses from PCIe bus addresses.

DMA address translation is derived from the device-tree `dma-ranges` property. CPU pointers must not be treated as PCIe DMA addresses without the appropriate translation.

---

## PCIe Development

The Raspberry Pi 4 exposes its external PCIe interface through the BCM2711 PCIe controller, connected to the VIA VL805 USB controller.

The current development sequence is:

1. Discover PCIe topology through the device tree.
2. Translate the PCIe controller register address.
3. Initialize the BCM2711 bridge and SerDes.
4. Configure inbound DMA address translation.
5. Configure outbound PCIe address translation.
6. Validate PCIe root-complex and link status.
7. Access PCI configuration space.
8. Identify the VL805 endpoint.
9. Initialize the xHCI controller.
10. Develop USB device and mass-storage support.

Hardware initialization is intentionally staged. PCIe configuration-space transactions must not be attempted before the link is validated.

---

## Development Environment

The project is developed on Linux using an AArch64 bare-metal Rust toolchain.

The build system is Makefile-based.

### Build

From the project root:

```bash
make clean && make
```

### Development Principles

- Keep platform-specific code separate from generic drivers.
- Prefer bounded MMIO access over unrestricted register pointers.
- Use ordered 32-bit accesses for BCM2711 PCIe controller registers.
- Validate address ranges before programming hardware.
- Avoid heap allocation in early hardware initialization.
- Preserve existing diagnostics when extending subsystems.
- Keep initialization stages independently testable.
- Make important initialization results visible in the persistent boot summary.

---

## Current Development Status

| Subsystem | Status |
|---|---|
| AArch64 kernel foundation | Under development |
| Startup diagnostics | Implemented |
| Device-tree discovery | Implemented |
| BCM2711 MMIO abstraction | Implemented |
| Physical memory discovery | Implemented |
| Buddy allocator | Integrated |
| MMU initialization | Integrated |
| PCIe topology parsing | Implemented |
| PCIe inbound-window configuration | Implemented |
| PCIe outbound-window configuration | Implemented; hardware integration pending |
| PCIe root-complex validation | Under integration |
| PCI configuration access | Implemented |
| VL805 identification | Implemented; hardware validation pending |
| xHCI initialization | Planned |
| USB mass storage | Planned |
| Desktop environment | Planned |

*Status describes the current development implementation, not necessarily verified operation on physical hardware.*

---

## Project Structure

```text
amborvyn-desktop/
├── src/
│   ├── startup.rs
│   ├── startup/
│   │   └── test_pcie.rs
│   ├── platform/
│   │   └── bcm2711/
│   │       ├── mmio.rs
│   │       ├── pcie.rs
│   │       └── pcie_host.rs
│   └── drivers/
│       ├── pci/
│       │   ├── config.rs
│       │   └── enumeration.rs
│       └── usb/
│           └── xhci/
├── Makefile
└── README.md
```

Additional kernel, memory-management and architecture-specific modules are maintained within the source tree.

---

## Project Philosophy

Amborvyn is being developed around three principles:

**1. Hardware transparency**

Hardware initialization should be explicit, validated and observable.

**2. Architectural separation**

Generic operating-system functionality should not depend unnecessarily on individual SoC implementations.

**3. Incremental correctness**

Each subsystem should establish a verifiable foundation for the next one. Hardware should only be accessed after its prerequisites have been validated.

---

## License

License and redistribution terms: to be determined.