param(
    [ValidateSet('x64', 'arm64')]
    [string]$Architecture = 'x64'
)
$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot "out\TokenRail-windows-$Architecture"
$publish = Join-Path $PSScriptRoot "out\publish-$Architecture"
dotnet publish "$PSScriptRoot\App\TokenRail.csproj" -c Release -r "win-$Architecture" --self-contained true `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o $publish
if ($LASTEXITCODE -ne 0) { throw 'Publish failed' }

New-Item -ItemType Directory -Force -Path $target | Out-Null
Copy-Item "$publish\TokenRail.exe", "$PSScriptRoot\Install.cmd", "$PSScriptRoot\README.md", "$PSScriptRoot\..\icons\LICENSE" -Destination $target -Force
Write-Output "Package ready in $target"
