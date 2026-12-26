param(
    [switch]$SkipTests,
    # Chỉ để dựng thử khi chưa commit; bản phát hành phải dựng từ mã đã commit
    [switch]$ChoPhepChuaCommit
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$tauriDir = Join-Path $repoRoot "src-tauri"
$releaseOutDir = Join-Path $repoRoot "release"
$pkg = Get-Content (Join-Path $repoRoot "package.json") -Raw | ConvertFrom-Json
$version = $pkg.version

Write-Host "=== SysSweep v$version Release Build ===" -ForegroundColor Cyan

# So phien ban nam o package.json; tauri.conf.json tro toi do, rieng Cargo.toml phai ghi tay
$cargoVersion = [regex]::Match((Get-Content (Join-Path $tauriDir "Cargo.toml") -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
if ($cargoVersion -ne $version) { throw "package.json ghi $version nhung Cargo.toml ghi $cargoVersion" }

$dirty = @(& git -C $repoRoot status --porcelain)
if ($LASTEXITCODE -ne 0) { throw "Khong doc duoc trang thai git" }
if ($dirty.Count -and -not $ChoPhepChuaCommit) { throw "Con $($dirty.Count) tep chua commit, hay commit truoc khi dong goi" }

$BinDir = & (Join-Path $PSScriptRoot "cong-cu.ps1") | Select-Object -Last 1

$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
$env:PATH = "$BinDir;$env:PATH"
# Khong de duong dan cua may dung (ten nguoi dung, thu muc du an) nam lai trong tep phat hanh
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$rustFlags = @("-C", "link-arg=-B$BinDir", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$repoRoot=syssweep")
$env:CARGO_ENCODED_RUSTFLAGS = $rustFlags -join [char]0x1f
$env:TEMP = Join-Path $env:LOCALAPPDATA "Temp"
$env:TMP = $env:TEMP

# 1. Frontend build
Write-Host "[1/5] Build Frontend (tsc + vite)..." -ForegroundColor Yellow
Push-Location $repoRoot
try {
    & npm.cmd run build
    if ($LASTEXITCODE -ne 0) { throw "Frontend build failed" }
} finally {
    Pop-Location
}

# 2. Optional Rust unit tests
if (-not $SkipTests) {
    Write-Host "[2/5] Chay Rust unit tests..." -ForegroundColor Yellow
    Push-Location $tauriDir
    try {
        & cargo test --lib --no-run
        if ($LASTEXITCODE -ne 0) { throw "Cargo test compile failed" }
        $dbgDll = Get-ChildItem "target\debug\build" -Recurse -Filter "WebView2Loader.dll" |
            Where-Object { $_.DirectoryName -match '\\x64$' } | Select-Object -First 1
        $testExe = Get-ChildItem "target\debug" -Recurse -Filter "syssweep_lib-*.exe" |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $dbgDll -or -not $testExe) { throw "Khong tim thay test exe hoac x64 WebView2Loader.dll" }
        Copy-Item $dbgDll.FullName -Destination (Join-Path $testExe.DirectoryName "WebView2Loader.dll") -Force
        & $testExe.FullName
        if ($LASTEXITCODE -ne 0) { throw "Rust unit tests failed" }
    } finally {
        Pop-Location
    }
}

# 3. Compile release binary first and stage x64 WebView2Loader.dll so NSIS & WiX bundle it
Write-Host "[3/5] Bien dich release binary & chuan bi x64 WebView2Loader.dll..." -ForegroundColor Yellow
Push-Location $tauriDir
try {
    & cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed" }
    $relDll = Get-ChildItem "target\release\build" -Recurse -Filter "WebView2Loader.dll" |
        Where-Object { $_.DirectoryName -match '\\x64$' } | Select-Object -First 1
    if (-not $relDll) { throw "Khong tim thay x64 WebView2Loader.dll trong target\release\build" }
    Copy-Item $relDll.FullName -Destination "target\release\WebView2Loader.dll" -Force
} finally {
    Pop-Location
}

# 4. Bundle NSIS (.exe) and WiX (.msi) via Tauri
Write-Host "[4/5] Dong goi NSIS setup.exe & WiX .msi..." -ForegroundColor Yellow
Push-Location $repoRoot
try {
    & npx.cmd tauri build --bundles nsis,msi
    if ($LASTEXITCODE -ne 0) { throw "Tauri bundle build failed" }
} finally {
    Pop-Location
}

# 5. Build single-file Portable.exe & copy all 3 deliverables to release\
Write-Host "[5/5] Dong goi single-file SysSweep-$version-Portable.exe vao release\..." -ForegroundColor Yellow
New-Item -ItemType Directory -Path $releaseOutDir -Force | Out-Null

$relTargetDir = Join-Path $tauriDir "target\release"
$icoPath = (Join-Path $tauriDir "icons\icon.ico").Replace("\", "\\")
$tmpRc = Join-Path $env:TEMP "syssweep_portable_$version.rc"
$tmpRsrcObj = Join-Path $env:TEMP "syssweep_portable_$version.o"
"32512 ICON `"$icoPath`"" | Set-Content -Path $tmpRc -Encoding ASCII
& (Join-Path $BinDir "windres.exe") -i $tmpRc -o $tmpRsrcObj
if ($LASTEXITCODE -ne 0) { throw "windres failed for portable launcher" }

$portableOut = Join-Path $releaseOutDir "SysSweep-$version-Portable.exe"
$env:SYSSWEEP_VERSION = $version
$env:SYSSWEEP_RELEASE_DIR = $relTargetDir
& rustc +stable-x86_64-pc-windows-gnu --edition 2021 -O `
    -C "link-arg=-B$BinDir" `
    -C "link-arg=$tmpRsrcObj" `
    "--remap-path-prefix=$repoRoot=syssweep" `
    (Join-Path $PSScriptRoot "portable-launcher.rs") `
    -o $portableOut
if ($LASTEXITCODE -ne 0) { throw "Portable launcher compile failed" }

# Ban 1.2.0 tro ve truoc thieu bieu tuong va thong tin phien ban trong syssweep.exe ma khong ai hay
$appInfo = (Get-Item (Join-Path $relTargetDir "syssweep.exe")).VersionInfo
if ($appInfo.ProductVersion -ne $version) { throw "syssweep.exe thieu thong tin phien ban ($($appInfo.ProductVersion))" }
foreach ($f in @((Join-Path $relTargetDir "syssweep.exe"), $portableOut)) {
    $raw = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($f))
    foreach ($p in @($env:USERPROFILE, $repoRoot)) {
        if ($raw.IndexOf($p, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$(Split-Path $f -Leaf) con chua duong dan cua may dung: $p" }
    }
}
Remove-Item $tmpRc, $tmpRsrcObj -Force -ErrorAction SilentlyContinue

$nsisExe = Get-ChildItem (Join-Path $relTargetDir "bundle\nsis") -Filter "*$version*.exe" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
$msiFile = Get-ChildItem (Join-Path $relTargetDir "bundle\msi") -Filter "*$version*.msi" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $nsisExe) { throw "Khong tim thay NSIS installer trong bundle\nsis" }
if (-not $msiFile) { throw "Khong tim thay MSI installer trong bundle\msi" }

Copy-Item $nsisExe.FullName -Destination (Join-Path $releaseOutDir $nsisExe.Name) -Force
Copy-Item $msiFile.FullName -Destination (Join-Path $releaseOutDir $msiFile.Name) -Force

# SHA-256 cua dung 3 tep ban nay, dinh dang "ma  ten-tep" de kiem bang sha256sum -c hoac Get-FileHash
$shaFile = Join-Path $releaseOutDir "SysSweep-$version-SHA256.txt"
$shaLines = @((Split-Path $portableOut -Leaf), $nsisExe.Name, $msiFile.Name) | ForEach-Object {
    $hash = (Get-FileHash -LiteralPath (Join-Path $releaseOutDir $_) -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $_"
}
[System.IO.File]::WriteAllText($shaFile, ($shaLines -join "`n") + "`n")

Write-Host "=== HOAN TAT RELEASE v$version ===" -ForegroundColor Green
Get-ChildItem $releaseOutDir | Select-Object Name, @{Name="MB";Expression={[math]::Round($_.Length/1MB, 2)}}, LastWriteTime | Format-Table -AutoSize
