TARGET := aarch64-unknown-none
ELF := target/$(TARGET)/release/amborvyn-desktop
IMAGE := kernel8.img

.PHONY: all clean inspect

all:
	cargo build --release
	aarch64-linux-gnu-objcopy -O binary $(ELF) $(IMAGE)

inspect:
	aarch64-linux-gnu-readelf -h $(ELF)
	aarch64-linux-gnu-readelf -l $(ELF)
	aarch64-linux-gnu-objdump -d $(ELF) --start-address=0x80000 --stop-address=0x80100

clean:
	cargo clean
	rm -f $(IMAGE)