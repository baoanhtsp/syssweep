# bash scripts/kiem-rust.sh <thư mục kho hoặc worktree> [bộ lọc bài kiểm]
goc="$(cd "$(dirname "$0")/.." && pwd)"
B="$(powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$goc/scripts/cong-cu.ps1")" | tr -d '\r' | tail -1)"
[ -f "$B/windres.exe" ] || { echo "Không dựng được bộ công cụ: $B"; exit 1; }
B="$(cygpath -m "$B")"
export RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-gnu PATH="$(cygpath "$B"):$PATH" RUSTFLAGS="-C link-arg=-B$B"
# Bài kiểm dựng tệp giả trong TEMP; TEMP nằm trong thư mục chứa nhiều dự án thì mọi thứ bị khóa và bài đỏ oan
export TEMP="$LOCALAPPDATA\Temp" TMP="$LOCALAPPDATA\Temp"
cd "$1/src-tauri" || exit 1
cargo test --lib --no-run -j 8 2>&1 | grep -v "Compiling\|Downloaded" | tail -60
[ "${PIPESTATUS[0]}" = 0 ] || exit 1
exe=$(ls -t $(find target/debug -name "syssweep_lib-*.exe") | head -1); dll=$(find target/debug/build -path "*x64*" -name WebView2Loader.dll | head -1)
cp "$dll" "$(dirname "$exe")/"; "$exe" ${2:+"$2"} 2>&1 | tail -80
