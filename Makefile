BIN     = diff-pager
LINUX   = x86_64-unknown-linux-musl
WINDOWS = x86_64-pc-windows-gnu

.PHONY: all mac linux windows setup clean

all: mac linux windows

mac:
	cargo build --release
	@echo "=> target/release/$(BIN)"

linux:
	cargo zigbuild --release --target $(LINUX)
	@echo "=> target/$(LINUX)/release/$(BIN)"

windows:
	cargo zigbuild --release --target $(WINDOWS)
	@echo "=> target/$(WINDOWS)/release/$(BIN).exe"

# 首次使用前运行一次
setup:
	rustup target add $(LINUX) $(WINDOWS)
	cargo install cargo-zigbuild

clean:
	cargo clean
