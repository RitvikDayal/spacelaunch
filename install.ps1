# Installs SpaceLaunch for this user, without administrator rights:
#   irm https://ritvikdayal.github.io/spacelaunch/install.ps1 | iex
# Source: https://github.com/RitvikDayal/spacelaunch
& {
    $ErrorActionPreference = 'Stop'
    # Windows PowerShell draws its progress bar so slowly that the download takes minutes.
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'SpaceLaunch needs 64-bit Windows.' }

    $from = 'https://github.com/RitvikDayal/spacelaunch/releases/latest/download'
    $name = 'spacelaunch-setup-x64.exe'
    $folder = Join-Path ([IO.Path]::GetTempPath()) ('spacelaunch-' + [guid]::NewGuid())
    New-Item -ItemType Directory $folder | Out-Null
    $setup = Join-Path $folder $name
    $sums = Join-Path $folder 'SHA256SUMS'
    try {
        Write-Host 'Downloading SpaceLaunch...'
        Invoke-WebRequest "$from/SHA256SUMS" -OutFile $sums -UseBasicParsing
        Invoke-WebRequest "$from/$name" -OutFile $setup -UseBasicParsing

        $line = Get-Content $sums | Where-Object { $_ -match "^([0-9a-fA-F]{64})\s+\*?$([regex]::Escape($name))$" } | Select-Object -First 1
        if (-not $line) { throw 'The list of checksums does not name the installer. Nothing was installed.' }
        # Not Get-FileHash: Windows PowerShell does not find it when PowerShell 7 started it.
        $file = [IO.File]::OpenRead($setup)
        try { $hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($file)) -replace '-' }
        finally { $file.Dispose() }
        if ($hash -ne $line.Substring(0, 64)) { throw 'The download is damaged or was changed. Nothing was installed.' }

        Write-Host 'Installing...'
        $run = Start-Process $setup '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
        if ($run.ExitCode -ne 0) { throw "The installer ended with code $($run.ExitCode)." }
        Write-Host 'SpaceLaunch is installed. Open it from the Start menu.'
    }
    finally {
        Remove-Item $setup, $sums -ErrorAction SilentlyContinue
        Remove-Item $folder -ErrorAction SilentlyContinue
    }
}
