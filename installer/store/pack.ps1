# Makes target\installer\spacelaunch.msix from target\release, unsigned: the Store signs it.
param(
    [Parameter(Mandatory)] [string] $Name,
    [Parameter(Mandatory)] [string] $Publisher,
    [Parameter(Mandatory)] [string] $PublisherName,
    [string] $Bin = "$PSScriptRoot\..\..\target\release"
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'Cargo.toml has no version' }
$to = "$root\target\installer"
$folder = "$to\msix-$([guid]::NewGuid())"
New-Item -ItemType Directory "$folder\store" -Force | Out-Null
Copy-Item "$Bin\spacelaunch.exe", "$Bin\spacelaunch-orb.exe", "$root\LICENSE", "$root\NOTICE" $folder
Copy-Item "$PSScriptRoot\*.png" "$folder\store"
$text = [IO.File]::ReadAllText("$PSScriptRoot\AppxManifest.xml")
$values = @{ NAME = $Name; PUBLISHER = $Publisher; VERSION = $version; PUBLISHER_NAME = $PublisherName }
foreach ($k in $values.Keys) { $text = $text.Replace("{$k}", [Security.SecurityElement]::Escape($values[$k])) }
[IO.File]::WriteAllText("$folder\AppxManifest.xml", $text)
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object { [version] $_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $tool) { throw 'makeappx.exe is missing; it comes with the Windows SDK' }
& $tool.FullName pack /o /d $folder /p "$to\spacelaunch.msix"
if ($LASTEXITCODE) { throw "makeappx ended with code $LASTEXITCODE" }
