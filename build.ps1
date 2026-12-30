param(
    [switch] $Test,
    [switch] $DesktopTest
)
$ErrorActionPreference = 'Stop'
$originalPath = $env:PATH
$originalCargo = $env:CARGO_HOME
$originalRustup = $env:RUSTUP_HOME
Push-Location -LiteralPath $PSScriptRoot
try {
    $local = Join-Path $env:LOCALAPPDATA 'FastKey\toolchain'
    if (!(Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path -LiteralPath "$local\cargo\bin\cargo.exe")) {
        $env:CARGO_HOME = Join-Path $local 'cargo'
        $env:RUSTUP_HOME = Join-Path $local 'rustup'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    if ((rustc -vV) -match 'host: .*windows-gnu' -and (Test-Path -LiteralPath 'C:\msys64\ucrt64\bin\dlltool.exe')) {
        $env:PATH = "C:\msys64\ucrt64\bin;$env:PATH"
    }
    if ($Test -or $DesktopTest) {
        cargo test --release --locked
        if ($LASTEXITCODE) { throw 'Tests failed' }
    }
    if ($DesktopTest) {
        cargo test --release --locked --test typing -- --ignored --nocapture
        if ($LASTEXITCODE) { throw 'Desktop test failed' }
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Build failed' }
    $target = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $dist = New-Item -Path 'dist' -ItemType Directory -Force
    $built = Join-Path $target 'release\fastkey.exe'
    $destination = Join-Path $dist.FullName 'FastKey.exe'
    if (!(Test-Path -LiteralPath $destination) -or (Get-FileHash -LiteralPath $built).Hash -ne (Get-FileHash -LiteralPath $destination).Hash) {
        if (Get-Process FastKey -ErrorAction SilentlyContinue | Where-Object Path -eq $destination) {
            throw 'Exit FastKey from the tray before replacing the running executable.'
        }
        Copy-Item -LiteralPath $built -Destination $destination -Force
    }
    Get-Item -LiteralPath "$dist\FastKey.exe" | Select-Object FullName,Length
} finally {
    $env:PATH = $originalPath
    $env:CARGO_HOME = $originalCargo
    $env:RUSTUP_HOME = $originalRustup
    Pop-Location
}
