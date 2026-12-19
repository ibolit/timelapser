.PHONY: yosemite

yosemite:
	rm -f Cargo.lock
	MACOSX_DEPLOYMENT_TARGET=10.10 cargo +1.73.0 build --release --target x86_64-apple-darwin
