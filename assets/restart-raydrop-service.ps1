param(
    [Parameter(Mandatory = $true)]
    [string]$ExecutablePath
)

$ErrorActionPreference = 'Stop'
$service = Get-CimInstance -ClassName Win32_Service -Filter "Name='RaydropService'" -ErrorAction SilentlyContinue
if (-not $service) {
    exit 0
}

$exe = (Get-Item -LiteralPath $ExecutablePath).FullName
$expectedPath = ([char]34) + $exe + ([char]34) + ' --service'
if ($service.PathName -ne $expectedPath) {
    & "$env:SystemRoot\System32\sc.exe" config RaydropService binPath= $expectedPath
    if ($LASTEXITCODE -ne 0) {
        throw 'Failed to update RaydropService executable path'
    }
}

Start-Service -Name 'RaydropService'
$service = Get-Service -Name 'RaydropService'
$service.WaitForStatus('Running', [TimeSpan]::FromSeconds(20))
