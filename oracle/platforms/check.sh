#!/usr/bin/env bash
# Cross-check from Linux. Clang and llvm-ar compile ring; no target SDK is linked.
set -euo pipefail
for target in x86_64-pc-windows-gnu aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu; do
    suffix=${target//-/_}
    flags="-ffreestanding -nostdlibinc -DRING_CORE_NOSTDLIBINC=1"
    if [[ $target == *apple-darwin ]]; then
        # cc-rs runs in the dependency directory.
        flags+=" -I$(realpath oracle/platforms/apple)"
    fi
    env "CC_$suffix=clang" "AR_$suffix=llvm-ar" "CFLAGS_$suffix=$flags" cargo check --workspace --tests --target "$target"
done
