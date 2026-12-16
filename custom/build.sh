#!/usr/bin/env bash
# Builds topbar.exe, reshell.exe, rtaskmgr-win32.exe and rust-explorer.exe (with Windows' own Explorer icon) into custom/out. Git Bash, no admin.
# Uses the portable toolchain in $TOOLCHAIN (default: ../toolchain next to the repo) when there is one, else cargo from PATH.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; root="$(dirname "$here")"
T="${TOOLCHAIN:-$(dirname "$root")/toolchain}"
if [ -d "$T/cargo/bin" ]; then
  W="$(cygpath -m "$T")"; export RUSTUP_HOME="$W/rustup" CARGO_HOME="$W/cargo"
  m="$(ls -d "$T"/mingw/*/ | head -1)"; export PATH="$T/cargo/bin:${m}bin:$PATH"
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
fi
cd "$root"; cargo build --release --locked -p topbar -p reshell -p rtaskmgr-win32 -p rust-explorer
mkdir -p "$here/out"; cp target/release/{topbar,reshell,rtaskmgr-win32}.exe "$here/out/"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$here/explorer-icon.ps1")" -Source "$(cygpath -w "$root/target/release/rust-explorer.exe")"
ls -la "$here/out"
