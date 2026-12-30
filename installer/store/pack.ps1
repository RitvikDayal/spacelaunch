# Makes target\installer\spacelaunch.msix from target\release, unsigned: the Store signs it.
# -Test makes one that installs on this PC, as administrator: Add-AppxPackage spacelaunch.msix -AllowUnsigned
param([string] $Bin = "$PSScriptRoot\..\..\target\release", [switch] $Test)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'Cargo.toml has no version' }
# The Store refuses a first number of 0, so its copy counts one higher: 0.14.2 is 1.14.2 there.
$first, $rest = $version -split '\.', 2
$version = "$([int] $first + 1).$rest"
$to = "$root\target\installer"
$folder = "$to\msix-$([guid]::NewGuid())"
New-Item -ItemType Directory "$folder\store" -Force | Out-Null
Copy-Item "$Bin\spacelaunch.exe", "$Bin\spacelaunch-orb.exe", "$root\LICENSE", "$root\NOTICE" $folder
Copy-Item "$PSScriptRoot\*.png" "$folder\store"
$text = [IO.File]::ReadAllText("$PSScriptRoot\AppxManifest.xml").Replace('{VERSION}', $version)
# Windows takes an unsigned package only with this number in its publisher.
if ($Test) { $text = $text -replace 'Publisher="CN=[^"]*"', 'Publisher="CN=SpaceLaunch test, OID.2.25.311729368913984317654407730594956997722=1"' }
[IO.File]::WriteAllText("$folder\AppxManifest.xml", $text)
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object { [version] $_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $tool) { throw 'makeappx.exe is missing; it comes with the Windows SDK' }
& $tool.FullName pack /o /d $folder /p "$to\spacelaunch.msix"
if ($LASTEXITCODE) { throw "makeappx ended with code $LASTEXITCODE" }
