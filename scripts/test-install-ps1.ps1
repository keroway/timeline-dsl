# Regression test for install.ps1 (#1145): run the PATH commands it prints and
# check that they only read/write the User scope PATH.
# Download/extract/copy are mocked, so no network or release asset is needed.
# This rewrites the User PATH (restored at the end); intended for CI runners.

$ErrorActionPreference = "Stop"

$installer = Join-Path $PSScriptRoot "..\install.ps1"
$sentinel = "C:\tdsl-process-only-sentinel"

function Invoke-WebRequest {}
function Expand-Archive {}
function Copy-Item {}

function Assert-Equal($label, $expected, $actual) {
    if ($expected -cne $actual) {
        throw "${label}: expected [$expected] but got [$actual]"
    }
}

$originalUserPath = [System.Environment]::GetEnvironmentVariable("PATH", "User")
$originalPath = $env:PATH
$originalProfile = $env:USERPROFILE

try {
    $env:TDSL_VERSION = "v0.0.0"
    # The apostrophe checks that the printed string literals are escaped.
    $env:USERPROFILE = Join-Path ([System.IO.Path]::GetTempPath()) "tdsl o'brien"
    $installDir = "$env:USERPROFILE\.local\bin"

    foreach ($before in @("C:\tdsl-existing", "")) {
        [System.Environment]::SetEnvironmentVariable("PATH", $before, "User")
        $env:PATH = "$originalPath;$sentinel"

        $output = & $installer 6>&1 | ForEach-Object { "$_" }
        $commands = @($output | Where-Object { $_ -like "  *" })
        if ($commands.Count -eq 0) {
            throw "install.ps1 printed no PATH commands: $output"
        }
        Invoke-Expression ($commands -join "`n")

        $expected = if ($before) { "$before;$installDir" } else { $installDir }
        $actual = [System.Environment]::GetEnvironmentVariable("PATH", "User")
        Assert-Equal "User PATH (before=[$before])" $expected $actual
        if (-not $env:PATH.EndsWith(";$installDir")) {
            throw "current session PATH does not end with $installDir"
        }
    }

    Write-Host "install.ps1 PATH commands: OK"
} finally {
    [System.Environment]::SetEnvironmentVariable("PATH", $originalUserPath, "User")
    $env:PATH = $originalPath
    $env:USERPROFILE = $originalProfile
}
