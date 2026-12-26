# Dựng bộ công cụ biên dịch vào .cong-cu\bin, chỉ từ hai nguồn: tệp chính thức trong bộ Rust GNU
# và scripts\windres.rs. Chạy lại bao nhiêu lần cũng được; tệp nào đã đúng thì giữ nguyên.
$ErrorActionPreference = "Stop"

$toolchain = "stable-x86_64-pc-windows-gnu"
$binDir = Join-Path (Split-Path -Parent $PSScriptRoot) ".cong-cu\bin"
New-Item -ItemType Directory -Path $binDir -Force | Out-Null

$sysroot = (& rustc "+$toolchain" --print sysroot).Trim()
if ($LASTEXITCODE -ne 0) { throw "Thieu bo Rust GNU. Chay: rustup toolchain install $toolchain" }
$rustBin = Join-Path $sysroot "lib\rustlib\x86_64-pc-windows-gnu\bin"

# llvm-ar tự đóng vai ar hay dlltool theo tên tệp; rust-lld tự đóng vai ld
$copies = [ordered]@{ "ar.exe" = "llvm-ar.exe"; "dlltool.exe" = "llvm-ar.exe"; "ld.exe" = "rust-lld.exe" }
foreach ($name in $copies.Keys) {
    $source = Join-Path $rustBin $copies[$name]
    if (-not (Test-Path $source)) { throw "Thieu $source. Chay: rustup component add llvm-tools --toolchain $toolchain" }
    $target = Join-Path $binDir $name
    if (-not (Test-Path $target) -or (Get-FileHash $target).Hash -ne (Get-FileHash $source).Hash) {
        Copy-Item $source $target -Force
    }
}

# windres dựng lại khi mã nguồn hoặc bộ Rust đổi, hoặc khi tệp .exe không còn đúng bản đã dựng
$windres = Join-Path $binDir "windres.exe"
$stampFile = Join-Path $binDir "windres.txt"
$sourceFile = Join-Path $PSScriptRoot "windres.rs"
$wanted = "$((Get-FileHash $sourceFile).Hash) $(& rustc "+$toolchain" --version)"
$current = if ((Test-Path $windres) -and (Test-Path $stampFile)) { (Get-Content $stampFile -Raw).Trim() } else { "" }
if (-not $current -or $current -ne "$wanted $((Get-FileHash $windres).Hash)") {
    & rustc "+$toolchain" --edition 2021 -O -C "link-arg=-B$binDir" $sourceFile -o $windres
    if ($LASTEXITCODE -ne 0) { throw "Khong bien dich duoc windres.rs" }
    "$wanted $((Get-FileHash $windres).Hash)" | Set-Content $stampFile -Encoding ASCII
}
Write-Output $binDir
