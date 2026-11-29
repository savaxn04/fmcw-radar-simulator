//! Windows portable shortcut; the executable path is passed as data, never code.
#[cfg(windows)]
pub fn create() -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let script = r#"
$ErrorActionPreference = 'Stop'
$exe = $env:RADAR_SHORTCUT_EXECUTABLE
$desktop = [Environment]::GetFolderPath('Desktop')
if (-not (Test-Path -LiteralPath $desktop -PathType Container)) { throw 'Desktop folder unavailable' }
$path = Join-Path $desktop 'FMCW Radar Simulator.lnk'
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($path)
if ((Test-Path -LiteralPath $path) -and $link.TargetPath -ne $exe) {
    throw 'A shortcut to a different location already exists. Rename it before creating this shortcut.'
}
$link.TargetPath = $exe
$link.WorkingDirectory = Split-Path -LiteralPath $exe
$link.IconLocation = "$exe,0"
$link.Description = 'FMCW Radar Simulator'
$link.Save()
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Write-Output $path
"#;
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("RADAR_SHORTCUT_EXECUTABLE", exe)
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().into())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().into())
    }
}

#[cfg(not(windows))]
pub fn create() -> Result<String, String> {
    Err("Windows shortcuts are supported on Windows only.".into())
}
